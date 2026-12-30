use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use uuid::Uuid;

use crate::broadcast::audio_mixer::TrackPacket;
use crate::broadcast::dsp::{BROADCAST_CHANNELS, BROADCAST_SAMPLE_RATE};
use crate::broadcast::model::BroadcastOutputProfile;
use crate::capture::screen::format_capture_filename;
use crate::recorder::probe::{probe_hardware, resolve_ffmpeg_binary};
use crate::storage::db::CaptureRecord;

#[cfg(target_os = "windows")]
use crate::recorder::probe::CREATE_NO_WINDOW;
#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

/// Thread-safe manual-reset cancellation event used to unblock Overlapped Named Pipe I/O immediately.
#[cfg(target_os = "windows")]
pub struct PipeCancelEvent {
    handle_usize: usize,
}

#[cfg(target_os = "windows")]
impl PipeCancelEvent {
    pub fn new() -> Result<Self, String> {
        use windows::Win32::System::Threading::CreateEventW;
        let h = unsafe { CreateEventW(None, true, false, None) }
            .map_err(|e| format!("CreateEventW failed: {e}"))?;
        Ok(Self {
            handle_usize: h.0 as usize,
        })
    }

    pub fn raw_handle(&self) -> windows::Win32::Foundation::HANDLE {
        windows::Win32::Foundation::HANDLE(self.handle_usize as *mut core::ffi::c_void)
    }

    pub fn signal(&self) {
        use windows::Win32::System::Threading::SetEvent;
        unsafe {
            let _ = SetEvent(self.raw_handle());
        }
    }
}

#[cfg(target_os = "windows")]
impl Drop for PipeCancelEvent {
    fn drop(&mut self) {
        use windows::Win32::Foundation::CloseHandle;
        unsafe {
            let _ = CloseHandle(self.raw_handle());
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub struct PipeCancelEvent;

#[cfg(not(target_os = "windows"))]
impl PipeCancelEvent {
    pub fn new() -> Result<Self, String> {
        Ok(Self)
    }
    pub fn signal(&self) {}
}

pub struct PipeEndpoint {
    pub pipe_name: String,
    pub tx: Option<SyncSender<Arc<Vec<u8>>>>,
    pub cancel: Arc<PipeCancelEvent>,
    thread: Option<JoinHandle<()>>,
}

impl PipeEndpoint {
    pub fn cancel_io(&self) {
        self.cancel.signal();
    }

    pub fn close(mut self) {
        self.tx.take();
        if let Some(h) = self.thread.take() {
            let _ = h.join();
        }
    }

    pub fn force_close(mut self) {
        self.tx.take();
        self.cancel.signal();
        if let Some(h) = self.thread.take() {
            let _ = h.join();
        }
    }
}

impl Drop for PipeEndpoint {
    fn drop(&mut self) {
        self.tx.take();
        self.cancel.signal();
        if let Some(h) = self.thread.take() {
            let _ = h.join();
        }
    }
}

#[cfg(target_os = "windows")]
pub fn overlapped_connect_pipe(
    h: windows::Win32::Foundation::HANDLE,
    io_event: windows::Win32::Foundation::HANDLE,
    cancel_ev: windows::Win32::Foundation::HANDLE,
) -> bool {
    use windows::Win32::Foundation::{
        GetLastError, ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, WAIT_OBJECT_0,
    };
    use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
    use windows::Win32::System::Pipes::ConnectNamedPipe;
    use windows::Win32::System::Threading::{ResetEvent, WaitForMultipleObjects, INFINITE};

    unsafe {
        let _ = ResetEvent(io_event);
        let mut ov = OVERLAPPED {
            hEvent: io_event,
            ..Default::default()
        };
        let res = ConnectNamedPipe(h, Some(&mut ov));
        if res.is_ok() {
            return true;
        }
        let err = GetLastError();
        if err == ERROR_PIPE_CONNECTED {
            return true;
        }
        if err == ERROR_IO_PENDING {
            let handles = [io_event, cancel_ev];
            let w = WaitForMultipleObjects(&handles, false, INFINITE);
            if w == WAIT_OBJECT_0 {
                let mut dummy = 0u32;
                return GetOverlappedResult(h, &ov, &mut dummy, false).is_ok();
            } else {
                let _ = CancelIoEx(h, Some(&ov));
                let mut dummy = 0u32;
                let _ = GetOverlappedResult(h, &ov, &mut dummy, true);
                return false;
            }
        }
        false
    }
}

#[cfg(target_os = "windows")]
pub fn overlapped_write_all(
    h: windows::Win32::Foundation::HANDLE,
    bytes: &[u8],
    io_event: windows::Win32::Foundation::HANDLE,
    cancel_ev: windows::Win32::Foundation::HANDLE,
) -> bool {
    use windows::Win32::Foundation::{GetLastError, ERROR_IO_PENDING, WAIT_OBJECT_0};
    use windows::Win32::Storage::FileSystem::WriteFile;
    use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
    use windows::Win32::System::Threading::{ResetEvent, WaitForMultipleObjects, INFINITE};

    let mut offset = 0usize;
    while offset < bytes.len() {
        unsafe {
            let _ = ResetEvent(io_event);
            let mut ov = OVERLAPPED {
                hEvent: io_event,
                ..Default::default()
            };
            // Per MSDN WriteFile docs: lpNumberOfBytesWritten MUST be NULL when lpOverlapped is non-NULL.
            // Retrieve transferred bytes via GetOverlappedResult in both sync and async completion paths.
            let res = WriteFile(h, Some(&bytes[offset..]), None, Some(&mut ov));
            if res.is_ok() {
                let mut xfer = 0u32;
                if GetOverlappedResult(h, &ov, &mut xfer, false).is_ok() && xfer > 0 {
                    offset += xfer as usize;
                    continue;
                }
                return false;
            }
            let err = GetLastError();
            if err == ERROR_IO_PENDING {
                let handles = [io_event, cancel_ev];
                let w = WaitForMultipleObjects(&handles, false, INFINITE);
                if w == WAIT_OBJECT_0 {
                    let mut xfer = 0u32;
                    if GetOverlappedResult(h, &ov, &mut xfer, false).is_ok() && xfer > 0 {
                        offset += xfer as usize;
                        continue;
                    }
                    return false;
                } else {
                    let _ = CancelIoEx(h, Some(&ov));
                    let mut xfer = 0u32;
                    let _ = GetOverlappedResult(h, &ov, &mut xfer, true);
                    return false;
                }
            }
            return false;
        }
    }
    true
}

#[cfg(target_os = "windows")]
pub fn create_windows_pipe_writer(
    pipe_name: String,
    queue_depth: usize,
    buf_size: u32,
) -> Result<PipeEndpoint, String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
    use windows::Win32::Storage::FileSystem::{FILE_FLAG_OVERLAPPED, PIPE_ACCESS_OUTBOUND};
    use windows::Win32::System::Pipes::{
        CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE, PIPE_WAIT,
    };
    use windows::Win32::System::Threading::CreateEventW;

    let wide: Vec<u16> = OsStr::new(&pipe_name)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    let raw_handle = unsafe {
        CreateNamedPipeW(
            PCWSTR(wide.as_ptr()),
            PIPE_ACCESS_OUTBOUND | FILE_FLAG_OVERLAPPED,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
            1,
            buf_size,
            buf_size,
            0,
            None,
        )
    };
    if raw_handle == INVALID_HANDLE_VALUE {
        return Err(format!("Failed creating Windows Named Pipe {pipe_name}"));
    }

    let cancel = Arc::new(PipeCancelEvent::new()?);
    let cancel_thread = cancel.clone();
    let handle_usize = raw_handle.0 as usize;
    let (tx, rx) = mpsc::sync_channel::<Arc<Vec<u8>>>(queue_depth);

    let thread = std::thread::spawn(move || {
        let h = HANDLE(handle_usize as *mut core::ffi::c_void);
        let Ok(io_ev) = (unsafe { CreateEventW(None, true, false, None) }) else {
            unsafe {
                let _ = CloseHandle(h);
            }
            return;
        };

        if overlapped_connect_pipe(h, io_ev, cancel_thread.raw_handle()) {
            while let Ok(chunk) = rx.recv() {
                if !overlapped_write_all(h, chunk.as_slice(), io_ev, cancel_thread.raw_handle()) {
                    break;
                }
            }
        }

        unsafe {
            let _ = CloseHandle(io_ev);
            let _ = CloseHandle(h);
        }
    });

    Ok(PipeEndpoint {
        pipe_name,
        tx: Some(tx),
        cancel,
        thread: Some(thread),
    })
}

#[cfg(not(target_os = "windows"))]
pub fn create_windows_pipe_writer(
    _pipe_name: String,
    _queue_depth: usize,
    _buf_size: u32,
) -> Result<PipeEndpoint, String> {
    Err("Named pipes are only supported on Windows".to_string())
}

pub fn pick_encoder(profile: &BroadcastOutputProfile) -> String {
    let probe = probe_hardware();
    if profile.encoder == "auto" {
        return probe.recommended_encoder;
    }
    if probe.encoders.contains(&profile.encoder) {
        return profile.encoder.clone();
    }
    probe.recommended_encoder
}

/// RTMP FLV streaming strictly requires H.264 video (HEVC/AV1 are rejected by standard RTMP/Twitch/FB/Kick).
pub fn pick_rtmp_encoder(profile: &BroadcastOutputProfile) -> String {
    let probe = probe_hardware();
    let chosen = pick_encoder(profile);
    if matches!(
        chosen.as_str(),
        "h264_nvenc" | "h264_qsv" | "h264_amf" | "libx264"
    ) {
        return chosen;
    }
    for h264_candidate in ["h264_nvenc", "h264_qsv", "h264_amf", "libx264"] {
        if probe.encoders.iter().any(|e| e == h264_candidate) {
            return h264_candidate.to_string();
        }
    }
    "libx264".to_string()
}

fn push_video_encoder_args(
    args: &mut Vec<String>,
    encoder: &str,
    fps: u32,
    profile: &BroadcastOutputProfile,
    force_cbr: bool,
) {
    let gop = (fps * profile.keyint_sec.clamp(1, 5)).to_string();
    let bitrate = format!("{}k", profile.bitrate_kbps.clamp(1500, 60000));
    let maxrate = format!("{}k", (profile.bitrate_kbps * 3 / 2).clamp(2500, 80000));
    let bufsize = format!("{}k", (profile.bitrate_kbps * 2).clamp(4000, 120000));
    let rc = if force_cbr {
        "cbr"
    } else {
        profile.rate_control.as_str()
    };
    let h264_profile = if profile.profile == "main" {
        "main"
    } else {
        "high"
    };

    match encoder {
        "h264_nvenc" | "hevc_nvenc" | "av1_nvenc" => {
            args.extend([
                "-c:v".into(),
                encoder.into(),
                "-preset".into(),
                profile.nvenc_preset.clone(),
                "-tune".into(),
                "hq".into(),
                "-g".into(),
                gop,
                "-pix_fmt".into(),
                "yuv420p".into(),
            ]);
            if encoder == "h264_nvenc" {
                args.extend(["-profile:v".into(), h264_profile.into()]);
            }
            if rc == "cbr" {
                args.extend([
                    "-rc".into(),
                    "cbr".into(),
                    "-b:v".into(),
                    bitrate.clone(),
                    "-maxrate".into(),
                    bitrate,
                    "-bufsize".into(),
                    bufsize,
                ]);
            } else if rc == "cqp" {
                args.extend([
                    "-rc".into(),
                    "constqp".into(),
                    "-qp".into(),
                    profile.cqp_level.clamp(12, 32).to_string(),
                ]);
            } else {
                args.extend([
                    "-rc".into(),
                    "vbr".into(),
                    "-b:v".into(),
                    bitrate,
                    "-maxrate".into(),
                    maxrate,
                    "-bufsize".into(),
                    bufsize,
                    "-cq".into(),
                    profile.cqp_level.clamp(12, 32).to_string(),
                ]);
            }
        }
        "h264_qsv" => {
            args.extend([
                "-c:v".into(),
                "h264_qsv".into(),
                "-preset".into(),
                "medium".into(),
                "-profile:v".into(),
                h264_profile.into(),
                "-g".into(),
                gop,
                "-pix_fmt".into(),
                "nv12".into(),
            ]);
            if rc == "cbr" {
                args.extend([
                    "-rc_mode".into(),
                    "cbr".into(),
                    "-look_ahead".into(),
                    "0".into(),
                    "-b:v".into(),
                    bitrate.clone(),
                    "-maxrate".into(),
                    bitrate,
                    "-bufsize".into(),
                    bufsize,
                ]);
            } else if rc == "cqp" {
                args.extend([
                    "-global_quality".into(),
                    profile.cqp_level.clamp(14, 32).to_string(),
                ]);
            } else {
                args.extend([
                    "-b:v".into(),
                    bitrate,
                    "-maxrate".into(),
                    maxrate,
                    "-bufsize".into(),
                    bufsize,
                ]);
            }
        }
        "h264_amf" => {
            args.extend([
                "-c:v".into(),
                "h264_amf".into(),
                "-quality".into(),
                "balanced".into(),
                "-profile:v".into(),
                h264_profile.into(),
                "-g".into(),
                gop,
                "-pix_fmt".into(),
                "yuv420p".into(),
            ]);
            if rc == "cbr" {
                args.extend([
                    "-rc".into(),
                    "cbr".into(),
                    "-b:v".into(),
                    bitrate.clone(),
                    "-maxrate".into(),
                    bitrate,
                    "-bufsize".into(),
                    bufsize,
                ]);
            } else if rc == "cqp" {
                let qp = profile.cqp_level.clamp(14, 32).to_string();
                args.extend([
                    "-rc".into(),
                    "cqp".into(),
                    "-qp_i".into(),
                    qp.clone(),
                    "-qp_p".into(),
                    qp,
                ]);
            } else {
                args.extend([
                    "-rc".into(),
                    "vbr_peak".into(),
                    "-b:v".into(),
                    bitrate,
                    "-maxrate".into(),
                    maxrate,
                    "-bufsize".into(),
                    bufsize,
                ]);
            }
        }
        _ => {
            args.extend([
                "-c:v".into(),
                "libx264".into(),
                "-preset".into(),
                "veryfast".into(),
                "-profile:v".into(),
                h264_profile.into(),
                "-g".into(),
                gop,
                "-pix_fmt".into(),
                "yuv420p".into(),
            ]);
            if rc == "cbr" {
                args.extend([
                    "-x264-params".into(),
                    "nal-hrd=cbr".into(),
                    "-b:v".into(),
                    bitrate.clone(),
                    "-maxrate".into(),
                    bitrate,
                    "-bufsize".into(),
                    bufsize,
                ]);
            } else if rc == "vbr" {
                args.extend([
                    "-b:v".into(),
                    bitrate,
                    "-maxrate".into(),
                    maxrate,
                    "-bufsize".into(),
                    bufsize,
                ]);
            } else {
                args.extend(["-crf".into(), profile.cqp_level.clamp(14, 30).to_string()]);
            }
        }
    }
}

/// Active FFmpeg multi-pipe sink (video RGBA pipe + 1..4 isolated audio track pipes).
pub struct FfmpegPipeSink {
    pub sink_id: String,
    pub video_tx: Option<SyncSender<Arc<Vec<u8>>>>,
    pub audio_tx: Option<SyncSender<TrackPacket>>,
    video_pipe: Option<PipeEndpoint>,
    audio_cancels: Vec<Arc<PipeCancelEvent>>,
    audio_router_thread: Option<JoinHandle<()>>,
    stderr_tail: Arc<Mutex<Vec<String>>>,
    child: Child,
    stopped: bool,
}

impl FfmpegPipeSink {
    #[allow(clippy::too_many_arguments)]
    pub fn spawn(
        sink_id: String,
        width: u32,
        height: u32,
        fps: u32,
        encoder: &str,
        profile: &BroadcastOutputProfile,
        track_indices: &[usize],
        force_cbr: bool,
        extra_output_args: Vec<String>,
    ) -> Result<Self, String> {
        let ffmpeg = resolve_ffmpeg_binary().ok_or_else(|| "FFmpeg not found".to_string())?;
        let tag = &Uuid::new_v4().to_string()[..8];

        let vid_pipe = create_windows_pipe_writer(
            format!(r"\\.\pipe\mincapture_bvid_{tag}"),
            8,
            16 * 1024 * 1024,
        )?;
        let video_tx = vid_pipe.tx.clone();

        let mut track_pipes: Vec<(usize, PipeEndpoint)> = Vec::new();
        let mut audio_cancels: Vec<Arc<PipeCancelEvent>> = Vec::new();
        for &t_idx in track_indices {
            let p = create_windows_pipe_writer(
                format!(r"\\.\pipe\mincapture_btr{}_{tag}", t_idx + 1),
                32,
                131_072,
            )?;
            audio_cancels.push(p.cancel.clone());
            track_pipes.push((t_idx, p));
        }

        let mut args: Vec<String> = vec![
            "-y".into(),
            "-hide_banner".into(),
            "-loglevel".into(),
            "warning".into(),
            "-thread_queue_size".into(),
            "256".into(),
            "-f".into(),
            "rawvideo".into(),
            "-pix_fmt".into(),
            "rgba".into(),
            "-s".into(),
            format!("{width}x{height}"),
            "-r".into(),
            fps.to_string(),
            "-i".into(),
            vid_pipe.pipe_name.clone(),
        ];

        for (_, p) in &track_pipes {
            args.extend([
                "-thread_queue_size".into(),
                "256".into(),
                "-f".into(),
                "s16le".into(),
                "-ar".into(),
                BROADCAST_SAMPLE_RATE.to_string(),
                "-ac".into(),
                BROADCAST_CHANNELS.to_string(),
                "-i".into(),
                p.pipe_name.clone(),
            ]);
        }

        // Map video stream + every isolated audio track stream
        args.extend(["-map".into(), "0:v:0".into()]);
        for idx in 0..track_pipes.len() {
            args.extend(["-map".into(), format!("{}:a:0", idx + 1)]);
        }

        // Fast RGBA -> YUV420p conversion to keep CPU overhead low while recording 60 FPS
        args.extend(["-sws_flags".into(), "fast_bilinear".into()]);
        push_video_encoder_args(&mut args, encoder, fps, profile, force_cbr);

        if !track_pipes.is_empty() {
            args.extend([
                "-c:a".into(),
                "aac".into(),
                "-b:a".into(),
                format!("{}k", profile.audio_bitrate_kbps.clamp(96, 320)),
            ]);
        }

        args.extend(extra_output_args);

        let mut cmd = Command::new(&ffmpeg);
        cmd.args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        #[cfg(target_os = "windows")]
        cmd.creation_flags(CREATE_NO_WINDOW);

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("FFmpeg broadcast pipeline failed: {e}"))?;
        crate::platform::job_object::assign_child_to_kill_job(&child);

        let stderr_tail = Arc::new(Mutex::new(Vec::<String>::new()));
        // Drain stderr continuously so Windows' 4KB stderr pipe buffer can never fill and deadlock FFmpeg.
        // Redact any RTMP/RTMPS stream key from log/UI error lines so secrets are never leaked on-air!
        if let Some(stderr) = child.stderr.take() {
            let log_id = sink_id.clone();
            let tail_clone = stderr_tail.clone();
            std::thread::spawn(move || {
                let reader = BufReader::new(stderr);
                for line in reader.lines().map_while(Result::ok) {
                    if !line.trim().is_empty() {
                        let safe_line = redact_rtmp_secrets(&line);
                        tracing::warn!("[ffmpeg:{log_id}] {safe_line}");
                        if let Ok(mut g) = tail_clone.lock() {
                            if g.len() >= 32 {
                                g.remove(0);
                            }
                            g.push(safe_line);
                        }
                    }
                }
            });
        }

        let (audio_tx, audio_rx): (SyncSender<TrackPacket>, Receiver<TrackPacket>) =
            mpsc::sync_channel(48);

        let audio_router_thread = std::thread::spawn(move || {
            while let Ok(pkt) = audio_rx.recv() {
                for (t_idx, pipe) in &track_pipes {
                    if let Some(ref tx) = pipe.tx {
                        let _ = tx.try_send(Arc::new(pkt[*t_idx].clone()));
                    }
                }
            }
            for (_, pipe) in track_pipes {
                pipe.close();
            }
        });

        Ok(Self {
            sink_id,
            video_tx,
            audio_tx: Some(audio_tx),
            video_pipe: Some(vid_pipe),
            audio_cancels,
            audio_router_thread: Some(audio_router_thread),
            stderr_tail,
            child,
            stopped: false,
        })
    }

    pub fn has_exited(&mut self) -> Option<i32> {
        match self.child.try_wait() {
            Ok(Some(status)) => Some(status.code().unwrap_or(-1)),
            _ => None,
        }
    }

    pub fn recent_errors(&self) -> String {
        self.stderr_tail
            .lock()
            .map(|g| g.iter().rev().take(4).rev().cloned().collect::<Vec<_>>().join(" | "))
            .unwrap_or_default()
    }

    fn stop_inner(&mut self) {
        if self.stopped {
            return;
        }
        self.stopped = true;

        // 1. Ask FFmpeg to flush and finalize gracefully
        if let Some(mut stdin) = self.child.stdin.take() {
            let _ = stdin.write_all(b"q\n");
            let _ = stdin.flush();
        }

        // 2. Close channels so connected pipes reach clean EOF; if FFmpeg already exited early,
        //    we immediately cancel pending ConnectNamedPipe/WriteFile below so join NEVER deadlocks!
        self.video_tx.take();
        self.audio_tx.take();
        if let Some(ref mut vp) = self.video_pipe {
            vp.tx.take();
        }

        // 3. Wait up to 3.5s for graceful FFmpeg termination, then kill if stalled
        let deadline = Instant::now() + Duration::from_millis(3500);
        loop {
            match self.child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(30));
                }
                _ => {
                    let _ = self.child.kill();
                    let _ = self.child.wait();
                    break;
                }
            }
        }

        // 4. Signal overlapped cancellation on ALL pipe handles before joining worker threads
        if let Some(ref vp) = self.video_pipe {
            vp.cancel_io();
        }
        for c in &self.audio_cancels {
            c.signal();
        }
        if let Some(vp) = self.video_pipe.take() {
            vp.force_close();
        }
        if let Some(h) = self.audio_router_thread.take() {
            let _ = h.join();
        }
    }

    pub fn stop(mut self) {
        self.stop_inner();
    }
}

impl Drop for FfmpegPipeSink {
    fn drop(&mut self) {
        self.stop_inner();
    }
}

/// Masks stream keys embedded in `rtmp://` / `rtmps://` URLs before logging or surfacing errors to UI.
pub fn redact_rtmp_secrets(text: &str) -> String {
    let mut out = text.to_string();
    for scheme in ["rtmps://", "rtmp://"] {
        let mut search_from = 0;
        while let Some(rel_idx) = out[search_from..].find(scheme) {
            let start = search_from + rel_idx;
            let end = out[start..]
                .find(|c: char| c.is_whitespace() || matches!(c, '\'' | '"' | ')' | ']'))
                .map(|off| start + off)
                .unwrap_or(out.len());
            let url = &out[start..end];
            // Keep scheme://host/app and mask the last path segment (stream key)
            if let Some(last_slash) = url.rfind('/') {
                if last_slash > scheme.len() {
                    let prefix = &url[..=last_slash];
                    let masked = format!("{prefix}***");
                    out.replace_range(start..end, &masked);
                    search_from = start + masked.len();
                    continue;
                }
            }
            search_from = end;
        }
    }
    out
}

/// Orders circular replay buffer segments by modification time (oldest -> newest) so wrapped rings concat cleanly.
pub fn order_replay_segments(entries: &[(PathBuf, std::time::SystemTime)]) -> Vec<PathBuf> {
    let mut sorted = entries.to_vec();
    sorted.sort_by_key(|(_, mtime)| *mtime);
    sorted.into_iter().map(|(p, _)| p).collect()
}

#[allow(clippy::too_many_arguments)]
pub fn concat_and_remux_segments(
    segments: &[PathBuf],
    save_dir: &Path,
    thumbs_dir: &Path,
    file_template: &str,
    target_ext: &str,
    width: u32,
    height: u32,
    duration_ms: u64,
    source_app: String,
    tags: String,
) -> Result<CaptureRecord, String> {
    let ffmpeg = resolve_ffmpeg_binary().ok_or_else(|| "FFmpeg missing".to_string())?;
    if segments.is_empty() {
        return Err("No valid video segments found".to_string());
    }

    std::fs::create_dir_all(save_dir).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(thumbs_dir).map_err(|e| e.to_string())?;

    let filename = format_capture_filename(file_template, target_ext);
    let out_path = save_dir.join(&filename);
    let out_str = out_path.to_string_lossy().to_string();

    let list_path = std::env::temp_dir().join(format!("mincapture_bconcat_{}.txt", Uuid::new_v4()));
    let body = segments
        .iter()
        .map(|p| format!("file '{}'", p.to_string_lossy().replace('\'', "'\\''")))
        .collect::<Vec<_>>()
        .join("\n");
    std::fs::write(&list_path, body).map_err(|e| e.to_string())?;

    let mut args = vec![
        "-y".to_string(),
        "-hide_banner".to_string(),
        "-loglevel".to_string(),
        "error".to_string(),
        "-f".to_string(),
        "concat".to_string(),
        "-safe".to_string(),
        "0".to_string(),
        "-i".to_string(),
        list_path.to_string_lossy().to_string(),
        "-map".to_string(),
        "0".to_string(),
    ];

    if target_ext == "webm" {
        // MKV segments contain H.264/HEVC+AAC; transcode cleanly to VP9+Opus with multi-threading
        args.extend([
            "-c:v".into(),
            "libvpx-vp9".into(),
            "-crf".into(),
            "30".into(),
            "-b:v".into(),
            "0".into(),
            "-deadline".into(),
            "realtime".into(),
            "-cpu-used".into(),
            "5".into(),
            "-row-mt".into(),
            "1".into(),
            "-threads".into(),
            "0".into(),
            "-c:a".into(),
            "libopus".into(),
            "-b:a".into(),
            "160k".into(),
        ]);
    } else {
        args.extend(["-c".into(), "copy".into()]);
        if target_ext == "mp4" || target_ext == "mov" {
            args.extend(["-movflags".into(), "+faststart".into()]);
        }
    }
    args.push(out_str.clone());

    let mut cmd = Command::new(&ffmpeg);
    cmd.args(&args);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let res = cmd.output().map_err(|e| format!("Remux failed: {e}"))?;
    let _ = std::fs::remove_file(&list_path);
    if !res.status.success() {
        return Err(format!(
            "FFmpeg remux error: {}",
            String::from_utf8_lossy(&res.stderr)
        ));
    }

    // Generate cover thumbnail (fallback to frame 0 if clip < 0.2s)
    let id = Uuid::new_v4().to_string();
    let thumb_path = thumbs_dir.join(format!("{id}.png"));
    let seek_pos = if duration_ms >= 400 { "0.2" } else { "0.0" };
    let mut th = Command::new(&ffmpeg);
    th.args([
        "-y",
        "-ss",
        seek_pos,
        "-i",
        &out_str,
        "-frames:v",
        "1",
        "-vf",
        "scale=480:-1",
        &thumb_path.to_string_lossy(),
    ]);
    #[cfg(target_os = "windows")]
    th.creation_flags(CREATE_NO_WINDOW);
    let _ = th.output();

    let file_size = std::fs::metadata(&out_path).map(|m| m.len()).unwrap_or(0);
    let title = filename
        .strip_suffix(&format!(".{target_ext}"))
        .unwrap_or(&filename)
        .to_string();

    Ok(CaptureRecord {
        id,
        kind: "recording".to_string(),
        title,
        file_path: out_str,
        thumb_path: if thumb_path.exists() {
            Some(thumb_path.to_string_lossy().to_string())
        } else {
            None
        },
        width,
        height,
        duration_ms: Some(duration_ms),
        file_size_bytes: file_size,
        source_app: Some(source_app),
        ocr_text: String::new(),
        ocr_blocks_json: None,
        tags,
        is_favorite: false,
        created_at: chrono::Utc::now().to_rfc3339(),
    })
}

#[cfg(target_os = "windows")]
pub fn query_disk_free_gb(path: &Path) -> f32 {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

    let wide: Vec<u16> = OsStr::new(path)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut avail: u64 = 0;
    let ok = unsafe { GetDiskFreeSpaceExW(PCWSTR(wide.as_ptr()), Some(&mut avail), None, None) };
    if ok.is_ok() {
        avail as f32 / (1024.0 * 1024.0 * 1024.0)
    } else {
        0.0
    }
}

#[cfg(not(target_os = "windows"))]
pub fn query_disk_free_gb(_path: &Path) -> f32 {
    0.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, UNIX_EPOCH};

    #[test]
    fn replay_buffer_orders_wrapped_segments_chronologically() {
        let t0 = UNIX_EPOCH + Duration::from_secs(100);
        let t1 = UNIX_EPOCH + Duration::from_secs(102);
        let t2 = UNIX_EPOCH + Duration::from_secs(104);
        let entries = vec![
            (PathBuf::from("seg_000.mkv"), t2), // wrapped around newest!
            (PathBuf::from("seg_001.mkv"), t0), // oldest
            (PathBuf::from("seg_002.mkv"), t1),
        ];
        let ordered = order_replay_segments(&entries);
        assert_eq!(
            ordered,
            vec![
                PathBuf::from("seg_001.mkv"),
                PathBuf::from("seg_002.mkv"),
                PathBuf::from("seg_000.mkv"),
            ]
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn overlapped_pipe_force_close_unblocks_without_client() {
        let name = format!(r"\\.\pipe\mincapture_test_unblock_{}", Uuid::new_v4());
        let endpoint = create_windows_pipe_writer(name, 2, 4096).expect("create pipe");
        let start = Instant::now();
        endpoint.force_close();
        assert!(
            start.elapsed() < Duration::from_millis(500),
            "Overlapped pipe must cancel ConnectNamedPipe immediately without deadlocking"
        );
    }

    #[test]
    fn redact_rtmp_secrets_masks_stream_keys() {
        let line = "Output #0, flv, to 'rtmps://live-api-s.facebook.com:443/rtmp/FB-super-secret-key-999':";
        let redacted = redact_rtmp_secrets(line);
        assert!(!redacted.contains("FB-super-secret-key-999"));
        assert!(redacted.contains("rtmps://live-api-s.facebook.com:443/rtmp/"));
        assert!(redacted.contains("***"));
    }
}
