use serde::{Deserialize, Serialize};
use std::path::Path;
use uuid::Uuid;

fn default_media_volume() -> f32 {
    1.0
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SourceKind {
    Display {
        monitor_id: Option<u32>,
        monitor_index: usize,
        capture_cursor: bool,
    },
    Window {
        hwnd: isize,
        title: String,
        process_name: String,
        capture_cursor: bool,
    },
    Webcam {
        device_index: u32,
        device_name: String,
    },
    Image {
        file_path: String,
    },
    Text {
        content: String,
        font_size: f32,
        color: String,
        bg_color: String,
        bg_opacity: f32,
        bold: bool,
    },
    Color {
        color_a: String,
        color_b: String,
        gradient_angle: f32,
    },
    Media {
        file_path: String,
        looping: bool,
        #[serde(default = "default_media_volume")]
        volume: f32,
        #[serde(default)]
        muted: bool,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct SourceTransform {
    /// Canvas-space coordinates (e.g. 0..1920, 0..1080)
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub rotation_deg: f32,
    /// Normalized crop fractions 0.0..0.45 from each edge
    pub crop_left: f32,
    pub crop_top: f32,
    pub crop_right: f32,
    pub crop_bottom: f32,
    pub flip_h: bool,
    pub flip_v: bool,
}

impl Default for SourceTransform {
    fn default() -> Self {
        Self::full_canvas(1920, 1080)
    }
}

impl SourceTransform {
    pub fn full_canvas(w: u32, h: u32) -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            width: w as f32,
            height: h as f32,
            rotation_deg: 0.0,
            crop_left: 0.0,
            crop_top: 0.0,
            crop_right: 0.0,
            crop_bottom: 0.0,
            flip_h: false,
            flip_v: false,
        }
    }

    pub fn pip_bottom_right(canvas_w: u32, canvas_h: u32) -> Self {
        let w = (canvas_w as f32 * 0.22).round();
        let h = (w * 9.0 / 16.0).round();
        Self {
            x: canvas_w as f32 - w - 36.0,
            y: canvas_h as f32 - h - 36.0,
            width: w,
            height: h,
            rotation_deg: 0.0,
            crop_left: 0.0,
            crop_top: 0.0,
            crop_right: 0.0,
            crop_bottom: 0.0,
            flip_h: true,
            flip_v: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ChromaKeyFilter {
    pub enabled: bool,
    pub key_color: String, // "#00FF00" or "#0000FF"
    pub similarity: f32,   // 0.01..0.80
    pub smoothness: f32,   // 0.01..0.50
    pub spill_reduction: f32, // 0.0..1.0
}

impl Default for ChromaKeyFilter {
    fn default() -> Self {
        Self {
            enabled: false,
            key_color: "#00FF00".to_string(),
            similarity: 0.28,
            smoothness: 0.12,
            spill_reduction: 0.35,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ColorCorrectionFilter {
    pub brightness: f32, // -0.5..0.5
    pub contrast: f32,   // 0.5..2.0
    pub saturation: f32, // 0.0..2.0
    pub gamma: f32,      // 0.5..2.0
}

impl Default for ColorCorrectionFilter {
    fn default() -> Self {
        Self {
            brightness: 0.0,
            contrast: 1.0,
            saturation: 1.0,
            gamma: 1.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct SourceFilters {
    pub opacity: f32,         // 0.0..1.0
    pub corner_radius: f32,   // 0.0..200.0 px (or 0.5*min(w,h) for circle)
    pub border_width: f32,    // 0.0..16.0 px
    pub border_color: String, // "#8B5CF6" / "#E2C285"
    pub chroma_key: ChromaKeyFilter,
    pub color_correction: ColorCorrectionFilter,
}

impl Default for SourceFilters {
    fn default() -> Self {
        Self {
            opacity: 1.0,
            corner_radius: 0.0,
            border_width: 0.0,
            border_color: "#8B5CF6".to_string(),
            chroma_key: ChromaKeyFilter::default(),
            color_correction: ColorCorrectionFilter::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SceneSource {
    pub id: String,
    pub name: String,
    pub kind: SourceKind,
    pub visible: bool,
    pub locked: bool,
    pub transform: SourceTransform,
    pub filters: SourceFilters,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Scene {
    pub id: String,
    pub name: String,
    pub hotkey: Option<String>,
    /// Ordered bottom-to-top (index 0 = background, last = topmost foreground)
    pub sources: Vec<SceneSource>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct TransitionConfig {
    pub kind: String, // "cut" | "fade" | "slide_left" | "slide_right" | "obsidian_wipe" | "zoom"
    pub duration_ms: u32,
}

impl Default for TransitionConfig {
    fn default() -> Self {
        Self {
            kind: "obsidian_wipe".to_string(),
            duration_ms: 350,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct AudioDspConfig {
    pub rnnoise_enabled: bool,
    pub noise_gate_enabled: bool,
    pub gate_close_db: f32,
    pub gate_open_db: f32,
    pub gate_attack_ms: f32,
    pub gate_hold_ms: f32,
    pub gate_release_ms: f32,
    pub compressor_enabled: bool,
    pub comp_threshold_db: f32,
    pub comp_ratio: f32,
    pub comp_attack_ms: f32,
    pub comp_release_ms: f32,
    pub comp_makeup_db: f32,
    pub limiter_enabled: bool,
    pub limiter_ceiling_db: f32,
}

impl Default for AudioDspConfig {
    fn default() -> Self {
        Self {
            rnnoise_enabled: false,
            noise_gate_enabled: false,
            gate_close_db: -48.0,
            gate_open_db: -40.0,
            gate_attack_ms: 20.0,
            gate_hold_ms: 180.0,
            gate_release_ms: 140.0,
            compressor_enabled: false,
            comp_threshold_db: -18.0,
            comp_ratio: 4.0,
            comp_attack_ms: 6.0,
            comp_release_ms: 60.0,
            comp_makeup_db: 3.0,
            limiter_enabled: true,
            limiter_ceiling_db: -1.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AudioChannelConfig {
    pub id: String,
    pub name: String,
    pub kind: String, // "desktop_loopback" | "mic_input"
    pub device_name: Option<String>,
    pub gain_db: f32, // -60.0..+20.0
    pub muted: bool,
    pub mono: bool,
    pub sync_offset_ms: i32, // -500..+500
    /// Routing matrix for Multi-Track output (Track 1 = Master Mix, Track 2..4 = Isolated)
    pub tracks: [bool; 4],
    pub dsp: AudioDspConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct RtmpConfig {
    pub service: String, // "youtube" | "twitch" | "facebook" | "kick" | "custom"
    pub server_url: String,
    pub stream_key: String,
    /// Set to true on sanitized UI projections so WebViews know a key exists without receiving it.
    #[serde(default)]
    pub has_stream_key: bool,
}

impl Default for RtmpConfig {
    fn default() -> Self {
        Self {
            service: "youtube".to_string(),
            server_url: "rtmp://a.rtmp.youtube.com/live2".to_string(),
            stream_key: String::new(),
            has_stream_key: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct VirtualCamConfig {
    /// "program" | "preview" | "scene"
    pub target: String,
    pub scene_id: Option<String>,
    pub fps: u32, // 30 | 60
    pub mirror_horizontal: bool,
}

impl Default for VirtualCamConfig {
    fn default() -> Self {
        Self {
            target: "program".to_string(),
            scene_id: None,
            fps: 30,
            mirror_horizontal: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct BroadcastOutputProfile {
    pub encoder: String,      // "auto" | "h264_nvenc" | "hevc_nvenc" | "av1_nvenc" | "libx264"
    pub rate_control: String, // "vbr" | "cbr" | "cqp"
    pub bitrate_kbps: u32,    // 2500..50000
    pub cqp_level: u32,       // 14..30
    pub keyint_sec: u32,      // 2
    pub nvenc_preset: String, // "p1".."p7"
    pub profile: String,      // "high" | "main"
    pub container: String,    // "mkv" | "mp4" | "mov" | "webm"
    pub auto_remux_mp4: bool,
    pub audio_bitrate_kbps: u32, // 128 | 192 | 256 | 320
    pub enabled_tracks: [bool; 4],
    pub replay_duration_sec: u32, // 30 | 60 | 120
    pub replay_hotkey: String,
    pub rtmp: RtmpConfig,
    #[serde(default)]
    pub virtual_cam: VirtualCamConfig,
}

impl Default for BroadcastOutputProfile {
    fn default() -> Self {
        Self {
            encoder: "auto".to_string(),
            rate_control: "vbr".to_string(),
            bitrate_kbps: 12000,
            cqp_level: 19,
            keyint_sec: 2,
            nvenc_preset: "p4".to_string(),
            profile: "high".to_string(),
            container: "mkv".to_string(),
            auto_remux_mp4: true,
            audio_bitrate_kbps: 192,
            enabled_tracks: [true, true, true, false],
            replay_duration_sec: 30,
            replay_hotkey: "Ctrl+Shift+B".to_string(),
            rtmp: RtmpConfig::default(),
            virtual_cam: VirtualCamConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct BroadcastProject {
    pub active_collection: String,
    pub canvas_width: u32,
    pub canvas_height: u32,
    pub fps: u32,
    pub studio_mode: bool,
    pub program_scene_id: String,
    pub preview_scene_id: String,
    pub transition: TransitionConfig,
    pub scenes: Vec<Scene>,
    pub audio_channels: Vec<AudioChannelConfig>,
    pub output: BroadcastOutputProfile,
}

impl Default for BroadcastProject {
    fn default() -> Self {
        let scene_main_id = Uuid::new_v4().to_string();
        let scene_focus_id = Uuid::new_v4().to_string();
        let scene_cam_id = Uuid::new_v4().to_string();

        let main_scene = Scene {
            id: scene_main_id.clone(),
            name: "Main Screen + Cam".to_string(),
            hotkey: Some("Ctrl+Alt+1".to_string()),
            sources: vec![SceneSource {
                id: Uuid::new_v4().to_string(),
                name: "Display 1 (Primary)".to_string(),
                kind: SourceKind::Display {
                    monitor_id: None,
                    monitor_index: 0,
                    capture_cursor: true,
                },
                visible: true,
                locked: false,
                transform: SourceTransform::full_canvas(1920, 1080),
                filters: SourceFilters::default(),
            }],
        };

        let focus_scene = Scene {
            id: scene_focus_id.clone(),
            name: "Clean Desktop".to_string(),
            hotkey: Some("Ctrl+Alt+2".to_string()),
            sources: vec![SceneSource {
                id: Uuid::new_v4().to_string(),
                name: "Display 1 (Primary)".to_string(),
                kind: SourceKind::Display {
                    monitor_id: None,
                    monitor_index: 0,
                    capture_cursor: true,
                },
                visible: true,
                locked: false,
                transform: SourceTransform::full_canvas(1920, 1080),
                filters: SourceFilters::default(),
            }],
        };

        let brb_scene = Scene {
            id: scene_cam_id.clone(),
            name: "Studio Standby".to_string(),
            hotkey: Some("Ctrl+Alt+3".to_string()),
            sources: vec![
                SceneSource {
                    id: Uuid::new_v4().to_string(),
                    name: "Studio Crimson Backdrop".to_string(),
                    kind: SourceKind::Color {
                        color_a: "#090B14".to_string(),
                        color_b: "#1E1638".to_string(),
                        gradient_angle: 135.0,
                    },
                    visible: true,
                    locked: true,
                    transform: SourceTransform::full_canvas(1920, 1080),
                    filters: SourceFilters::default(),
                },
                SceneSource {
                    id: Uuid::new_v4().to_string(),
                    name: "Title Banner".to_string(),
                    kind: SourceKind::Text {
                        content: "MinCapture Broadcast Studio".to_string(),
                        font_size: 56.0,
                        color: "#F4F6FB".to_string(),
                        bg_color: "#0A0C14".to_string(),
                        bg_opacity: 0.72,
                        bold: true,
                    },
                    visible: true,
                    locked: false,
                    transform: SourceTransform {
                        x: 520.0,
                        y: 470.0,
                        width: 880.0,
                        height: 120.0,
                        rotation_deg: 0.0,
                        crop_left: 0.0,
                        crop_top: 0.0,
                        crop_right: 0.0,
                        crop_bottom: 0.0,
                        flip_h: false,
                        flip_v: false,
                    },
                    filters: SourceFilters {
                        corner_radius: 18.0,
                        border_width: 2.0,
                        border_color: "#E2C285".to_string(),
                        ..SourceFilters::default()
                    },
                },
            ],
        };

        let mic_dsp = AudioDspConfig {
            rnnoise_enabled: true,
            noise_gate_enabled: true,
            compressor_enabled: true,
            ..AudioDspConfig::default()
        };

        let audio_channels = vec![
            AudioChannelConfig {
                id: "desktop-audio".to_string(),
                name: "Desktop Audio".to_string(),
                kind: "desktop_loopback".to_string(),
                device_name: None,
                gain_db: 0.0,
                muted: false,
                mono: false,
                sync_offset_ms: 0,
                tracks: [true, true, false, false],
                dsp: AudioDspConfig::default(),
            },
            AudioChannelConfig {
                id: "mic-primary".to_string(),
                name: "Mic / Aux".to_string(),
                kind: "mic_input".to_string(),
                device_name: None,
                gain_db: 0.0,
                muted: false,
                mono: true,
                sync_offset_ms: 0,
                tracks: [true, false, true, false],
                dsp: mic_dsp,
            },
        ];

        Self {
            active_collection: "MinCapture Studio Default".to_string(),
            canvas_width: 1920,
            canvas_height: 1080,
            fps: 60,
            studio_mode: false,
            program_scene_id: scene_main_id,
            preview_scene_id: scene_focus_id,
            transition: TransitionConfig::default(),
            scenes: vec![main_scene, focus_scene, brb_scene],
            audio_channels,
            output: BroadcastOutputProfile::default(),
        }
    }
}

impl BroadcastProject {
    /// Returns a clone safe to broadcast to WebViews: removes the plaintext `stream_key`
    /// while preserving `has_stream_key` so the UI knows whether a key is configured.
    pub fn sanitized_for_ui(&self) -> Self {
        let mut copy = self.clone();
        copy.output.rtmp.has_stream_key = !copy.output.rtmp.stream_key.trim().is_empty();
        copy.output.rtmp.stream_key.clear();
        copy
    }

    pub fn load_or_default(path: &Path) -> Self {
        if let Ok(raw) = std::fs::read_to_string(path) {
            match serde_json::from_str::<Self>(&raw) {
                Ok(mut parsed) if !parsed.scenes.is_empty() => {
                    let stored_key = parsed.output.rtmp.stream_key.clone();
                    if !stored_key.is_empty() {
                        match crate::platform::crypto::unprotect_secret(&stored_key) {
                            Ok(plain) => {
                                parsed.output.rtmp.stream_key = plain;
                                parsed.output.rtmp.has_stream_key =
                                    !parsed.output.rtmp.stream_key.trim().is_empty();
                                // Migrate legacy plaintext key on disk to DPAPI immediately
                                if !stored_key.starts_with("dpapi:v1:") {
                                    let _ = parsed.save(path);
                                }
                            }
                            Err(err) => {
                                tracing::warn!(
                                    "Failed decrypting stored RTMP stream key ({err}); clearing key"
                                );
                                parsed.output.rtmp.stream_key.clear();
                                parsed.output.rtmp.has_stream_key = false;
                            }
                        }
                    } else {
                        parsed.output.rtmp.has_stream_key = false;
                    }
                    return parsed;
                }
                Ok(_) => {
                    tracing::warn!("broadcast_project.json had empty scenes; backing up before restoring defaults");
                    let backup = path.with_extension("json.corrupt.bak");
                    let _ = std::fs::copy(path, &backup);
                }
                Err(err) => {
                    tracing::warn!(
                        "Corrupted broadcast_project.json ({err}); backing up before restoring defaults"
                    );
                    let backup = path.with_extension("json.corrupt.bak");
                    let _ = std::fs::copy(path, &backup);
                }
            }
        }
        let defaults = Self::default();
        let _ = defaults.save(path);
        defaults
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let mut to_store = self.clone();
        to_store.output.rtmp.has_stream_key = !to_store.output.rtmp.stream_key.trim().is_empty();
        if !to_store.output.rtmp.stream_key.is_empty() {
            to_store.output.rtmp.stream_key =
                crate::platform::crypto::protect_secret(&to_store.output.rtmp.stream_key)?;
        }
        let json = serde_json::to_string_pretty(&to_store).map_err(|e| e.to_string())?;
        crate::storage::atomic_fs::write_file_atomic(path, json.as_bytes())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebcamDeviceInfo {
    pub index: u32,
    pub name: String,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BroadcastDeviceInventory {
    pub monitors: Vec<crate::state::MonitorInfo>,
    pub windows: Vec<crate::state::WindowRectInfo>,
    pub webcams: Vec<WebcamDeviceInfo>,
    pub audio_outputs: Vec<String>,
    pub audio_inputs: Vec<String>,
    pub encoders: Vec<String>,
    pub recommended_encoder: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BroadcastRuntimeStatus {
    pub preview_active: bool,
    pub recording: bool,
    pub paused: bool,
    pub streaming: bool,
    #[serde(default)]
    pub stream_reconnecting: bool,
    #[serde(default)]
    pub stream_reconnect_attempt: u32,
    pub replay_buffer_active: bool,
    pub virtual_cam_active: bool,
    pub virtual_cam_clients: u32,
    pub record_elapsed_ms: u64,
    pub stream_elapsed_ms: u64,
    pub active_encoder: String,
    pub fps_actual: f32,
    pub fps_target: u32,
    pub render_time_ms: f32,
    pub dropped_frames: u64,
    pub total_frames: u64,
    pub bitrate_kbps: u32,
    pub output_bytes: u64,
    pub disk_free_gb: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelMeterReading {
    pub channel_id: String,
    pub peak_left_db: f32,
    pub peak_right_db: f32,
    pub rms_left_db: f32,
    pub rms_right_db: f32,
    pub muted: bool,
}

/// Converts hex color "#RRGGBB" into normalized `[r, g, b]` in `0.0..=1.0`.
pub fn parse_hex_rgb(hex: &str) -> [f32; 3] {
    let clean = hex.trim().trim_start_matches('#');
    if clean.len() == 6 {
        let r = u8::from_str_radix(&clean[0..2], 16).unwrap_or(0) as f32 / 255.0;
        let g = u8::from_str_radix(&clean[2..4], 16).unwrap_or(0) as f32 / 255.0;
        let b = u8::from_str_radix(&clean[4..6], 16).unwrap_or(0) as f32 / 255.0;
        return [r, g, b];
    }
    [0.0, 0.0, 0.0]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broadcast_project_roundtrip_preserves_scenes_and_multitrack_audio() {
        let proj = BroadcastProject::default();
        assert_eq!(proj.scenes.len(), 3);
        assert_eq!(proj.audio_channels.len(), 2);
        assert!(proj.audio_channels[1].dsp.rnnoise_enabled);

        let json = serde_json::to_string(&proj).expect("serialize");
        let parsed: BroadcastProject = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(proj, parsed);
        assert!(parse_hex_rgb("#8B5CF6")[0] > 0.5);
    }

    #[test]
    fn broadcast_project_encrypts_stream_key_and_backs_up_corrupt_json() {
        let dir = std::env::temp_dir().join(format!("mincapture_proj_sec_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("broadcast_project.json");

        let mut proj = BroadcastProject::default();
        proj.output.rtmp.stream_key = "sk_live_secret_12345".to_string();
        proj.save(&path).expect("save atomic");

        let raw_on_disk = std::fs::read_to_string(&path).unwrap();
        #[cfg(target_os = "windows")]
        {
            assert!(!raw_on_disk.contains("sk_live_secret_12345"));
            assert!(raw_on_disk.contains("dpapi:v1:"));
        }

        let sanitized = proj.sanitized_for_ui();
        assert!(sanitized.output.rtmp.stream_key.is_empty());
        assert!(sanitized.output.rtmp.has_stream_key);

        let loaded = BroadcastProject::load_or_default(&path);
        assert_eq!(loaded.output.rtmp.stream_key, "sk_live_secret_12345");
        assert!(loaded.output.rtmp.has_stream_key);

        // Corrupt JSON triggers .corrupt.bak preservation
        std::fs::write(&path, "{ broken json ").unwrap();
        let recovered = BroadcastProject::load_or_default(&path);
        assert!(!recovered.scenes.is_empty());
        assert!(path.with_extension("json.corrupt.bak").exists());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
