use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use crate::events::{emit_event, EventSink};
use uuid::Uuid;

use crate::capture::screen::{format_capture_filename, list_monitors_info};
use crate::platform::windows_info::get_virtual_desktop_bounds;
use crate::recorder::audio::{start_wasapi_pipe_mixer, AudioMixerHandle, MIX_CHANNELS, MIX_SAMPLE_RATE};
use crate::recorder::probe::{probe_hardware, resolve_ffmpeg_binary};
use crate::storage::db::CaptureRecord;
use crate::storage::settings::AppSettings;

#[cfg(target_os = "windows")]
use crate::recorder::probe::CREATE_NO_WINDOW;
#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordingStatePayload {
    pub status: String, // "idle" | "recording" | "paused" | "finalizing"
    pub elapsed_ms: u64,
    pub encoder: String,
    pub fps: u32,
    pub mic_muted: bool,
    pub system_muted: bool,
    pub width: u32,
    pub height: u32,
}

impl Default for RecordingStatePayload {
    fn default() -> Self {
        Self {
            status: "idle".to_string(),
            elapsed_ms: 0,
            encoder: "libx264".to_string(),
            fps: 60,
            mic_muted: false,
            system_muted: false,
            width: 0,
            height: 0,
        }
    }
}

/// Clamps recording rectangle to Windows virtual desktop bounds and enforces even dimensions >= 32.
#[allow(clippy::too_many_arguments)]
pub fn clamp_recording_rect(
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    vx: i32,
    vy: i32,
    vw: i32,
    vh: i32,
) -> (i32, i32, u32, u32) {
    let vw_u = vw.max(64) as u32;
    let vh_u = vh.max(64) as u32;
    let max_x = vx + vw_u as i32;
    let max_y = vy + vh_u as i32;

    let cx = x.clamp(vx, (max_x - 32).max(vx));
    let cy = y.clamp(vy, (max_y - 32).max(vy));
    let avail_w = (max_x - cx).max(32) as u32;
    let avail_h = (max_y - cy).max(32) as u32;

    let even_w = (width.clamp(32, avail_w) & !1).max(32);
    let even_h = (height.clamp(32, avail_h) & !1).max(32);
    (cx, cy, even_w, even_h)
}

/// Finds a single monitor strictly containing `(x, y, w, h)` so `ddagrab` GPU capture can be used.
/// Returns `(output_idx_dxgi, rel_x, rel_y)` where `output_idx_dxgi` matches actual DXGI `EnumOutputs` order.
#[cfg(target_os = "windows")]
fn find_single_monitor_for_ddagrab(x: i32, y: i32, w: u32, h: u32) -> Option<(usize, i32, i32)> {
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};

    let x2 = x + w as i32;
    let y2 = y + h as i32;

    // Query actual DXGI adapter 0 outputs (matching FFmpeg ddagrab's default DXGI device output_idx)
    if let Ok(factory) = unsafe { CreateDXGIFactory1::<IDXGIFactory1>() } {
        if let Ok(adapter) = unsafe { factory.EnumAdapters1(0) } {
            let mut idx: u32 = 0;
            while let Ok(output) = unsafe { adapter.EnumOutputs(idx) } {
                if let Ok(desc) = unsafe { output.GetDesc() } {
                    let r = desc.DesktopCoordinates;
                    if x >= r.left && y >= r.top && x2 <= r.right && y2 <= r.bottom {
                        return Some((idx as usize, x - r.left, y - r.top));
                    }
                }
                idx += 1;
            }
            // Region spans multiple outputs or sits on a secondary GPU adapter -> fall back to gdigrab
            return None;
        }
    }

    // Fallback if DXGI factory creation fails
    let monitors = list_monitors_info().ok()?;
    let mut ordered = monitors;
    ordered.sort_by_key(|m| (!m.is_primary, m.x, m.y));
    for (idx, m) in ordered.iter().enumerate() {
        let mx2 = m.x + m.width as i32;
        let my2 = m.y + m.height as i32;
        if x >= m.x && y >= m.y && x2 <= mx2 && y2 <= my2 {
            return Some((idx, x - m.x, y - m.y));
        }
    }
    None
}

#[cfg(not(target_os = "windows"))]
fn find_single_monitor_for_ddagrab(_x: i32, _y: i32, _w: u32, _h: u32) -> Option<(usize, i32, i32)> {
    None
}

struct ActiveRecordingSession {
    id: String,
    temp_dir: PathBuf,
    save_dir: PathBuf,
    thumbs_dir: PathBuf,
    file_template: String,
    format: String,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    fps: u32,
    encoder: String,
    quality_cq: u32,
    use_ddagrab: bool,
    ddagrab_target: Option<(usize, i32, i32)>,
    capture_system_audio: bool,
    capture_microphone: bool,
    mic_device: Option<String>,
    has_audio_stream: Option<bool>,
    system_muted: Arc<AtomicBool>,
    mic_muted: Arc<AtomicBool>,
    segments: Vec<PathBuf>,
    current_child: Option<Child>,
    current_audio: Option<AudioMixerHandle>,
    child_exited: Arc<AtomicBool>,
    stopping_expected: Arc<AtomicBool>,
    stderr_tail: Arc<Mutex<Vec<String>>>,
    segment_started_at: Option<Instant>,
    accumulated_ms: u64,
    status: String,
}

#[derive(Default)]
pub struct RecorderController {
    session: Option<ActiveRecordingSession>,
}

impl RecorderController {
    pub fn is_active(&self) -> bool {
        self.session.is_some()
    }

    pub fn snapshot_state(&self) -> RecordingStatePayload {
        let Some(ref s) = self.session else {
            return RecordingStatePayload::default();
        };
        let crashed = s.status == "recording" && s.child_exited.load(Ordering::Acquire);
        let live_ms = if crashed {
            0
        } else {
            s.segment_started_at
                .map(|t| t.elapsed().as_millis() as u64)
                .unwrap_or(0)
        };
        RecordingStatePayload {
            status: if crashed {
                "error".to_string()
            } else {
                s.status.clone()
            },
            elapsed_ms: s.accumulated_ms + live_ms,
            encoder: s.encoder.clone(),
            fps: s.fps,
            mic_muted: s.mic_muted.load(Ordering::Relaxed),
            system_muted: s.system_muted.load(Ordering::Relaxed),
            width: s.width,
            height: s.height,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn start(
        &mut self,
        sink: &EventSink,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
        settings: &AppSettings,
        data_dir: &Path,
        save_dir: PathBuf,
        thumbs_dir: PathBuf,
    ) -> Result<RecordingStatePayload, String> {
        if self.session.is_some() {
            return Err("A recording is already active".to_string());
        }

        let probe = probe_hardware();
        if !probe.ffmpeg_available {
            return Err("FFmpeg is not installed or not found on PATH".to_string());
        }

        let (vx, vy, vw, vh) = get_virtual_desktop_bounds();
        let (cx, cy, even_w, even_h) = clamp_recording_rect(x, y, width, height, vx, vy, vw, vh);

        let format = match settings.recorder.format.as_str() {
            "webm" => "webm".to_string(),
            "mkv" => "mkv".to_string(),
            _ => "mp4".to_string(),
        };

        let encoder = if format == "webm" {
            "libvpx-vp9".to_string()
        } else if settings.recorder.encoder == "auto" {
            probe.recommended_encoder
        } else if probe.encoders.contains(&settings.recorder.encoder) {
            settings.recorder.encoder.clone()
        } else {
            probe.recommended_encoder
        };

        let ddagrab_target = if probe.ddagrab_available {
            find_single_monitor_for_ddagrab(cx, cy, even_w, even_h)
        } else {
            None
        };

        let id = Uuid::new_v4().to_string();
        let temp_dir = data_dir.join("tmp_rec").join(&id);
        std::fs::create_dir_all(&temp_dir).map_err(|e| e.to_string())?;

        let mut sess = ActiveRecordingSession {
            id,
            temp_dir: temp_dir.clone(),
            save_dir,
            thumbs_dir,
            file_template: settings.file_name_template.clone(),
            format,
            x: cx,
            y: cy,
            width: even_w,
            height: even_h,
            fps: settings.recorder.fps.clamp(15, 120),
            encoder,
            quality_cq: settings.recorder.quality_cq.clamp(12, 35),
            use_ddagrab: ddagrab_target.is_some(),
            ddagrab_target,
            capture_system_audio: settings.recorder.capture_system_audio,
            capture_microphone: settings.recorder.capture_microphone,
            mic_device: settings.recorder.mic_device.clone(),
            has_audio_stream: None,
            system_muted: Arc::new(AtomicBool::new(!settings.recorder.capture_system_audio)),
            mic_muted: Arc::new(AtomicBool::new(!settings.recorder.capture_microphone)),
            segments: Vec::new(),
            current_child: None,
            current_audio: None,
            child_exited: Arc::new(AtomicBool::new(false)),
            stopping_expected: Arc::new(AtomicBool::new(false)),
            stderr_tail: Arc::new(Mutex::new(Vec::new())),
            segment_started_at: None,
            accumulated_ms: 0,
            status: "recording".to_string(),
        };

        if let Err(err) = Self::spawn_next_segment(sink, &mut sess) {
            let _ = std::fs::remove_dir_all(&temp_dir);
            return Err(err);
        }
        self.session = Some(sess);

        let payload = self.snapshot_state();
        emit_event(sink, "mincapture://recorder-state", &payload);
        Ok(payload)
    }

    fn build_segment_args(
        sess: &ActiveRecordingSession,
        use_ddagrab: bool,
        audio_pipe: Option<&str>,
        seg_path: &Path,
    ) -> Vec<String> {
        let mut args: Vec<String> = vec![
            "-y".into(),
            "-hide_banner".into(),
            "-loglevel".into(),
            "warning".into(),
        ];

        let mut ddagrab_active = false;
        if use_ddagrab {
            if let Some((out_idx, rel_x, rel_y)) = sess.ddagrab_target {
                let dda = format!(
                    "ddagrab=output_idx={out_idx}:framerate={}:offset_x={rel_x}:offset_y={rel_y}:video_size={}x{}:draw_mouse=1,hwdownload,format=bgra",
                    sess.fps, sess.width, sess.height
                );
                args.extend(["-filter_complex".into(), format!("{dda}[vout]")]);
                ddagrab_active = true;
            }
        }

        if !ddagrab_active {
            args.extend([
                "-thread_queue_size".into(),
                "512".into(),
                "-f".into(),
                "gdigrab".into(),
                "-framerate".into(),
                sess.fps.to_string(),
                "-offset_x".into(),
                sess.x.to_string(),
                "-offset_y".into(),
                sess.y.to_string(),
                "-video_size".into(),
                format!("{}x{}", sess.width, sess.height),
                "-draw_mouse".into(),
                "1".into(),
                "-i".into(),
                "desktop".into(),
            ]);
        }

        if let Some(pipe_name) = audio_pipe {
            args.extend([
                "-thread_queue_size".into(),
                "512".into(),
                "-f".into(),
                "s16le".into(),
                "-ar".into(),
                MIX_SAMPLE_RATE.to_string(),
                "-ac".into(),
                MIX_CHANNELS.to_string(),
                "-i".into(),
                pipe_name.to_string(),
            ]);
        }

        if ddagrab_active {
            args.extend(["-map".into(), "[vout]".into()]);
            if audio_pipe.is_some() {
                args.extend(["-map".into(), "0:a:0".into()]);
            }
        }

        // Video encoder profile (VP9 for WebM, GPU NVENC/QSV/AMF or CPU x264 for MP4/MKV)
        match sess.encoder.as_str() {
            "libvpx-vp9" => {
                args.extend([
                    "-c:v".into(),
                    "libvpx-vp9".into(),
                    "-crf".into(),
                    sess.quality_cq.clamp(18, 40).to_string(),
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
                    "-pix_fmt".into(),
                    "yuv420p".into(),
                ]);
            }
            "h264_nvenc" | "hevc_nvenc" | "av1_nvenc" => {
                args.extend([
                    "-c:v".into(),
                    sess.encoder.clone(),
                    "-preset".into(),
                    "p4".into(),
                    "-tune".into(),
                    "hq".into(),
                    "-rc".into(),
                    "vbr".into(),
                    "-cq".into(),
                    sess.quality_cq.to_string(),
                    "-b:v".into(),
                    "0".into(),
                    "-pix_fmt".into(),
                    "yuv420p".into(),
                ]);
            }
            "h264_qsv" => {
                args.extend([
                    "-c:v".into(),
                    "h264_qsv".into(),
                    "-preset".into(),
                    "medium".into(),
                    "-global_quality".into(),
                    sess.quality_cq.to_string(),
                    "-pix_fmt".into(),
                    "nv12".into(),
                ]);
            }
            "h264_amf" => {
                let qp = sess.quality_cq.to_string();
                args.extend([
                    "-c:v".into(),
                    "h264_amf".into(),
                    "-rc".into(),
                    "cqp".into(),
                    "-qp_i".into(),
                    qp.clone(),
                    "-qp_p".into(),
                    qp,
                    "-pix_fmt".into(),
                    "yuv420p".into(),
                ]);
            }
            _ => {
                args.extend([
                    "-c:v".into(),
                    "libx264".into(),
                    "-preset".into(),
                    "veryfast".into(),
                    "-crf".into(),
                    sess.quality_cq.to_string(),
                    "-pix_fmt".into(),
                    "yuv420p".into(),
                ]);
            }
        }

        if audio_pipe.is_some() {
            if sess.format == "webm" {
                args.extend(["-c:a".into(), "libopus".into(), "-b:a".into(), "160k".into()]);
            } else {
                args.extend(["-c:a".into(), "aac".into(), "-b:a".into(), "192k".into()]);
            }
        }

        args.push(seg_path.to_string_lossy().to_string());
        args
    }

    fn spawn_ffmpeg_attempt(
        ffmpeg: &Path,
        sink: &EventSink,
        sess: &mut ActiveRecordingSession,
        use_ddagrab: bool,
        seg_index: usize,
        seg_path: &Path,
    ) -> Result<(Child, Option<AudioMixerHandle>), String> {
        let want_audio = sess
            .has_audio_stream
            .unwrap_or(sess.capture_system_audio || sess.capture_microphone);
        let audio_handle = if want_audio {
            let pipe_id = format!("{}_{}_{}", &sess.id[..8], seg_index, if use_ddagrab { "d" } else { "g" });
            match start_wasapi_pipe_mixer(
                sink.clone(),
                &pipe_id,
                sess.capture_system_audio,
                sess.capture_microphone,
                sess.mic_device.clone(),
                sess.system_muted.clone(),
                sess.mic_muted.clone(),
            ) {
                Ok(h) => Some(h),
                Err(err) => {
                    if sess.has_audio_stream == Some(true) {
                        return Err(format!("Không thể khôi phục luồng âm thanh sau khi tiếp tục: {err}"));
                    }
                    tracing::warn!("Quick recorder audio mixer failed, continuing video-only: {err}");
                    None
                }
            }
        } else {
            None
        };

        let args = Self::build_segment_args(
            sess,
            use_ddagrab,
            audio_handle.as_ref().map(|h| h.pipe_name.as_str()),
            seg_path,
        );

        let mut cmd = Command::new(ffmpeg);
        cmd.args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        #[cfg(target_os = "windows")]
        cmd.creation_flags(CREATE_NO_WINDOW);

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Failed launching FFmpeg recorder: {e}"))?;
        crate::platform::job_object::assign_child_to_kill_job(&child);

        sess.child_exited = Arc::new(AtomicBool::new(false));
        sess.stopping_expected = Arc::new(AtomicBool::new(false));
        if let Ok(mut tail) = sess.stderr_tail.lock() {
            tail.clear();
        }
        // Always drain stderr on a dedicated thread so Windows' 4KB pipe buffer NEVER deadlocks FFmpeg!
        // When FFmpeg exits unexpectedly, stderr reaches EOF and notifies the HUD & Main window immediately.
        if let Some(stderr) = child.stderr.take() {
            let tail = sess.stderr_tail.clone();
            let exited_flag = sess.child_exited.clone();
            let expected_stop = sess.stopping_expected.clone();
            let sink_watch = sink.clone();
            let err_state_template = RecordingStatePayload {
                status: "error".to_string(),
                elapsed_ms: sess.accumulated_ms,
                encoder: sess.encoder.clone(),
                fps: sess.fps,
                mic_muted: sess.mic_muted.load(Ordering::Relaxed),
                system_muted: sess.system_muted.load(Ordering::Relaxed),
                width: sess.width,
                height: sess.height,
            };
            let started_at_watch = Instant::now();
            std::thread::spawn(move || {
                let reader = BufReader::new(stderr);
                for line in reader.lines().map_while(Result::ok) {
                    if !line.trim().is_empty() {
                        tracing::warn!("[ffmpeg:quickrec] {line}");
                        if let Ok(mut g) = tail.lock() {
                            if g.len() >= 48 {
                                g.remove(0);
                            }
                            g.push(line);
                        }
                    }
                }
                exited_flag.store(true, Ordering::Release);
                if !expected_stop.load(Ordering::Acquire) {
                    let mut payload = err_state_template;
                    payload.elapsed_ms = payload
                        .elapsed_ms
                        .saturating_add(started_at_watch.elapsed().as_millis() as u64);
                    let detail = tail
                        .lock()
                        .map(|g| {
                            g.iter()
                                .rev()
                                .take(3)
                                .rev()
                                .cloned()
                                .collect::<Vec<_>>()
                                .join(" | ")
                        })
                        .unwrap_or_default();
                    let msg = if detail.is_empty() {
                        "Quick Recorder FFmpeg stopped unexpectedly.".to_string()
                    } else {
                        format!("Quick Recorder FFmpeg stopped unexpectedly: {detail}")
                    };
                    emit_event(&sink_watch, "mincapture://recorder-state", &payload);
                    emit_event(&sink_watch, "mincapture://capture-error", &msg);
                }
            });
        }

        // Brief startup health check (~180ms) catches immediate ddagrab/encoder initialization errors
        std::thread::sleep(Duration::from_millis(180));
        if let Ok(Some(status)) = child.try_wait() {
            sess.stopping_expected.store(true, Ordering::SeqCst);
            if let Some(ah) = audio_handle {
                ah.stop();
            }
            let tail_msg = sess
                .stderr_tail
                .lock()
                .map(|g| g.iter().rev().take(4).rev().cloned().collect::<Vec<_>>().join(" | "))
                .unwrap_or_default();
            return Err(format!(
                "FFmpeg exited immediately ({status}): {tail_msg}"
            ));
        }

        if sess.has_audio_stream.is_none() {
            sess.has_audio_stream = Some(audio_handle.is_some());
        }
        Ok((child, audio_handle))
    }

    fn spawn_next_segment(sink: &EventSink, sess: &mut ActiveRecordingSession) -> Result<(), String> {
        let ffmpeg = resolve_ffmpeg_binary().ok_or_else(|| "FFmpeg missing".to_string())?;
        let seg_index = sess.segments.len() + 1;
        let seg_ext = if sess.format == "webm" { "webm" } else { "mkv" };
        let seg_path = sess.temp_dir.join(format!("part_{seg_index:03}.{seg_ext}"));

        let result = if sess.use_ddagrab {
            match Self::spawn_ffmpeg_attempt(&ffmpeg, sink, sess, true, seg_index, &seg_path) {
                Ok(ok) => Ok(ok),
                Err(dda_err) => {
                    tracing::warn!("ddagrab failed ({dda_err}), falling back to gdigrab");
                    sess.use_ddagrab = false;
                    let _ = std::fs::remove_file(&seg_path);
                    Self::spawn_ffmpeg_attempt(&ffmpeg, sink, sess, false, seg_index, &seg_path)
                }
            }
        } else {
            Self::spawn_ffmpeg_attempt(&ffmpeg, sink, sess, false, seg_index, &seg_path)
        };

        let (child, audio_handle) = result?;
        sess.segments.push(seg_path);
        sess.current_child = Some(child);
        sess.current_audio = audio_handle;
        sess.segment_started_at = Some(Instant::now());
        sess.status = "recording".to_string();
        Ok(())
    }

    fn stop_active_segment(sess: &mut ActiveRecordingSession) {
        sess.stopping_expected.store(true, Ordering::SeqCst);
        if let Some(started) = sess.segment_started_at.take() {
            sess.accumulated_ms += started.elapsed().as_millis() as u64;
        }

        // 1. Ask FFmpeg to gracefully finalize the Matroska/WebM segment via stdin 'q'
        if let Some(mut child) = sess.current_child.take() {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(b"q\n");
                let _ = stdin.flush();
            }

            // Signal audio pipe stop (non-blocking) so FFmpeg sees clean audio EOF immediately
            if let Some(ref audio) = sess.current_audio {
                audio.signal_stop();
            }

            // 2. Wait for FFmpeg BEFORE joining audio threads so ConnectNamedPipe/WriteFile can never deadlock
            let deadline = Instant::now() + Duration::from_secs(4);
            loop {
                match child.try_wait() {
                    Ok(Some(_)) => break,
                    Ok(None) if Instant::now() < deadline => {
                        std::thread::sleep(Duration::from_millis(40));
                    }
                    _ => {
                        let _ = child.kill();
                        let _ = child.wait();
                        break;
                    }
                }
            }
        }

        // 3. Join & clean up audio threads (guaranteed <10ms thanks to overlapped cancellation)
        if let Some(audio) = sess.current_audio.take() {
            audio.stop();
        }
    }

    pub fn pause(&mut self, sink: &EventSink) -> Result<RecordingStatePayload, String> {
        let Some(ref mut sess) = self.session else {
            return Err("No active recording".to_string());
        };
        if sess.status == "recording" {
            Self::stop_active_segment(sess);
            sess.status = "paused".to_string();
        }
        let payload = self.snapshot_state();
        emit_event(sink, "mincapture://recorder-state", &payload);
        Ok(payload)
    }

    pub fn resume(&mut self, sink: &EventSink) -> Result<RecordingStatePayload, String> {
        let Some(ref mut sess) = self.session else {
            return Err("No active recording".to_string());
        };
        if sess.status == "paused" {
            Self::spawn_next_segment(sink, sess)?;
        }
        let payload = self.snapshot_state();
        emit_event(sink, "mincapture://recorder-state", &payload);
        Ok(payload)
    }

    pub fn set_mute(
        &mut self,
        sink: &EventSink,
        mic_muted: Option<bool>,
        system_muted: Option<bool>,
    ) -> Result<RecordingStatePayload, String> {
        if let Some(ref sess) = self.session {
            if let Some(m) = mic_muted {
                sess.mic_muted.store(m, Ordering::Relaxed);
            }
            if let Some(s) = system_muted {
                sess.system_muted.store(s, Ordering::Relaxed);
            }
        }
        let payload = self.snapshot_state();
        emit_event(sink, "mincapture://recorder-state", &payload);
        Ok(payload)
    }

    /// Force-terminates any active recording cleanly on app exit so no orphan FFmpeg process remains.
    /// CRITICAL: Preserves `temp_dir` if any valid `.mkv` segments were already written so sudden
    /// app termination never destroys recorded footage.
    pub fn force_stop(&mut self) {
        if let Some(mut sess) = self.session.take() {
            Self::stop_active_segment(&mut sess);
            let has_valid_segments = sess
                .segments
                .iter()
                .any(|p| std::fs::metadata(p).map(|m| m.len() > 256).unwrap_or(false));
            if has_valid_segments {
                tracing::warn!(
                    "Preserving unfinished quick-recording .mkv segments on shutdown at: {}",
                    sess.temp_dir.display()
                );
            } else {
                let _ = std::fs::remove_dir_all(&sess.temp_dir);
            }
        }
    }

    pub fn stop(&mut self, sink: &EventSink) -> Result<CaptureRecord, String> {
        if let Some(ref mut sess) = self.session {
            sess.status = "finalizing".to_string();
            emit_event(sink, "mincapture://recorder-state", &self.snapshot_state());
        }

        let mut sess = self
            .session
            .take()
            .ok_or_else(|| "No active recording to stop".to_string())?;

        Self::stop_active_segment(&mut sess);

        let finalize_res = Self::finalize_recording(&sess);
        // CRITICAL: Never destroy crash-safe `.mkv` segments if finalization/remux fails!
        if finalize_res.is_ok() {
            let _ = std::fs::remove_dir_all(&sess.temp_dir);
        } else {
            tracing::error!(
                "Preserving temporary recording segments for manual recovery at: {}",
                sess.temp_dir.display()
            );
        }
        emit_event(
            sink,
            "mincapture://recorder-state",
            &RecordingStatePayload::default(),
        );
        finalize_res.map_err(|err| {
            format!(
                "{err} (raw .mkv segments preserved at: {})",
                sess.temp_dir.display()
            )
        })
    }

    fn finalize_recording(sess: &ActiveRecordingSession) -> Result<CaptureRecord, String> {
        let ffmpeg = resolve_ffmpeg_binary().ok_or_else(|| "FFmpeg missing".to_string())?;
        let valid_segments: Vec<&PathBuf> = sess
            .segments
            .iter()
            .filter(|p| std::fs::metadata(p).map(|m| m.len() > 256).unwrap_or(false))
            .collect();

        if valid_segments.is_empty() {
            let err_hint = sess
                .stderr_tail
                .lock()
                .map(|g| g.iter().rev().take(3).rev().cloned().collect::<Vec<_>>().join(" | "))
                .unwrap_or_default();
            return Err(if err_hint.is_empty() {
                "No video frames were captured".to_string()
            } else {
                format!("No video frames were captured ({err_hint})")
            });
        }

        std::fs::create_dir_all(&sess.save_dir).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(&sess.thumbs_dir).map_err(|e| e.to_string())?;

        let ext = match sess.format.as_str() {
            "webm" => "webm",
            "mkv" => "mkv",
            _ => "mp4",
        };
        let filename = format_capture_filename(&sess.file_template, ext);
        let out_path = sess.save_dir.join(&filename);
        let out_str = out_path.to_string_lossy().to_string();

        let concat_list = sess.temp_dir.join("concat.txt");
        let list_body = valid_segments
            .iter()
            .map(|p| {
                let escaped = p.to_string_lossy().replace('\'', "'\\''");
                format!("file '{escaped}'")
            })
            .collect::<Vec<_>>()
            .join("\n");
        std::fs::write(&concat_list, list_body).map_err(|e| e.to_string())?;

        let mut mux_args: Vec<String> = vec![
            "-y".into(),
            "-hide_banner".into(),
            "-loglevel".into(),
            "error".into(),
            "-f".into(),
            "concat".into(),
            "-safe".into(),
            "0".into(),
            "-i".into(),
            concat_list.to_string_lossy().to_string(),
            "-c".into(),
            "copy".into(),
        ];
        if ext == "mp4" {
            mux_args.extend(["-movflags".into(), "+faststart".into()]);
        }
        mux_args.push(out_str.clone());

        let mut mux = Command::new(&ffmpeg);
        mux.args(&mux_args);
        #[cfg(target_os = "windows")]
        mux.creation_flags(CREATE_NO_WINDOW);

        let status = mux
            .output()
            .map_err(|e| format!("FFmpeg concat failed: {e}"))?;
        if !status.status.success() {
            return Err(format!(
                "FFmpeg finalize error: {}",
                String::from_utf8_lossy(&status.stderr)
            ));
        }

        // Extract cover thumbnail frame
        let rec_id = Uuid::new_v4().to_string();
        let thumb_path = sess.thumbs_dir.join(format!("{rec_id}.png"));
        let seek_pos = if sess.accumulated_ms >= 400 { "0.2" } else { "0.0" };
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
            "scale='min(480,iw)':-2",
            &thumb_path.to_string_lossy(),
        ]);
        #[cfg(target_os = "windows")]
        th.creation_flags(CREATE_NO_WINDOW);
        let _ = th.output();

        let file_size = std::fs::metadata(&out_path).map(|m| m.len()).unwrap_or(0);
        let title = filename
            .strip_suffix(&format!(".{ext}"))
            .unwrap_or(&filename)
            .to_string();

        let capture_backend = if sess.use_ddagrab { "ddagrab" } else { "gdigrab" };
        Ok(CaptureRecord {
            id: rec_id,
            kind: "recording".to_string(),
            title,
            file_path: out_str,
            thumb_path: if thumb_path.exists() {
                Some(thumb_path.to_string_lossy().to_string())
            } else {
                None
            },
            width: sess.width,
            height: sess.height,
            duration_ms: Some(sess.accumulated_ms),
            file_size_bytes: file_size,
            source_app: Some(format!("{} {}fps ({capture_backend})", sess.encoder, sess.fps)),
            ocr_text: String::new(),
            ocr_blocks_json: None,
            tags: format!("video,{},{capture_backend}", sess.encoder),
            is_favorite: false,
            created_at: chrono::Utc::now().to_rfc3339(),
        })
    }
}

impl Drop for RecorderController {
    fn drop(&mut self) {
        self.force_stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_recording_rect_keeps_region_inside_virtual_desktop_and_even() {
        // Negative secondary monitor at -1920..0, primary 0..1920 => virtual (-1920, 0, 3840, 1080)
        let (x, y, w, h) = clamp_recording_rect(-1950, -20, 3901, 1205, -1920, 0, 3840, 1080);
        assert_eq!(x, -1920);
        assert_eq!(y, 0);
        assert_eq!(w, 3840);
        assert_eq!(h, 1080);
        assert_eq!(w % 2, 0);
        assert_eq!(h % 2, 0);

        // Odd small selection near bottom-right corner
        let (x2, y2, w2, h2) = clamp_recording_rect(1900, 1060, 25, 25, 0, 0, 1920, 1080);
        assert_eq!(x2, 1888);
        assert_eq!(y2, 1048);
        assert_eq!(w2, 32);
        assert_eq!(h2, 32);
    }
}
