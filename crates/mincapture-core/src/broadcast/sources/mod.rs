pub mod static_sources;
pub mod webcam;
pub mod wgc;

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use crate::broadcast::audio_mixer::BroadcastAudioEngine;
use crate::broadcast::model::{BroadcastProject, SceneSource, SourceKind};

#[derive(Debug, Clone)]
pub struct LiveFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<Vec<u8>>,
    pub generation: u64,
}

static NEXT_FRAME_GEN: AtomicU64 = AtomicU64::new(1);

pub struct FrameSlot {
    latest: RwLock<Option<LiveFrame>>,
}

impl Default for FrameSlot {
    fn default() -> Self {
        Self {
            latest: RwLock::new(None),
        }
    }
}

impl FrameSlot {
    pub fn publish(&self, width: u32, height: u32, rgba: Vec<u8>) {
        if width == 0 || height == 0 || rgba.len() != (width as usize) * (height as usize) * 4 {
            return;
        }
        // Globally monotonic generation ensures edited/restarted sources with identical dimensions
        // always trigger a fresh GPU texture upload in GpuCompositor.
        let g = NEXT_FRAME_GEN.fetch_add(1, Ordering::Relaxed);
        if let Ok(mut guard) = self.latest.write() {
            *guard = Some(LiveFrame {
                width,
                height,
                rgba: Arc::new(rgba),
                generation: g,
            });
        }
    }

    pub fn snapshot(&self) -> Option<LiveFrame> {
        self.latest.read().ok().and_then(|g| g.clone())
    }
}

/// Shared hardware capture worker keyed by physical device (display, window, or exclusive USB webcam).
/// Prevents opening duplicate WGC sessions or fighting over exclusive USB webcams when the same
/// capture device appears in multiple scenes (Studio Mode Preview + Program or Transitions).
struct SharedDeviceCapture {
    slot: Arc<FrameSlot>,
    stop_flag: Arc<AtomicBool>,
}

struct ManagedSource {
    fingerprint: String,
    shared_device_key: Option<String>,
    slot: Arc<FrameSlot>,
    stop_flag: Option<Arc<AtomicBool>>,
    is_dynamic_text: bool,
    has_media_audio: bool,
    last_text_refresh: Instant,
    kind: SourceKind,
}

#[derive(Default)]
pub struct SourceManager {
    sources: HashMap<String, ManagedSource>,
    shared_devices: HashMap<String, SharedDeviceCapture>,
}

impl SourceManager {
    fn fingerprint(kind: &SourceKind) -> String {
        match kind {
            // Changing media volume or mute updates atomic gain live without restarting FFmpeg!
            SourceKind::Media {
                file_path, looping, ..
            } => format!("media:{file_path}:{looping}"),
            _ => serde_json::to_string(kind).unwrap_or_default(),
        }
    }

    fn device_key(kind: &SourceKind) -> Option<String> {
        match kind {
            SourceKind::Display {
                monitor_id,
                monitor_index,
                capture_cursor,
            } => Some(format!("display:{monitor_id:?}:{monitor_index}:{capture_cursor}")),
            SourceKind::Window {
                hwnd,
                capture_cursor,
                ..
            } => Some(format!("window:{hwnd}:{capture_cursor}")),
            SourceKind::Webcam {
                device_index,
                device_name,
            } => Some(format!("webcam:{device_index}:{device_name}")),
            _ => None,
        }
    }

    /// Ensures all visible sources referenced by active scenes (Program, Studio Preview,
    /// in-flight Transition outgoing/incoming scenes, and Virtual Camera target scene) are running,
    /// deduplicating shared hardware capture devices across scenes without ever blocking the render loop.
    pub fn sync_project(
        &mut self,
        project: &BroadcastProject,
        extra_keep_scene_ids: &[&str],
        rec_elapsed_ms: u64,
        audio_engine: &Arc<Mutex<BroadcastAudioEngine>>,
    ) {
        let mut needed: HashMap<String, SceneSource> = HashMap::new();

        let mut active_scene_ids: HashSet<&str> = HashSet::new();
        active_scene_ids.insert(project.program_scene_id.as_str());
        if project.studio_mode {
            active_scene_ids.insert(project.preview_scene_id.as_str());
        }
        for &id in extra_keep_scene_ids {
            if !id.is_empty() {
                active_scene_ids.insert(id);
            }
        }

        for scene in &project.scenes {
            if active_scene_ids.contains(scene.id.as_str()) {
                for src in &scene.sources {
                    if src.visible {
                        needed.insert(src.id.clone(), src.clone());
                    }
                }
            }
        }

        // 1. Stop removed or hidden sources
        let needed_ids: HashSet<&String> = needed.keys().collect();
        let to_remove: Vec<String> = self
            .sources
            .keys()
            .filter(|id| !needed_ids.contains(id))
            .cloned()
            .collect();
        for id in to_remove {
            if let Some(old) = self.sources.remove(&id) {
                if let Some(flag) = old.stop_flag {
                    flag.store(true, Ordering::SeqCst);
                }
                if old.has_media_audio {
                    if let Ok(ae) = audio_engine.lock() {
                        ae.unregister_media_ring(&id);
                    }
                }
            }
        }

        // 2. Start or restart changed sources (reusing shared device captures when available!)
        for (id, src) in needed {
            let fp = Self::fingerprint(&src.kind);
            let needs_spawn = match self.sources.get(&id) {
                Some(existing) => existing.fingerprint != fp,
                None => true,
            };

            if needs_spawn {
                if let Some(old) = self.sources.remove(&id) {
                    if let Some(flag) = old.stop_flag {
                        flag.store(true, Ordering::SeqCst);
                    }
                    if old.has_media_audio {
                        if let Ok(ae) = audio_engine.lock() {
                            ae.unregister_media_ring(&id);
                        }
                    }
                }
                let managed = self.spawn_or_attach_source(&id, fp, src.kind, rec_elapsed_ms, audio_engine);
                self.sources.insert(id, managed);
            } else if let Some(existing) = self.sources.get_mut(&id) {
                // Live-sync Media Source volume & mute without restarting the FFmpeg pipeline
                if let SourceKind::Media { volume, muted, .. } = &src.kind {
                    if let Ok(ae) = audio_engine.lock() {
                        ae.set_media_ring_gain(&id, *volume, *muted);
                    }
                    existing.kind = src.kind;
                } else if existing.is_dynamic_text
                    && existing.last_text_refresh.elapsed() >= Duration::from_millis(500)
                {
                    if let SourceKind::Text {
                        ref content,
                        font_size,
                        ref color,
                        ref bg_color,
                        bg_opacity,
                        bold,
                    } = existing.kind
                    {
                        let slot = existing.slot.clone();
                        let c = content.clone();
                        let col = color.clone();
                        let bg = bg_color.clone();
                        std::thread::spawn(move || {
                            if let Some((w, h, rgba)) = static_sources::render_text_rgba(
                                &c,
                                font_size,
                                &col,
                                &bg,
                                bg_opacity,
                                bold,
                                rec_elapsed_ms,
                            ) {
                                slot.publish(w, h, rgba);
                            }
                        });
                    }
                    existing.last_text_refresh = Instant::now();
                }
            }
        }

        // 3. Reap any shared hardware device captures no longer referenced by any active source
        let referenced_keys: HashSet<&str> = self
            .sources
            .values()
            .filter_map(|m| m.shared_device_key.as_deref())
            .collect();
        let stale_devices: Vec<String> = self
            .shared_devices
            .keys()
            .filter(|k| !referenced_keys.contains(k.as_str()))
            .cloned()
            .collect();
        for key in stale_devices {
            if let Some(dev) = self.shared_devices.remove(&key) {
                dev.stop_flag.store(true, Ordering::SeqCst);
            }
        }
    }

    fn spawn_or_attach_source(
        &mut self,
        source_id: &str,
        fingerprint: String,
        kind: SourceKind,
        rec_elapsed_ms: u64,
        audio_engine: &Arc<Mutex<BroadcastAudioEngine>>,
    ) -> ManagedSource {
        if let Some(dev_key) = Self::device_key(&kind) {
            let slot = if let Some(existing) = self.shared_devices.get(&dev_key) {
                existing.slot.clone()
            } else {
                let slot = Arc::new(FrameSlot::default());
                let stop_flag = Arc::new(AtomicBool::new(false));
                match &kind {
                    SourceKind::Display {
                        monitor_id,
                        monitor_index,
                        capture_cursor,
                    } => {
                        wgc::spawn_display_capture(
                            *monitor_id,
                            *monitor_index,
                            *capture_cursor,
                            slot.clone(),
                            stop_flag.clone(),
                        );
                    }
                    SourceKind::Window {
                        hwnd,
                        title,
                        process_name,
                        capture_cursor,
                    } => {
                        wgc::spawn_window_capture(
                            *hwnd,
                            title.clone(),
                            process_name.clone(),
                            *capture_cursor,
                            slot.clone(),
                            stop_flag.clone(),
                        );
                    }
                    SourceKind::Webcam {
                        device_index,
                        device_name,
                    } => {
                        webcam::spawn_webcam_capture(
                            *device_index,
                            device_name.clone(),
                            slot.clone(),
                            stop_flag.clone(),
                        );
                    }
                    _ => {}
                }
                self.shared_devices.insert(
                    dev_key.clone(),
                    SharedDeviceCapture {
                        slot: slot.clone(),
                        stop_flag,
                    },
                );
                slot
            };

            return ManagedSource {
                fingerprint,
                shared_device_key: Some(dev_key),
                slot,
                stop_flag: None,
                is_dynamic_text: false,
                has_media_audio: false,
                last_text_refresh: Instant::now(),
                kind,
            };
        }

        let slot = Arc::new(FrameSlot::default());
        let stop_flag = Arc::new(AtomicBool::new(false));
        let mut is_dynamic_text = false;
        let mut has_media_audio = false;

        match &kind {
            SourceKind::Image { file_path } => {
                static_sources::spawn_image_loader(
                    file_path.clone(),
                    slot.clone(),
                    stop_flag.clone(),
                );
            }
            SourceKind::Text {
                content,
                font_size,
                color,
                bg_color,
                bg_opacity,
                bold,
            } => {
                is_dynamic_text = content.contains("{TIME}") || content.contains("{REC_TIMER}");
                if let Some((w, h, rgba)) = static_sources::render_text_rgba(
                    content,
                    *font_size,
                    color,
                    bg_color,
                    *bg_opacity,
                    *bold,
                    rec_elapsed_ms,
                ) {
                    slot.publish(w, h, rgba);
                }
            }
            SourceKind::Color {
                color_a,
                color_b,
                gradient_angle,
            } => {
                let (w, h, rgba) =
                    static_sources::render_gradient_rgba(color_a, color_b, *gradient_angle);
                slot.publish(w, h, rgba);
            }
            SourceKind::Media {
                file_path,
                looping,
                volume,
                muted,
            } => {
                let ring = Arc::new(Mutex::new(VecDeque::<f32>::with_capacity(16384)));
                if let Ok(ae) = audio_engine.lock() {
                    ae.register_media_ring(source_id.to_string(), ring.clone(), *volume, *muted);
                }
                has_media_audio = true;
                static_sources::spawn_media_capture(
                    file_path.clone(),
                    *looping,
                    slot.clone(),
                    Some(ring),
                    stop_flag.clone(),
                );
            }
            _ => {}
        }

        ManagedSource {
            fingerprint,
            shared_device_key: None,
            slot,
            stop_flag: Some(stop_flag),
            is_dynamic_text,
            has_media_audio,
            last_text_refresh: Instant::now(),
            kind,
        }
    }

    pub fn active_source_ids(&self) -> HashSet<String> {
        self.sources.keys().cloned().collect()
    }

    pub fn get_frame(&self, source_id: &str) -> Option<LiveFrame> {
        self.sources.get(source_id).and_then(|m| m.slot.snapshot())
    }

    pub fn stop_all(&mut self, audio_engine: &Arc<Mutex<BroadcastAudioEngine>>) {
        for (id, src) in self.sources.drain() {
            if let Some(flag) = src.stop_flag {
                flag.store(true, Ordering::SeqCst);
            }
            if src.has_media_audio {
                if let Ok(ae) = audio_engine.lock() {
                    ae.unregister_media_ring(&id);
                }
            }
        }
        for (_, dev) in self.shared_devices.drain() {
            dev.stop_flag.store(true, Ordering::SeqCst);
        }
    }
}
