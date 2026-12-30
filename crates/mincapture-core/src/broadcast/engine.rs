use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use crate::events::{emit_event, EventSink};
use uuid::Uuid;

use crate::broadcast::audio_mixer::BroadcastAudioEngine;
use crate::broadcast::compositor::{
    encode_preview_rgba_packet, transition_mode_id, GpuCompositor,
};
use crate::broadcast::model::{BroadcastProject, BroadcastRuntimeStatus};
use crate::broadcast::output::{
    concat_and_remux_segments, order_replay_segments, pick_encoder, pick_rtmp_encoder,
    query_disk_free_gb, FfmpegPipeSink,
};
use crate::broadcast::sources::SourceManager;
use crate::broadcast::virtual_cam::{VirtualCamFrame, VirtualCamSink};
use crate::platform::HighResTimerGuard;
use crate::storage::db::CaptureRecord;

#[derive(Default)]
pub struct BroadcastPreviewCache {
    pub program_packet: Option<Arc<Vec<u8>>>,
    pub preview_packet: Option<Arc<Vec<u8>>>,
    pub program_rgba: Option<Arc<Vec<u8>>>,
    pub preview_rgba: Option<Arc<Vec<u8>>>,
    pub raw_width: u32,
    pub raw_height: u32,
    pub seq: u64,
}

#[derive(serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct FrameTickEvent {
    seq: u64,
    has_preview: bool,
}

struct ActiveTransition {
    from_scene_id: String,
    to_scene_id: String,
    started_at: Instant,
    duration_ms: u32,
    mode: u32,
}

struct ActiveRecordJob {
    id: String,
    temp_dir: PathBuf,
    segments: Vec<PathBuf>,
    sink: Option<FfmpegPipeSink>,
    started_at: Option<Instant>,
    accumulated_ms: u64,
    paused: bool,
    width: u32,
    height: u32,
    encoder: String,
}

struct ActiveReplayJob {
    temp_dir: PathBuf,
    sink: FfmpegPipeSink,
    width: u32,
    height: u32,
    duration_sec: u32,
}

struct ActiveStreamJob {
    sink: FfmpegPipeSink,
    started_at: Instant,
    encoder: String,
    target_fps: u32,
    redaction_secret: String,
}

struct PreviewEncodeJob {
    width: u32,
    height: u32,
    program_rgba: Arc<Vec<u8>>,
    preview_rgba: Option<Arc<Vec<u8>>>,
}

#[derive(Default)]
struct OutputSlots {
    record: Option<ActiveRecordJob>,
    replay: Option<ActiveReplayJob>,
    stream: Option<ActiveStreamJob>,
    virtual_cam: Option<VirtualCamSink>,
}

type VideoSenderTx = SyncSender<Arc<Vec<u8>>>;
type VideoSendersSplit = (Vec<VideoSenderTx>, Option<(VideoSenderTx, u32)>);

impl OutputSlots {
    /// Returns `(record/replay full-rate senders, optional (stream_sender, stream_fps))`
    /// so RTMP capped at 60fps never receives 120fps frames from a high-refresh canvas!
    fn video_senders(&self) -> VideoSendersSplit {
        let mut full_rate = Vec::new();
        if let Some(ref r) = self.record {
            if !r.paused {
                if let Some(ref s) = r.sink {
                    if let Some(ref tx) = s.video_tx {
                        full_rate.push(tx.clone());
                    }
                }
            }
        }
        if let Some(ref rp) = self.replay {
            if let Some(ref tx) = rp.sink.video_tx {
                full_rate.push(tx.clone());
            }
        }
        let stream_tx = self.stream.as_ref().and_then(|st| {
            st.sink
                .video_tx
                .as_ref()
                .map(|tx| (tx.clone(), st.target_fps))
        });
        (full_rate, stream_tx)
    }

    fn virtual_cam_sender(&self) -> Option<SyncSender<VirtualCamFrame>> {
        self.virtual_cam.as_ref().map(|v| v.tx.clone())
    }

    fn has_ffmpeg_output(&self) -> bool {
        self.record.is_some() || self.replay.is_some() || self.stream.is_some()
    }

    fn has_any_active(&self) -> bool {
        self.has_ffmpeg_output() || self.virtual_cam.is_some()
    }
}

struct PreviewWorkerHandle {
    stop: Arc<AtomicBool>,
    finished: Arc<AtomicBool>,
    join: Option<std::thread::JoinHandle<()>>,
}

#[derive(Default)]
struct PreviewRuntime {
    subscribers: usize,
    worker: Option<PreviewWorkerHandle>,
}

pub struct BroadcastEngine {
    project_path: PathBuf,
    data_dir: PathBuf,
    pub project: Arc<RwLock<BroadcastProject>>,
    pub preview_cache: Arc<RwLock<BroadcastPreviewCache>>,
    pub status: Arc<RwLock<BroadcastRuntimeStatus>>,
    audio_engine: Arc<Mutex<BroadcastAudioEngine>>,
    outputs: Arc<Mutex<OutputSlots>>,
    transition: Arc<Mutex<Option<ActiveTransition>>>,
    tbar_progress: Arc<Mutex<Option<f32>>>,
    runtime: Arc<Mutex<PreviewRuntime>>,
    dropped_frames: Arc<AtomicU64>,
    total_frames: Arc<AtomicU64>,
    raw_preview_mode: Arc<AtomicBool>,
    main_preview_visible: Arc<AtomicBool>,
    popout_preview_visible: Arc<AtomicBool>,
    stream_reconnect_cancel: Arc<AtomicBool>,
    stream_reconnecting: Arc<AtomicBool>,
    stream_reconnect_attempt: Arc<std::sync::atomic::AtomicU32>,
}

impl BroadcastEngine {
    pub fn init(data_dir: &Path, is_primary_instance: bool) -> Self {
        // Only sweep orphaned `tmp_replay` dirs from the primary instance so a secondary launch
        // can never destroy an active Replay Buffer belonging to the running instance.
        if is_primary_instance {
            let _ = std::fs::remove_dir_all(data_dir.join("tmp_replay"));
        }

        let project_path = data_dir.join("broadcast_project.json");
        let project = BroadcastProject::load_or_default(&project_path);
        let audio = BroadcastAudioEngine::default();
        audio.update_channels(project.audio_channels.clone());

        Self {
            project_path,
            data_dir: data_dir.to_path_buf(),
            project: Arc::new(RwLock::new(project)),
            preview_cache: Arc::new(RwLock::new(BroadcastPreviewCache::default())),
            status: Arc::new(RwLock::new(BroadcastRuntimeStatus::default())),
            audio_engine: Arc::new(Mutex::new(audio)),
            outputs: Arc::new(Mutex::new(OutputSlots::default())),
            transition: Arc::new(Mutex::new(None)),
            tbar_progress: Arc::new(Mutex::new(None)),
            runtime: Arc::new(Mutex::new(PreviewRuntime::default())),
            dropped_frames: Arc::new(AtomicU64::new(0)),
            total_frames: Arc::new(AtomicU64::new(0)),
            raw_preview_mode: Arc::new(AtomicBool::new(false)),
            main_preview_visible: Arc::new(AtomicBool::new(true)),
            popout_preview_visible: Arc::new(AtomicBool::new(false)),
            stream_reconnect_cancel: Arc::new(AtomicBool::new(false)),
            stream_reconnecting: Arc::new(AtomicBool::new(false)),
            stream_reconnect_attempt: Arc::new(std::sync::atomic::AtomicU32::new(0)),
        }
    }

    /// Enables zero-copy 60 FPS full-resolution raw RGBA preview delivery.
    pub fn set_raw_preview_mode(&self, enabled: bool) {
        self.raw_preview_mode.store(enabled, Ordering::SeqCst);
    }

    /// Tracks preview visibility independently for `main` vs `broadcast` popout so minimizing `main`
    /// never freezes a Monitor-2 popout, while hiding BOTH windows pauses preview rendering cleanly.
    pub fn set_window_preview_visible(&self, label: &str, visible: bool) {
        if label == "broadcast" {
            self.popout_preview_visible.store(visible, Ordering::Relaxed);
        } else {
            self.main_preview_visible.store(visible, Ordering::Relaxed);
        }
    }

    /// Pauses or resumes `main` window preview visibility (compat helper).
    pub fn set_preview_visible(&self, visible: bool) {
        self.main_preview_visible.store(visible, Ordering::Relaxed);
    }

    pub fn is_preview_visible(&self) -> bool {
        self.main_preview_visible.load(Ordering::Relaxed)
            || self.popout_preview_visible.load(Ordering::Relaxed)
    }

    /// Fetches the latest downscaled Zero-JPEG binary RGBA preview packet if newer than `since_seq`.
    pub fn latest_preview_packet(&self, preview: bool, since_seq: u64) -> Option<Arc<Vec<u8>>> {
        let cache = self.preview_cache.read().ok()?;
        if cache.seq == 0 || cache.seq == since_seq {
            return None;
        }
        if preview {
            cache
                .preview_packet
                .as_ref()
                .or(cache.program_packet.as_ref())
                .cloned()
        } else {
            cache.program_packet.as_ref().cloned()
        }
    }

    /// Returns the latest raw RGBA8 frame `(seq, width, height, pixels)` without JPEG encoding.
    pub fn latest_raw_frame(&self, preview: bool) -> Option<(u64, u32, u32, Arc<Vec<u8>>)> {
        let cache = self.preview_cache.read().ok()?;
        let pixels = if preview {
            cache
                .preview_rgba
                .as_ref()
                .or(cache.program_rgba.as_ref())?
                .clone()
        } else {
            cache.program_rgba.as_ref()?.clone()
        };
        if cache.raw_width == 0 || cache.raw_height == 0 {
            return None;
        }
        Some((cache.seq, cache.raw_width, cache.raw_height, pixels))
    }

    pub fn get_project(&self) -> Result<BroadcastProject, String> {
        self.project
            .read()
            .map(|g| g.clone())
            .map_err(|e| e.to_string())
    }

    /// Returns a UI-safe clone with `output.rtmp.stream_key` redacted.
    pub fn get_project_sanitized(&self) -> Result<BroadcastProject, String> {
        self.project
            .read()
            .map(|g| g.sanitized_for_ui())
            .map_err(|e| e.to_string())
    }

    pub fn get_rtmp_stream_key(&self) -> Result<String, String> {
        self.project
            .read()
            .map(|g| g.output.rtmp.stream_key.clone())
            .map_err(|e| e.to_string())
    }

    pub fn set_rtmp_stream_key(&self, key: String) -> Result<BroadcastProject, String> {
        let mut g = self.project.write().map_err(|e| e.to_string())?;
        g.output.rtmp.stream_key = key;
        g.output.rtmp.has_stream_key = !g.output.rtmp.stream_key.trim().is_empty();
        g.save(&self.project_path)?;
        Ok(g.sanitized_for_ui())
    }

    pub fn update_project(&self, mut next: BroadcastProject) -> Result<BroadcastProject, String> {
        // Lock canvas resolution & FPS while an FFmpeg rawvideo sink is actively reading frames
        let locked_ffmpeg = self
            .outputs
            .lock()
            .map(|g| g.has_ffmpeg_output())
            .unwrap_or(false);
        let sanitized = {
            let mut g = self.project.write().map_err(|e| e.to_string())?;
            if locked_ffmpeg {
                next.canvas_width = g.canvas_width;
                next.canvas_height = g.canvas_height;
                next.fps = g.fps;
                next.output.enabled_tracks = g.output.enabled_tracks;
                next.output.audio_bitrate_kbps = g.output.audio_bitrate_kbps;
                next.output.profile = g.output.profile.clone();
            }
            // Preserve stored DPAPI-decrypted stream key when UI submits a sanitized project
            if next.output.rtmp.stream_key.is_empty() && next.output.rtmp.has_stream_key {
                next.output.rtmp.stream_key = g.output.rtmp.stream_key.clone();
            }
            next.output.rtmp.has_stream_key = !next.output.rtmp.stream_key.trim().is_empty();

            if !next.studio_mode {
                if let Ok(mut tb) = self.tbar_progress.lock() {
                    *tb = None;
                }
            }
            next.save(&self.project_path)?;
            *g = next.clone();
            g.sanitized_for_ui()
        };
        if let Ok(audio) = self.audio_engine.lock() {
            audio.update_channels(next.audio_channels.clone());
        }
        Ok(sanitized)
    }

    /// Triggers a scene transition. When `instant` is `true` (e.g. T-Bar dragged >= 92%),
    /// commits directly to the target scene without replaying from 0%, and in Studio Mode
    /// swaps Preview <-> Program (standard OBS Studio behavior).
    pub fn trigger_transition(
        &self,
        target_scene_id: Option<String>,
        instant: bool,
    ) -> Option<BroadcastProject> {
        let Ok(proj) = self.project.read() else {
            return None;
        };
        let to_id = target_scene_id.unwrap_or_else(|| proj.preview_scene_id.clone());
        if to_id == proj.program_scene_id {
            return Some(proj.clone());
        }
        let from_id = proj.program_scene_id.clone();
        let studio_mode = proj.studio_mode;
        let mode = transition_mode_id(&proj.transition.kind);
        let duration_ms = if mode == 0 || instant {
            0
        } else {
            proj.transition.duration_ms.clamp(50, 2000)
        };
        drop(proj);

        if let Ok(mut tb) = self.tbar_progress.lock() {
            *tb = None;
        }
        if let Ok(mut tr) = self.transition.lock() {
            if duration_ms == 0 {
                *tr = None;
            } else {
                *tr = Some(ActiveTransition {
                    from_scene_id: from_id.clone(),
                    to_scene_id: to_id.clone(),
                    started_at: Instant::now(),
                    duration_ms,
                    mode,
                });
            }
        }
        if let Ok(mut proj_w) = self.project.write() {
            proj_w.program_scene_id = to_id;
            if studio_mode {
                // Swap Preview to the outgoing Program scene (OBS Studio standard)
                proj_w.preview_scene_id = from_id;
            }
            if let Err(err) = proj_w.save(&self.project_path) {
                tracing::warn!("Failed persisting scene transition state: {err}");
            }
            return Some(proj_w.sanitized_for_ui());
        }
        None
    }

    pub fn set_tbar(&self, progress: f32) {
        if let Ok(mut tb) = self.tbar_progress.lock() {
            if progress <= 0.005 {
                *tb = None;
            } else {
                *tb = Some(progress.clamp(0.0, 1.0));
            }
        }
    }

    pub fn snapshot_status(&self, save_dir: &Path) -> BroadcastRuntimeStatus {
        let mut st = self.status.read().map(|g| g.clone()).unwrap_or_default();
        st.preview_active = self
            .runtime
            .lock()
            .map(|rt| {
                rt.worker
                    .as_ref()
                    .map(|w| !w.stop.load(Ordering::Relaxed) && !w.finished.load(Ordering::Relaxed))
                    .unwrap_or(false)
            })
            .unwrap_or(false);
        st.dropped_frames = self.dropped_frames.load(Ordering::Relaxed);
        st.total_frames = self.total_frames.load(Ordering::Relaxed);
        st.disk_free_gb = query_disk_free_gb(save_dir);

        st.stream_reconnecting = self.stream_reconnecting.load(Ordering::Relaxed);
        st.stream_reconnect_attempt = self.stream_reconnect_attempt.load(Ordering::Relaxed);

        if let Ok(out) = self.outputs.lock() {
            if let Some(ref r) = out.record {
                st.recording = true;
                st.paused = r.paused;
                st.active_encoder = r.encoder.clone();
                let live = r
                    .started_at
                    .map(|t| t.elapsed().as_millis() as u64)
                    .unwrap_or(0);
                st.record_elapsed_ms = r.accumulated_ms + live;
                st.output_bytes = r
                    .segments
                    .iter()
                    .filter_map(|p| std::fs::metadata(p).ok().map(|m| m.len()))
                    .sum();
            } else {
                st.recording = false;
                st.paused = false;
                st.record_elapsed_ms = 0;
                st.output_bytes = 0;
            }
            st.replay_buffer_active = out.replay.is_some();
            if let Some(ref vc) = out.virtual_cam {
                st.virtual_cam_active = true;
                st.virtual_cam_clients = vc.connected_clients();
            } else {
                st.virtual_cam_active = false;
                st.virtual_cam_clients = 0;
            }
            if let Some(ref s) = out.stream {
                st.streaming = true;
                if st.active_encoder.is_empty() {
                    st.active_encoder = s.encoder.clone();
                }
                st.stream_elapsed_ms = s.started_at.elapsed().as_millis() as u64;
            } else {
                st.streaming = false;
                st.stream_elapsed_ms = 0;
            }
        }
        st
    }

    pub fn start_preview(&self, sink: EventSink, save_dir: PathBuf) -> BroadcastRuntimeStatus {
        self.ensure_compositor_running(sink, save_dir.clone(), true);
        self.snapshot_status(&save_dir)
    }

    fn ensure_compositor_running(&self, sink: EventSink, save_dir: PathBuf, add_subscriber: bool) {
        if let Ok(mut audio) = self.audio_engine.lock() {
            if let Ok(proj) = self.project.read() {
                audio.update_channels(proj.audio_channels.clone());
            }
            audio.ensure_started(sink.clone());
        }

        // Ensure any old stopped worker finishes releasing DX12 / exclusive webcams before spawning a new one
        let old_worker = {
            let Ok(mut rt) = self.runtime.lock() else {
                return;
            };
            if add_subscriber {
                rt.subscribers = rt.subscribers.saturating_add(1);
            }
            if let Some(ref w) = rt.worker {
                if !w.stop.load(Ordering::SeqCst) && !w.finished.load(Ordering::SeqCst) {
                    return;
                }
            }
            rt.worker.take()
        };
        if let Some(mut old) = old_worker {
            old.stop.store(true, Ordering::SeqCst);
            if let Some(h) = old.join.take() {
                let _ = h.join();
            }
        }

        let my_stop = Arc::new(AtomicBool::new(false));
        let my_finished = Arc::new(AtomicBool::new(false));
        let stop_for_handle = my_stop.clone();
        let finished_for_handle = my_finished.clone();

        let project_arc = self.project.clone();
        let preview_cache = self.preview_cache.clone();
        let status_arc = self.status.clone();
        let audio_arc = self.audio_engine.clone();
        let outputs_arc = self.outputs.clone();
        let transition_arc = self.transition.clone();
        let tbar_arc = self.tbar_progress.clone();
        let dropped_arc = self.dropped_frames.clone();
        let total_arc = self.total_frames.clone();
        let raw_preview_arc = self.raw_preview_mode.clone();
        let main_vis_arc = self.main_preview_visible.clone();
        let popout_vis_arc = self.popout_preview_visible.clone();
        let recon_cancel_arc = self.stream_reconnect_cancel.clone();
        let recon_active_arc = self.stream_reconnecting.clone();
        let recon_attempt_arc = self.stream_reconnect_attempt.clone();
        let save_dir_thread = save_dir;

        let join_handle = std::thread::spawn(move || {
            let _timer = HighResTimerGuard::acquire();
            let init_proj = project_arc.read().map(|g| g.clone()).unwrap_or_default();
            let mut compositor =
                match GpuCompositor::new(init_proj.canvas_width, init_proj.canvas_height) {
                    Ok(c) => c,
                    Err(err) => {
                        tracing::error!("wgpu DX12 compositor init failed: {err}");
                        emit_event(
                            &sink,
                            "mincapture://broadcast-error",
                            &format!("GPU Compositor init failed: {err}"),
                        );
                        my_finished.store(true, Ordering::SeqCst);
                        return;
                    }
                };

            let mut source_mgr = SourceManager::default();
            let mut frame_counter: u64 = 0;
            let mut fps_window_start = Instant::now();
            let mut fps_window_frames: u32 = 0;
            let mut last_stats_emit = Instant::now();
            let mut last_preview_push = Instant::now() - Duration::from_secs(1);
            let mut last_vcam_push = Instant::now() - Duration::from_secs(1);
            let mut last_stream_push = Instant::now() - Duration::from_secs(1);
            let mut next_deadline = Instant::now();

            // Dedicated asynchronous Zero-JPEG RGBA preview packetizer thread (never blocks 60 FPS DX12 loop)
            let (preview_tx, preview_rx) =
                std::sync::mpsc::sync_channel::<PreviewEncodeJob>(1);
            let preview_cache_worker = preview_cache.clone();
            let sink_preview_worker = sink.clone();
            let preview_worker = std::thread::spawn(move || {
                let mut local_seq: u64 = preview_cache_worker
                    .read()
                    .map(|c| c.seq)
                    .unwrap_or(0);
                while let Ok(job) = preview_rx.recv() {
                    let next_seq = local_seq.wrapping_add(1).max(1);
                    let Some(prog_pkt) = encode_preview_rgba_packet(
                        &job.program_rgba,
                        job.width,
                        job.height,
                        next_seq,
                    ) else {
                        continue;
                    };
                    let prev_pkt = job.preview_rgba.as_ref().and_then(|rgba| {
                        encode_preview_rgba_packet(rgba, job.width, job.height, next_seq)
                    });
                    let has_prev = prev_pkt.is_some();
                    local_seq = next_seq;
                    if let Ok(mut cache) = preview_cache_worker.write() {
                        cache.program_packet = Some(Arc::new(prog_pkt));
                        cache.preview_packet = prev_pkt.map(Arc::new);
                        cache.program_rgba = Some(job.program_rgba);
                        cache.preview_rgba = job.preview_rgba;
                        cache.raw_width = job.width;
                        cache.raw_height = job.height;
                        cache.seq = next_seq;
                    }
                    emit_event(
                        &sink_preview_worker,
                        "mincapture://broadcast-frame",
                        &FrameTickEvent {
                            seq: next_seq,
                            has_preview: has_prev,
                        },
                    );
                }
            });

            while !my_stop.load(Ordering::Relaxed) {
                let tick_start = Instant::now();
                let proj = project_arc.read().map(|g| g.clone()).unwrap_or_default();
                let target_fps = proj.fps.clamp(15, 120);
                let frame_budget = Duration::from_secs_f64(1.0 / target_fps as f64);

                let ((video_sinks, stream_sink), vcam_tx, rec_ms, has_ffmpeg) = outputs_arc
                    .lock()
                    .map(|g| {
                        let ms = g
                            .record
                            .as_ref()
                            .map(|r| {
                                r.accumulated_ms
                                    + r.started_at
                                        .map(|t| t.elapsed().as_millis() as u64)
                                        .unwrap_or(0)
                            })
                            .unwrap_or(0);
                        (
                            g.video_senders(),
                            g.virtual_cam_sender(),
                            ms,
                            g.has_ffmpeg_output(),
                        )
                    })
                    .unwrap_or_default();

                // NEVER resize rawvideo output dimensions mid-recording/replay/stream!
                if !has_ffmpeg {
                    compositor.resize_if_needed(proj.canvas_width, proj.canvas_height);
                }

                // Resolve active transition BEFORE syncing sources so `from_scene_id` stays alive!
                let tbar_val = tbar_arc.lock().ok().and_then(|g| *g);
                let active_tr = transition_arc.lock().ok().and_then(|mut g| {
                    if let Some(ref tr) = *g {
                        let progress = tr.started_at.elapsed().as_millis() as f32
                            / tr.duration_ms.max(1) as f32;
                        if progress >= 1.0 {
                            *g = None;
                            None
                        } else {
                            Some((
                                tr.from_scene_id.clone(),
                                tr.to_scene_id.clone(),
                                tr.mode,
                                progress,
                            ))
                        }
                    } else {
                        None
                    }
                });

                let vcam_cfg = &proj.output.virtual_cam;
                let vcam_target_scene_id: Option<&str> = if vcam_tx.is_some() {
                    match vcam_cfg.target.as_str() {
                        "preview" => Some(proj.preview_scene_id.as_str()),
                        "scene" => vcam_cfg.scene_id.as_deref(),
                        _ => None,
                    }
                } else {
                    None
                };

                // Keep all sources alive across active transition & Virtual Camera target scene
                let mut extra_keep: Vec<&str> = Vec::new();
                if let Some((ref f_id, ref t_id, _, _)) = active_tr {
                    extra_keep.push(f_id.as_str());
                    extra_keep.push(t_id.as_str());
                }
                if let Some(vs_id) = vcam_target_scene_id {
                    extra_keep.push(vs_id);
                }

                source_mgr.sync_project(&proj, &extra_keep, rec_ms, &audio_arc);
                if frame_counter.is_multiple_of(60) {
                    compositor.retain_sources(&source_mgr.active_source_ids());
                }

                let program_scene = proj
                    .scenes
                    .iter()
                    .find(|s| s.id == proj.program_scene_id)
                    .or_else(|| proj.scenes.first());

                let preview_scene = if proj.studio_mode {
                    proj.scenes
                        .iter()
                        .find(|s| s.id == proj.preview_scene_id)
                        .or(program_scene)
                } else {
                    None
                };

                // Dedicated VCam target scene when VCam needs a scene distinct from Program
                // (works cleanly in BOTH Standard Mode and Studio Mode!)
                let vcam_distinct_scene = if let Some(vs_id) = vcam_target_scene_id {
                    let same_as_program = program_scene.map(|s| s.id.as_str() == vs_id).unwrap_or(false);
                    if same_as_program {
                        None
                    } else {
                        proj.scenes.iter().find(|s| s.id == vs_id)
                    }
                } else {
                    None
                };

                let raw_mode = raw_preview_arc.load(Ordering::Relaxed);
                let ui_visible = main_vis_arc.load(Ordering::Relaxed)
                    || popout_vis_arc.load(Ordering::Relaxed);
                let preview_interval = if raw_mode {
                    Duration::from_millis(16)
                } else {
                    Duration::from_millis(33)
                };
                let need_video = !video_sinks.is_empty()
                    || stream_sink.is_some()
                    || (vcam_tx.is_some() && vcam_distinct_scene.is_none());
                let need_preview = ui_visible && last_preview_push.elapsed() >= preview_interval;

                if let Some(prog_sc) = program_scene {
                    let trans_tuple = if let Some((ref f_id, ref t_id, mode, prog)) = active_tr {
                        let fs = proj.scenes.iter().find(|s| &s.id == f_id);
                        let ts = proj.scenes.iter().find(|s| &s.id == t_id);
                        fs.zip(ts).map(|(a, b)| (a, b, mode, prog))
                    } else if let (Some(tb), Some(prev_sc)) = (tbar_val, preview_scene) {
                        if proj.studio_mode && prev_sc.id != prog_sc.id {
                            Some((prog_sc, prev_sc, transition_mode_id(&proj.transition.kind), tb))
                        } else {
                            None
                        }
                    } else {
                        None
                    };

                    match compositor.render_frame(
                        prog_sc,
                        trans_tuple,
                        preview_scene,
                        vcam_distinct_scene,
                        &source_mgr,
                        need_video,
                        need_preview,
                    ) {
                        Ok(rendered) => {
                            if let Some(rgba) = rendered.program_rgba {
                                // Emit catch-up duplicate frames if a stall caused us to fall behind
                                // frame_budget, keeping rawvideo pipe frame count tightly locked to audio clock.
                                let behind_ticks = Instant::now()
                                    .saturating_duration_since(next_deadline)
                                    .as_secs_f64()
                                    / frame_budget.as_secs_f64();
                                let repeat_count = (1 + behind_ticks.floor() as usize).min(4);

                                if !video_sinks.is_empty() {
                                    for _ in 0..repeat_count {
                                        for tx in &video_sinks {
                                            if tx.try_send(Arc::clone(&rgba)).is_err() {
                                                dropped_arc.fetch_add(1, Ordering::Relaxed);
                                            }
                                        }
                                    }
                                }

                                // Rate-limit RTMP stream frames when canvas FPS > stream FPS (e.g. 120 -> 60)
                                if let Some((ref st_tx, st_fps)) = stream_sink {
                                    let st_interval = Duration::from_secs_f64(0.95 / st_fps.max(15) as f64);
                                    if target_fps <= st_fps {
                                        for _ in 0..repeat_count {
                                            if st_tx.try_send(Arc::clone(&rgba)).is_err() {
                                                dropped_arc.fetch_add(1, Ordering::Relaxed);
                                            }
                                        }
                                        last_stream_push = Instant::now();
                                    } else if last_stream_push.elapsed() >= st_interval {
                                        if st_tx.try_send(Arc::clone(&rgba)).is_err() {
                                            dropped_arc.fetch_add(1, Ordering::Relaxed);
                                        }
                                        last_stream_push = Instant::now();
                                    }
                                }

                                if let Some(ref vc_tx) = vcam_tx {
                                    let vcam_fps = vcam_cfg.fps.clamp(15, 60);
                                    let vcam_interval =
                                        Duration::from_secs_f64(0.92 / vcam_fps as f64);
                                    if last_vcam_push.elapsed() >= vcam_interval {
                                        // Never leak a Program frame when VCam explicitly targets a distinct scene
                                        let vcam_opt = if vcam_distinct_scene.is_some() {
                                            rendered.vcam_rgba.as_ref().map(Arc::clone)
                                        } else {
                                            Some(Arc::clone(&rgba))
                                        };
                                        if let Some(vcam_rgba) = vcam_opt {
                                            let _ = vc_tx.try_send(VirtualCamFrame {
                                                rgba: vcam_rgba,
                                                width: rendered.width,
                                                height: rendered.height,
                                                flip_h: vcam_cfg.mirror_horizontal,
                                                fps: vcam_fps,
                                            });
                                            last_vcam_push = Instant::now();
                                        }
                                    }
                                }

                                if need_preview {
                                    let ui_preview_rgba = if proj.studio_mode {
                                        rendered.preview_rgba
                                    } else {
                                        None
                                    };
                                    if raw_mode {
                                        let has_prev = ui_preview_rgba.is_some();
                                        let seq = if let Ok(mut cache) = preview_cache.write() {
                                            cache.program_rgba = Some(rgba);
                                            cache.preview_rgba = ui_preview_rgba;
                                            cache.raw_width = rendered.width;
                                            cache.raw_height = rendered.height;
                                            cache.seq += 1;
                                            cache.seq
                                        } else {
                                            0
                                        };
                                        emit_event(
                                            &sink,
                                            "mincapture://broadcast-frame",
                                            &FrameTickEvent {
                                                seq,
                                                has_preview: has_prev,
                                            },
                                        );
                                        last_preview_push = Instant::now();
                                    } else if preview_tx
                                        .try_send(PreviewEncodeJob {
                                            width: rendered.width,
                                            height: rendered.height,
                                            program_rgba: rgba,
                                            preview_rgba: ui_preview_rgba,
                                        })
                                        .is_ok()
                                    {
                                        last_preview_push = Instant::now();
                                    }
                                }
                            } else if let (Some(vc_tx), Some(v_rgba)) =
                                (vcam_tx.as_ref(), rendered.vcam_rgba)
                            {
                                let vcam_fps = vcam_cfg.fps.clamp(15, 60);
                                let vcam_interval =
                                    Duration::from_secs_f64(0.92 / vcam_fps as f64);
                                if last_vcam_push.elapsed() >= vcam_interval {
                                    let _ = vc_tx.try_send(VirtualCamFrame {
                                        rgba: v_rgba,
                                        width: rendered.width,
                                        height: rendered.height,
                                        flip_h: vcam_cfg.mirror_horizontal,
                                        fps: vcam_fps,
                                    });
                                    last_vcam_push = Instant::now();
                                }
                            }
                        }
                        Err(err) => {
                            tracing::error!("Broadcast compositor render_frame error: {err}");
                        }
                    }
                }

                let render_ms = tick_start.elapsed().as_secs_f32() * 1000.0;
                frame_counter += 1;
                fps_window_frames += 1;
                total_arc.store(frame_counter, Ordering::Relaxed);

                if last_stats_emit.elapsed() >= Duration::from_millis(500) {
                    let secs = fps_window_start.elapsed().as_secs_f32().max(0.001);
                    let actual_fps = fps_window_frames as f32 / secs;
                    fps_window_start = Instant::now();
                    fps_window_frames = 0;

                    // Health-check active FFmpeg child processes; extract dead sinks BEFORE stopping them
                    // outside `outputs_arc` lock so we NEVER block the compositor for 3.5s!
                    let mut dead_errors: Vec<String> = Vec::new();
                    let mut dead_sinks: Vec<FfmpegPipeSink> = Vec::new();
                    let mut dead_replay_dirs: Vec<PathBuf> = Vec::new();
                    let mut should_reconnect_stream = false;
                    if let Ok(mut out) = outputs_arc.lock() {
                        if let Some(ref mut r) = out.record {
                            if !r.paused {
                                if let Some(ref mut sink) = r.sink {
                                    if let Some(code) = sink.has_exited() {
                                        let detail = sink.recent_errors();
                                        let sid = sink.sink_id.clone();
                                        if let Ok(ae) = audio_arc.lock() {
                                            ae.unregister_sink(&sid);
                                        }
                                        if let Some(st) = r.started_at.take() {
                                            r.accumulated_ms += st.elapsed().as_millis() as u64;
                                        }
                                        if let Some(dead) = r.sink.take() {
                                            dead_sinks.push(dead);
                                        }
                                        r.paused = true;
                                        dead_errors.push(format!(
                                            "Broadcast recording encoder stopped unexpectedly (code {code}): {detail}"
                                        ));
                                    }
                                }
                            }
                        }
                        if let Some(ref mut st_job) = out.stream {
                            if let Some(code) = st_job.sink.has_exited() {
                                let raw_detail = st_job.sink.recent_errors();
                                let detail = crate::platform::crypto::redact_secret(
                                    &raw_detail,
                                    &st_job.redaction_secret,
                                );
                                let sid = st_job.sink.sink_id.clone();
                                if let Ok(ae) = audio_arc.lock() {
                                    ae.unregister_sink(&sid);
                                }
                                if let Some(dead) = out.stream.take() {
                                    dead_sinks.push(dead.sink);
                                }
                                if !recon_cancel_arc.load(Ordering::Acquire) {
                                    should_reconnect_stream = true;
                                }
                                dead_errors.push(format!(
                                    "RTMP livestream disconnected (code {code}): {detail}"
                                ));
                            }
                        }
                        if let Some(ref mut rp) = out.replay {
                            if let Some(code) = rp.sink.has_exited() {
                                let detail = rp.sink.recent_errors();
                                let sid = rp.sink.sink_id.clone();
                                if let Ok(ae) = audio_arc.lock() {
                                    ae.unregister_sink(&sid);
                                }
                                if let Some(dead) = out.replay.take() {
                                    dead_replay_dirs.push(dead.temp_dir);
                                    dead_sinks.push(dead.sink);
                                }
                                dead_errors.push(format!(
                                    "Replay buffer stopped unexpectedly (code {code}): {detail}"
                                ));
                            }
                        }
                    }
                    for dead in dead_sinks {
                        dead.stop();
                    }
                    for td in dead_replay_dirs {
                        let _ = std::fs::remove_dir_all(&td);
                    }
                    for msg in dead_errors {
                        tracing::error!("{msg}");
                        emit_event(&sink, "mincapture://broadcast-error", &msg);
                    }

                    // Automatic RTMP reconnect with exponential backoff (2s -> 4s -> 8s -> 12s -> 16s)
                    if should_reconnect_stream
                        && recon_active_arc
                            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                            .is_ok()
                    {
                        let proj_r = project_arc.clone();
                        let out_r = outputs_arc.clone();
                        let audio_r = audio_arc.clone();
                        let sink_r = sink.clone();
                        let cancel_r = recon_cancel_arc.clone();
                        let active_r = recon_active_arc.clone();
                        let attempt_r = recon_attempt_arc.clone();
                        std::thread::spawn(move || {
                            let delays = [2u64, 4, 8, 12, 16];
                            for (idx, delay_s) in delays.iter().enumerate() {
                                attempt_r.store((idx + 1) as u32, Ordering::Relaxed);
                                for _ in 0..(*delay_s * 10) {
                                    if cancel_r.load(Ordering::Acquire) {
                                        active_r.store(false, Ordering::SeqCst);
                                        attempt_r.store(0, Ordering::Relaxed);
                                        return;
                                    }
                                    std::thread::sleep(Duration::from_millis(100));
                                }
                                let Ok(p) = proj_r.read().map(|g| g.clone()) else {
                                    break;
                                };
                                let server = p.output.rtmp.server_url.trim().trim_end_matches('/');
                                let key = p.output.rtmp.stream_key.trim();
                                if server.is_empty() || key.is_empty() {
                                    break;
                                }
                                let target_url = format!("{server}/{key}");
                                let encoder = pick_rtmp_encoder(&p.output);
                                let w = (p.canvas_width.max(320) & !1).max(320);
                                let h = (p.canvas_height.max(240) & !1).max(240);
                                let sfps = p.fps.clamp(15, 60);
                                match FfmpegPipeSink::spawn(
                                    format!("stream_{}", Uuid::new_v4()),
                                    w,
                                    h,
                                    sfps,
                                    &encoder,
                                    &p.output,
                                    &[0],
                                    true,
                                    vec![
                                        "-rw_timeout".into(),
                                        "15000000".into(),
                                        "-flvflags".into(),
                                        "no_duration_filesize".into(),
                                        "-f".into(),
                                        "flv".into(),
                                        target_url,
                                    ],
                                ) {
                                    Ok(new_sink) => {
                                        if cancel_r.load(Ordering::Acquire) {
                                            new_sink.stop();
                                            break;
                                        }
                                        if let Some(ref atx) = new_sink.audio_tx {
                                            if let Ok(ae) = audio_r.lock() {
                                                ae.register_sink(
                                                    new_sink.sink_id.clone(),
                                                    atx.clone(),
                                                );
                                            }
                                        }
                                        if let Ok(mut out_g) = out_r.lock() {
                                            if out_g.stream.is_none() {
                                                out_g.stream = Some(ActiveStreamJob {
                                                    sink: new_sink,
                                                    started_at: Instant::now(),
                                                    encoder,
                                                    target_fps: sfps,
                                                    redaction_secret: key.to_string(),
                                                });
                                            } else {
                                                new_sink.stop();
                                            }
                                        }
                                        active_r.store(false, Ordering::SeqCst);
                                        attempt_r.store(0, Ordering::Relaxed);
                                        return;
                                    }
                                    Err(err) => {
                                        let safe_err =
                                            crate::platform::crypto::redact_secret(&err, key);
                                        tracing::warn!(
                                            "RTMP reconnect attempt {}/5 failed: {safe_err}",
                                            idx + 1
                                        );
                                    }
                                }
                            }
                            active_r.store(false, Ordering::SeqCst);
                            attempt_r.store(0, Ordering::Relaxed);
                            if !cancel_r.load(Ordering::Acquire) {
                                emit_event(
                                    &sink_r,
                                    "mincapture://broadcast-error",
                                    &"RTMP auto-reconnect failed after 5 attempts.".to_string(),
                                );
                            }
                        });
                    }

                    if let Ok(mut st) = status_arc.write() {
                        st.stream_reconnecting = recon_active_arc.load(Ordering::Relaxed);
                        st.stream_reconnect_attempt = recon_attempt_arc.load(Ordering::Relaxed);
                        st.preview_active = true;
                        st.fps_actual = actual_fps;
                        st.fps_target = target_fps;
                        st.render_time_ms = render_ms;
                        st.dropped_frames = dropped_arc.load(Ordering::Relaxed);
                        st.total_frames = frame_counter;
                        st.bitrate_kbps = proj.output.bitrate_kbps;
                        st.disk_free_gb = query_disk_free_gb(&save_dir_thread);
                        if let Ok(out) = outputs_arc.lock() {
                            st.recording = out.record.is_some();
                            st.paused = out.record.as_ref().map(|r| r.paused).unwrap_or(false);
                            st.replay_buffer_active = out.replay.is_some();
                            st.streaming = out.stream.is_some();
                            st.virtual_cam_active = out.virtual_cam.is_some();
                            st.virtual_cam_clients = out
                                .virtual_cam
                                .as_ref()
                                .map(|v| v.connected_clients())
                                .unwrap_or(0);
                            st.active_encoder = out
                                .record
                                .as_ref()
                                .map(|r| r.encoder.clone())
                                .or_else(|| out.stream.as_ref().map(|s| s.encoder.clone()))
                                .unwrap_or_default();
                            st.output_bytes = out
                                .record
                                .as_ref()
                                .map(|r| {
                                    r.segments
                                        .iter()
                                        .filter_map(|p| std::fs::metadata(p).ok().map(|m| m.len()))
                                        .sum()
                                })
                                .unwrap_or(0);
                            st.record_elapsed_ms = out
                                .record
                                .as_ref()
                                .map(|r| {
                                    r.accumulated_ms
                                        + r.started_at
                                            .map(|t| t.elapsed().as_millis() as u64)
                                            .unwrap_or(0)
                                })
                                .unwrap_or(0);
                            st.stream_elapsed_ms = out
                                .stream
                                .as_ref()
                                .map(|s| s.started_at.elapsed().as_millis() as u64)
                                .unwrap_or(0);
                        }
                        emit_event(&sink, "mincapture://broadcast-stats", &*st);
                    }
                    last_stats_emit = Instant::now();
                }

                // Cumulative deadline pacing with HighResTimerGuard (1ms resolution) eliminates A/V drift
                next_deadline += frame_budget;
                let now = Instant::now();
                if next_deadline > now {
                    std::thread::sleep(next_deadline - now);
                } else if now.duration_since(next_deadline) > Duration::from_millis(200) {
                    next_deadline = now;
                }
            }

            drop(preview_tx);
            let _ = preview_worker.join();
            source_mgr.stop_all(&audio_arc);
            my_finished.store(true, Ordering::SeqCst);
        });

        if let Ok(mut rt) = self.runtime.lock() {
            rt.worker = Some(PreviewWorkerHandle {
                stop: stop_for_handle,
                finished: finished_for_handle,
                join: Some(join_handle),
            });
        }
    }

    fn maybe_stop_compositor_if_idle(&self) {
        let worker_to_stop = {
            let busy = self
                .outputs
                .lock()
                .map(|g| g.has_any_active())
                .unwrap_or(false);
            if let Ok(mut rt) = self.runtime.lock() {
                if rt.subscribers == 0 && !busy {
                    rt.worker.take()
                } else {
                    None
                }
            } else {
                None
            }
        };
        if let Some(mut w) = worker_to_stop {
            w.stop.store(true, Ordering::SeqCst);
            if let Some(h) = w.join.take() {
                let _ = h.join();
            }
            if let Ok(mut audio) = self.audio_engine.lock() {
                audio.stop();
            }
        }
    }

    pub fn stop_preview_if_idle(&self, save_dir: &Path) -> BroadcastRuntimeStatus {
        if let Ok(mut rt) = self.runtime.lock() {
            rt.subscribers = rt.subscribers.saturating_sub(1);
        }
        self.maybe_stop_compositor_if_idle();
        self.snapshot_status(save_dir)
    }

    /// Gracefully shuts down all active Broadcast outputs, FFmpeg processes, VCam, compositor & audio on app exit.
    pub fn shutdown_all(&self) {
        self.stream_reconnect_cancel.store(true, Ordering::SeqCst);
        self.stream_reconnecting.store(false, Ordering::SeqCst);
        self.stream_reconnect_attempt.store(0, Ordering::Relaxed);
        let taken = self.outputs.lock().ok().map(|mut g| {
            (
                g.record.take(),
                g.replay.take(),
                g.stream.take(),
                g.virtual_cam.take(),
            )
        });
        if let Some((rec, rep, strm, vcam)) = taken {
            if let Some(mut r) = rec {
                if let Some(sink) = r.sink.take() {
                    if let Ok(ae) = self.audio_engine.lock() {
                        ae.unregister_sink(&sink.sink_id);
                    }
                    sink.stop();
                }
                let has_valid_segments = r
                    .segments
                    .iter()
                    .any(|p| std::fs::metadata(p).map(|m| m.len() > 256).unwrap_or(false));
                if has_valid_segments {
                    tracing::warn!(
                        "Preserving unfinished broadcast recording .mkv segments on shutdown at: {}",
                        r.temp_dir.display()
                    );
                } else {
                    let _ = std::fs::remove_dir_all(&r.temp_dir);
                }
            }
            if let Some(rp) = rep {
                if let Ok(ae) = self.audio_engine.lock() {
                    ae.unregister_sink(&rp.sink.sink_id);
                }
                rp.sink.stop();
                let _ = std::fs::remove_dir_all(&rp.temp_dir);
            }
            if let Some(s) = strm {
                if let Ok(ae) = self.audio_engine.lock() {
                    ae.unregister_sink(&s.sink.sink_id);
                }
                s.sink.stop();
            }
            if let Some(vc) = vcam {
                vc.stop();
            }
        }
        let worker = self.runtime.lock().ok().and_then(|mut rt| {
            rt.subscribers = 0;
            rt.worker.take()
        });
        if let Some(mut w) = worker {
            w.stop.store(true, Ordering::SeqCst);
            if let Some(h) = w.join.take() {
                let _ = h.join();
            }
        }
        if let Ok(mut audio) = self.audio_engine.lock() {
            audio.stop();
        }
    }

    fn enabled_track_indices(proj: &BroadcastProject) -> Vec<usize> {
        let mut tracks: Vec<usize> = proj
            .output
            .enabled_tracks
            .iter()
            .enumerate()
            .filter_map(|(i, &en)| if en { Some(i) } else { None })
            .collect();
        if tracks.is_empty() {
            tracks.push(0);
        }
        tracks
    }

    fn spawn_record_segment(
        &self,
        job: &mut ActiveRecordJob,
        proj: &BroadcastProject,
    ) -> Result<(), String> {
        let seg_num = job.segments.len() + 1;
        let seg_path = job.temp_dir.join(format!("part_{seg_num:03}.mkv"));
        let tracks = Self::enabled_track_indices(proj);

        let sink = FfmpegPipeSink::spawn(
            format!("rec_{}_{seg_num}", job.id),
            job.width,
            job.height,
            proj.fps.clamp(15, 120),
            &job.encoder,
            &proj.output,
            &tracks,
            false,
            vec![seg_path.to_string_lossy().to_string()],
        )?;

        if let Some(ref audio_tx) = sink.audio_tx {
            if let Ok(audio) = self.audio_engine.lock() {
                audio.register_sink(sink.sink_id.clone(), audio_tx.clone());
            }
        }
        job.segments.push(seg_path);
        job.sink = Some(sink);
        job.started_at = Some(Instant::now());
        job.paused = false;
        Ok(())
    }

    pub fn start_record(&self, sink: EventSink, save_dir: PathBuf) -> Result<BroadcastRuntimeStatus, String> {
        // Check active BEFORE spawning FFmpeg so duplicate calls never leak an orphan process!
        {
            let out = self.outputs.lock().map_err(|e| e.to_string())?;
            if out.record.is_some() {
                return Err("Broadcast recording is already running".to_string());
            }
        }

        self.ensure_compositor_running(sink, save_dir.clone(), false);
        let proj = self.get_project()?;
        let encoder = pick_encoder(&proj.output);

        let id = Uuid::new_v4().to_string();
        let temp_dir = self.data_dir.join("tmp_broadcast_rec").join(&id);
        std::fs::create_dir_all(&temp_dir).map_err(|e| e.to_string())?;

        let mut job = ActiveRecordJob {
            id,
            temp_dir: temp_dir.clone(),
            segments: Vec::new(),
            sink: None,
            started_at: None,
            accumulated_ms: 0,
            paused: false,
            width: (proj.canvas_width.max(320) & !1).max(320),
            height: (proj.canvas_height.max(240) & !1).max(240),
            encoder,
        };

        if let Err(err) = self.spawn_record_segment(&mut job, &proj) {
            let _ = std::fs::remove_dir_all(&temp_dir);
            self.maybe_stop_compositor_if_idle();
            return Err(err);
        }

        let duplicate_sink = {
            let mut out = self.outputs.lock().map_err(|e| e.to_string())?;
            if out.record.is_some() {
                Some((job.sink.take(), job.temp_dir.clone()))
            } else {
                out.record = Some(job);
                None
            }
        };
        if let Some((sink_opt, td)) = duplicate_sink {
            if let Some(sink) = sink_opt {
                if let Ok(audio) = self.audio_engine.lock() {
                    audio.unregister_sink(&sink.sink_id);
                }
                sink.stop();
            }
            let _ = std::fs::remove_dir_all(&td);
            return Err("Broadcast recording is already running".to_string());
        }
        self.dropped_frames.store(0, Ordering::Relaxed);
        Ok(self.snapshot_status(&save_dir))
    }

    pub fn pause_record(&self, save_dir: &Path) -> Result<BroadcastRuntimeStatus, String> {
        let sink_to_stop = {
            let mut out = self.outputs.lock().map_err(|e| e.to_string())?;
            let job = out
                .record
                .as_mut()
                .ok_or_else(|| "No active broadcast recording".to_string())?;
            if !job.paused {
                if let Some(st) = job.started_at.take() {
                    job.accumulated_ms += st.elapsed().as_millis() as u64;
                }
                job.paused = true;
                job.sink.take()
            } else {
                None
            }
        };
        if let Some(sink) = sink_to_stop {
            if let Ok(audio) = self.audio_engine.lock() {
                audio.unregister_sink(&sink.sink_id);
            }
            sink.stop();
        }
        Ok(self.snapshot_status(save_dir))
    }

    pub fn resume_record(&self, save_dir: &Path) -> Result<BroadcastRuntimeStatus, String> {
        let proj = self.get_project()?;
        let mut out = self.outputs.lock().map_err(|e| e.to_string())?;
        let job = out
            .record
            .as_mut()
            .ok_or_else(|| "No active broadcast recording".to_string())?;
        if job.paused {
            self.spawn_record_segment(job, &proj)?;
        }
        drop(out);
        Ok(self.snapshot_status(save_dir))
    }

    pub fn stop_record(
        &self,
        save_dir: &Path,
        thumbs_dir: &Path,
        file_template: &str,
    ) -> Result<CaptureRecord, String> {
        let proj = self.get_project()?;
        let mut job = {
            let mut out = self.outputs.lock().map_err(|e| e.to_string())?;
            out.record
                .take()
                .ok_or_else(|| "No active broadcast recording".to_string())?
        };

        if let Some(st) = job.started_at.take() {
            job.accumulated_ms += st.elapsed().as_millis() as u64;
        }
        if let Some(sink) = job.sink.take() {
            if let Ok(audio) = self.audio_engine.lock() {
                audio.unregister_sink(&sink.sink_id);
            }
            sink.stop();
        }

        let valid: Vec<PathBuf> = job
            .segments
            .into_iter()
            .filter(|p| std::fs::metadata(p).map(|m| m.len() > 256).unwrap_or(false))
            .collect();

        // Respect explicit container selection (mov/webm); only auto-remux when recording MKV
        let target_ext = match proj.output.container.as_str() {
            "mov" => "mov",
            "webm" => "webm",
            "mp4" => "mp4",
            _ if proj.output.auto_remux_mp4 => "mp4",
            _ => "mkv",
        };

        let tracks_count = Self::enabled_track_indices(&proj).len();
        let record = concat_and_remux_segments(
            &valid,
            save_dir,
            thumbs_dir,
            file_template,
            target_ext,
            job.width,
            job.height,
            job.accumulated_ms,
            format!("Broadcast {} {}fps", job.encoder, proj.fps),
            format!("broadcast,{},{}tracks", job.encoder, tracks_count),
        );

        // CRITICAL: Never delete crash-proof `.mkv` segments when remux fails!
        if record.is_ok() {
            let _ = std::fs::remove_dir_all(&job.temp_dir);
        } else {
            tracing::error!(
                "Preserving Broadcast MKV segments for manual recovery at: {}",
                job.temp_dir.display()
            );
        }
        self.maybe_stop_compositor_if_idle();
        record.map_err(|err| {
            format!(
                "{err} (raw .mkv segments preserved at: {})",
                job.temp_dir.display()
            )
        })
    }

    pub fn start_replay(&self, sink: EventSink, save_dir: PathBuf) -> Result<BroadcastRuntimeStatus, String> {
        self.ensure_compositor_running(sink, save_dir.clone(), false);
        let proj = self.get_project()?;
        let encoder = pick_encoder(&proj.output);
        let dur_sec = proj.output.replay_duration_sec.clamp(10, 180);
        // Add +3 headroom slots so both the active write head AND the soon-to-be-overwritten oldest slot stay outside saved window
        let wrap_count = (dur_sec / 2).max(6) + 3;

        let id = Uuid::new_v4().to_string();
        let temp_dir = self.data_dir.join("tmp_replay").join(&id);
        if let Err(e) = std::fs::create_dir_all(&temp_dir) {
            self.maybe_stop_compositor_if_idle();
            return Err(e.to_string());
        }
        let pattern = temp_dir.join("seg_%03d.mkv").to_string_lossy().to_string();

        let w = (proj.canvas_width.max(320) & !1).max(320);
        let h = (proj.canvas_height.max(240) & !1).max(240);
        let tracks = Self::enabled_track_indices(&proj);

        let sink = match FfmpegPipeSink::spawn(
            format!("replay_{id}"),
            w,
            h,
            proj.fps.clamp(15, 120),
            &encoder,
            &proj.output,
            &tracks,
            false,
            vec![
                "-force_key_frames".into(),
                "expr:gte(t,n_forced*2)".into(),
                "-f".into(),
                "segment".into(),
                "-segment_time".into(),
                "2".into(),
                "-segment_wrap".into(),
                wrap_count.to_string(),
                "-reset_timestamps".into(),
                "1".into(),
                pattern,
            ],
        ) {
            Ok(s) => s,
            Err(err) => {
                let _ = std::fs::remove_dir_all(&temp_dir);
                self.maybe_stop_compositor_if_idle();
                return Err(err);
            }
        };

        if let Some(ref audio_tx) = sink.audio_tx {
            if let Ok(audio) = self.audio_engine.lock() {
                audio.register_sink(sink.sink_id.clone(), audio_tx.clone());
            }
        }

        let old_replay = {
            let mut out = self.outputs.lock().map_err(|e| e.to_string())?;
            let old = out.replay.take();
            out.replay = Some(ActiveReplayJob {
                temp_dir,
                sink,
                width: w,
                height: h,
                duration_sec: dur_sec,
            });
            old
        };
        if let Some(old) = old_replay {
            if let Ok(audio) = self.audio_engine.lock() {
                audio.unregister_sink(&old.sink.sink_id);
            }
            old.sink.stop();
            let _ = std::fs::remove_dir_all(&old.temp_dir);
        }

        Ok(self.snapshot_status(&save_dir))
    }

    pub fn save_replay(
        &self,
        save_dir: &Path,
        thumbs_dir: &Path,
        file_template: &str,
    ) -> Result<CaptureRecord, String> {
        let (temp_dir, w, h, dur_sec) = {
            let out = self.outputs.lock().map_err(|e| e.to_string())?;
            let rp = out
                .replay
                .as_ref()
                .ok_or_else(|| "Replay Buffer is not running".to_string())?;
            (rp.temp_dir.clone(), rp.width, rp.height, rp.duration_sec)
        };

        let mut entries = Vec::new();
        if let Ok(rd) = std::fs::read_dir(&temp_dir) {
            for ent in rd.flatten() {
                let p = ent.path();
                if p.extension().and_then(|e| e.to_str()) == Some("mkv") {
                    if let Ok(meta) = ent.metadata() {
                        if meta.len() > 2048 {
                            if let Ok(mt) = meta.modified() {
                                entries.push((p, mt));
                            }
                        }
                    }
                }
            }
        }

        let mut ordered = order_replay_segments(&entries);
        // ALWAYS drop the very newest segment because FFmpeg is actively writing into it
        if ordered.len() <= 1 {
            return Err("Replay Buffer needs a few seconds before saving a clip".to_string());
        }
        ordered.pop();

        // When ring has wrapped, also skip the oldest slot (FFmpeg is about to overwrite it next)
        // and trim to the configured replay window (`dur_sec / 2` segments).
        let max_segs = (dur_sec / 2).max(4) as usize;
        if ordered.len() > max_segs {
            let drop_front = ordered.len() - max_segs;
            ordered.drain(..drop_front);
        } else if ordered.len() >= max_segs && ordered.len() > 2 {
            ordered.remove(0);
        }

        // Snapshot finalized segments into an isolated temp directory so live FFmpeg wraparound
        // can NEVER overwrite or lock a file while concat_and_remux_segments is reading it!
        let snap_dir = std::env::temp_dir().join(format!("mincapture_replay_snap_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&snap_dir).map_err(|e| e.to_string())?;
        let mut snapped: Vec<PathBuf> = Vec::with_capacity(ordered.len());
        for (idx, src) in ordered.iter().enumerate() {
            let dst = snap_dir.join(format!("clip_{idx:03}.mkv"));
            if std::fs::copy(src, &dst).is_ok() {
                snapped.push(dst);
            }
        }

        if snapped.is_empty() {
            let _ = std::fs::remove_dir_all(&snap_dir);
            return Err("Failed snapshotting replay segments".to_string());
        }

        let res = concat_and_remux_segments(
            &snapped,
            save_dir,
            thumbs_dir,
            file_template,
            "mp4",
            w,
            h,
            (snapped.len() as u64) * 2000,
            format!("Replay Buffer ({dur_sec}s)"),
            "replay,broadcast".to_string(),
        );
        let _ = std::fs::remove_dir_all(&snap_dir);
        res
    }

    pub fn stop_replay(&self, save_dir: &Path) -> BroadcastRuntimeStatus {
        let old = self.outputs.lock().ok().and_then(|mut g| g.replay.take());
        if let Some(rp) = old {
            if let Ok(audio) = self.audio_engine.lock() {
                audio.unregister_sink(&rp.sink.sink_id);
            }
            rp.sink.stop();
            let _ = std::fs::remove_dir_all(&rp.temp_dir);
        }
        self.maybe_stop_compositor_if_idle();
        self.snapshot_status(save_dir)
    }

    pub fn start_stream(&self, sink: EventSink, save_dir: PathBuf) -> Result<BroadcastRuntimeStatus, String> {
        {
            let out = self.outputs.lock().map_err(|e| e.to_string())?;
            if out.stream.is_some() {
                return Err("RTMP Livestream is already active".to_string());
            }
        }

        let proj = self.get_project()?;
        let server = proj.output.rtmp.server_url.trim().trim_end_matches('/');
        let key = proj.output.rtmp.stream_key.trim();
        if server.is_empty() || key.is_empty() {
            return Err("RTMP Server URL and Stream Key are required".to_string());
        }
        let server_low = server.to_ascii_lowercase();
        if !server_low.starts_with("rtmp://") && !server_low.starts_with("rtmps://") {
            return Err("RTMP Server URL must start with rtmp:// or rtmps://".to_string());
        }
        let target_url = format!("{server}/{key}");
        self.stream_reconnect_cancel.store(false, Ordering::SeqCst);
        self.stream_reconnecting.store(false, Ordering::SeqCst);
        self.stream_reconnect_attempt.store(0, Ordering::Relaxed);

        self.ensure_compositor_running(sink, save_dir.clone(), false);
        // Always select an H.264 encoder for FLV/RTMP compatibility even if recording uses HEVC/AV1
        let encoder = pick_rtmp_encoder(&proj.output);
        let w = (proj.canvas_width.max(320) & !1).max(320);
        let h = (proj.canvas_height.max(240) & !1).max(240);
        let stream_fps = proj.fps.clamp(15, 60);

        let sink = match FfmpegPipeSink::spawn(
            format!("stream_{}", Uuid::new_v4()),
            w,
            h,
            stream_fps,
            &encoder,
            &proj.output,
            &[0],
            true,
            vec![
                "-rw_timeout".into(),
                "15000000".into(),
                "-flvflags".into(),
                "no_duration_filesize".into(),
                "-f".into(),
                "flv".into(),
                target_url,
            ],
        ) {
            Ok(s) => s,
            Err(err) => {
                self.maybe_stop_compositor_if_idle();
                return Err(crate::platform::crypto::redact_secret(&err, key));
            }
        };

        if let Some(ref audio_tx) = sink.audio_tx {
            if let Ok(audio) = self.audio_engine.lock() {
                audio.register_sink(sink.sink_id.clone(), audio_tx.clone());
            }
        }

        let dup_sink = {
            let mut out = self.outputs.lock().map_err(|e| e.to_string())?;
            if out.stream.is_some() {
                Some(sink)
            } else {
                out.stream = Some(ActiveStreamJob {
                    sink,
                    started_at: Instant::now(),
                    encoder,
                    target_fps: stream_fps,
                    redaction_secret: key.to_string(),
                });
                None
            }
        };
        if let Some(dup) = dup_sink {
            if let Ok(audio) = self.audio_engine.lock() {
                audio.unregister_sink(&dup.sink_id);
            }
            dup.stop();
            return Err("RTMP Livestream is already active".to_string());
        }
        Ok(self.snapshot_status(&save_dir))
    }

    pub fn stop_stream(&self, save_dir: &Path) -> BroadcastRuntimeStatus {
        self.stream_reconnect_cancel.store(true, Ordering::SeqCst);
        self.stream_reconnecting.store(false, Ordering::SeqCst);
        self.stream_reconnect_attempt.store(0, Ordering::Relaxed);
        let old = self.outputs.lock().ok().and_then(|mut g| g.stream.take());
        if let Some(st) = old {
            if let Ok(audio) = self.audio_engine.lock() {
                audio.unregister_sink(&st.sink.sink_id);
            }
            st.sink.stop();
        }
        self.maybe_stop_compositor_if_idle();
        self.snapshot_status(save_dir)
    }

    pub fn start_virtual_cam(
        &self,
        sink: EventSink,
        save_dir: PathBuf,
    ) -> Result<BroadcastRuntimeStatus, String> {
        self.ensure_compositor_running(sink, save_dir.clone(), false);
        let vc_sink = match VirtualCamSink::start() {
            Ok(s) => s,
            Err(err) => {
                self.maybe_stop_compositor_if_idle();
                return Err(err);
            }
        };
        let old_vc = {
            let mut out = self.outputs.lock().map_err(|e| e.to_string())?;
            out.virtual_cam.replace(vc_sink)
        };
        if let Some(old) = old_vc {
            old.stop();
        }
        Ok(self.snapshot_status(&save_dir))
    }

    pub fn stop_virtual_cam(&self, save_dir: &Path) -> BroadcastRuntimeStatus {
        let old = self
            .outputs
            .lock()
            .ok()
            .and_then(|mut g| g.virtual_cam.take());
        if let Some(vc) = old {
            vc.stop();
        }
        self.maybe_stop_compositor_if_idle();
        self.snapshot_status(save_dir)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_visibility_and_packet_seq_deduplication_work() {
        let dir = std::env::temp_dir().join(format!("mincapture_bc_test_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let replay_dir = dir.join("tmp_replay").join("active_session");
        std::fs::create_dir_all(&replay_dir).unwrap();

        // Secondary instance MUST NOT delete tmp_replay!
        let _secondary = BroadcastEngine::init(&dir, false);
        assert!(replay_dir.exists());

        // Primary instance sweeps orphaned tmp_replay
        let engine = BroadcastEngine::init(&dir, true);
        assert!(!dir.join("tmp_replay").exists());

        // Stream key roundtrip preserves key across sanitized UI updates
        let saved = engine.set_rtmp_stream_key("sk_live_abc987".to_string()).unwrap();
        assert!(saved.output.rtmp.stream_key.is_empty());
        assert!(saved.output.rtmp.has_stream_key);
        assert_eq!(engine.get_rtmp_stream_key().unwrap(), "sk_live_abc987");

        // Updating another project field with sanitized payload keeps stream_key intact
        let mut ui_proj = engine.get_project_sanitized().unwrap();
        ui_proj.studio_mode = true;
        let updated = engine.update_project(ui_proj).unwrap();
        assert!(updated.output.rtmp.stream_key.is_empty());
        assert!(updated.output.rtmp.has_stream_key);
        assert_eq!(engine.get_rtmp_stream_key().unwrap(), "sk_live_abc987");

        assert!(engine.is_preview_visible());
        engine.set_preview_visible(false);
        assert!(!engine.is_preview_visible());
        engine.set_preview_visible(true);
        assert!(engine.is_preview_visible());

        assert!(engine.latest_preview_packet(false, 0).is_none());
        {
            let mut cache = engine.preview_cache.write().unwrap();
            cache.program_packet = Some(Arc::new(vec![1, 2, 3, 4]));
            cache.seq = 9;
        }
        assert!(engine.latest_preview_packet(false, 0).is_some());
        assert!(engine.latest_preview_packet(false, 9).is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
