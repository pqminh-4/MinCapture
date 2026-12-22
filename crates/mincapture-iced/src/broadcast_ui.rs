//! OBS-Class DX12 Broadcast Studio UI for `mincapture-iced`:
//! - Live Zero-JPEG 60 FPS Preview Viewport (`latest_raw_frame`) with interactive source selection,
//!   drag-to-move, and corner resize handles (Program + Studio Mode Preview)
//! - Scene CRUD (Add, Duplicate, Rename, Hotkey, Delete, Transition Deck + T-Bar)
//! - 7-Type Source Creator (Display, Window, Webcam, Image, Text, Color, Media) + Reorder/Visible/Lock
//! - Source Transform & GPU Filters Inspector (Opacity, Corner Radius, Border, Chroma Key, Color Correction)
//! - WASAPI 4-Track Audio Mixer with live Stereo VU meters + Full Audio DSP Editor (RNNoise AI, Gate, Compressor, Limiter)
//! - Output / RTMP / Virtual Camera DirectShow 1-click Driver Settings

use iced::alignment;
use iced::mouse;
use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke, Text as CanvasText};
use iced::widget::{
    button, column, container, image as iced_image, progress_bar, row, slider, text, text_input,
    Canvas, Space,
};
use iced::{
    Alignment, Color, Element, Event, Length, Padding, Point, Rectangle, Renderer, Size, Theme,
};
use mincapture_core::broadcast::model::{
    BroadcastDeviceInventory, BroadcastProject, BroadcastRuntimeStatus, ChannelMeterReading, Scene,
    SceneSource, SourceFilters, SourceKind, SourceTransform,
};
use mincapture_core::broadcast::virtual_cam::VirtualCamDriverStatus;
use minstudio_ui::fonts::{DISPLAY_SEMIBOLD, MONO_BOLD, MONO_MEDIUM, UI_MEDIUM, UI_SEMIBOLD};
use minstudio_ui::theme::{
    badge_pill_style, bento_card_style, ghost_btn_style, glass_input_style, glass_progress_style,
    glass_slider_style, inset_box_style, primary_btn_style, StudioTheme,
};
use minstudio_ui::widgets::section_heading;
use uuid::Uuid;

use crate::secondary::format_elapsed_mmss;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BroadcastSubPanel {
    SourcesAndFilters,
    AudioDsp,
    OutputAndRtmp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddSourceKindChoice {
    Display,
    Window,
    Webcam,
    Text,
}

#[derive(Debug, Clone)]
pub enum BroadcastMsg {
    // Transport
    TogglePreview,
    ToggleRecord,
    TogglePauseRecord,
    ToggleReplayBuffer,
    SaveReplay,
    ToggleStream,
    ToggleVirtualCam,
    RegisterVcamDriver,
    UnregisterVcamDriver,
    RefreshDevices,

    // Studio Mode & Transitions
    ToggleStudioMode,
    CycleTransitionKind,
    SetTransitionDuration(u32),
    SetTBar(f32),
    CommitTBar,
    TriggerTransition,

    // Scenes CRUD
    SelectScene(String),
    AddScene,
    DuplicateScene,
    DeleteScene,
    RenameActiveScene(String),
    SetActiveSceneHotkey(String),

    // Sources CRUD & Viewport Interaction
    SelectSource(Option<String>),
    MoveSourceDelta(String, f32, f32),
    ResizeSourceDelta(String, f32, f32),
    CommitSourceTransform,
    ToggleSourceVisible(String),
    ToggleSourceLocked(String),
    MoveSourceOrder(String, i32),
    DeleteSource(String),
    FitSourceToCanvas(String),
    PipBottomRightSource(String),

    // Add Source Drawer
    ToggleAddSourceDrawer(Option<AddSourceKindChoice>),
    AddDisplaySource(usize),
    AddWindowSource(isize),
    AddWebcamSource(u32),
    AddTextSource,
    AddColorSource,
    PickImageSourceFile,
    PickMediaSourceFile,
    NewTextContentChanged(String),

    // Source Filters & Properties
    SetSourceOpacity(f32),
    SetSourceCornerRadius(f32),
    SetSourceBorderWidth(f32),
    SetSourceRotation(f32),
    ToggleSourceFlipH,
    ToggleChromaKey,
    CycleChromaKeyColor,
    SetChromaSimilarity(f32),
    SetChromaSmoothness(f32),
    SetChromaSpill(f32),
    SetColorBrightness(f32),
    SetColorContrast(f32),
    SetColorSaturation(f32),
    SetColorGamma(f32),
    ResetSourceFilters,
    UpdateSelectedTextContent(String),

    // Audio Mixer & DSP
    SelectAudioChannel(String),
    SetAudioGain(String, f32),
    ToggleAudioMute(String),
    ToggleAudioMono(String),
    SetAudioSyncOffset(String, i32),
    ToggleAudioTrack(String, usize),
    ToggleRnnoise(String),
    ToggleNoiseGate(String),
    SetGateCloseDb(String, f32),
    SetGateOpenDb(String, f32),
    ToggleCompressor(String),
    SetCompThreshold(String, f32),
    SetCompRatio(String, f32),
    SetCompMakeup(String, f32),
    ToggleLimiter(String),
    SetLimiterCeiling(String, f32),

    // Output / RTMP / VCam Settings
    SelectSubPanel(BroadcastSubPanel),
    CycleResolution,
    CycleFps,
    CycleEncoder,
    CycleRateControl,
    SetBitrateKbps(u32),
    CycleContainer,
    ToggleAutoRemux,
    CycleReplayDuration,
    CycleRtmpService,
    SetRtmpUrl(String),
    SetRtmpKey(String),
    ToggleShowStreamKey,
    CycleVcamTarget,
    CycleVcamFps,
    ToggleVcamMirror,
}

#[derive(Debug, Default)]
pub struct BroadcastUiState {
    pub program_frame: Option<iced_image::Handle>,
    pub program_seq: u64,
    pub preview_frame: Option<iced_image::Handle>,
    pub preview_seq: u64,
    pub selected_source_id: Option<String>,
    pub selected_audio_id: Option<String>,
    pub sub_panel: BroadcastSubPanel,
    pub add_source_drawer: Option<AddSourceKindChoice>,
    pub new_text_content: String,
    pub tbar_value: f32,
    pub show_stream_key: bool,
    pub devices: Option<BroadcastDeviceInventory>,
    pub vcam_driver: Option<VirtualCamDriverStatus>,
}

impl Default for BroadcastSubPanel {
    fn default() -> Self {
        Self::SourcesAndFilters
    }
}

impl BroadcastUiState {
    pub fn new() -> Self {
        Self {
            new_text_content: "LIVE · {TIME}".to_string(),
            ..Default::default()
        }
    }

    pub fn active_editing_scene<'a>(&self, project: &'a BroadcastProject) -> Option<&'a Scene> {
        let id = if project.studio_mode {
            &project.preview_scene_id
        } else {
            &project.program_scene_id
        };
        project
            .scenes
            .iter()
            .find(|s| &s.id == id)
            .or_else(|| project.scenes.first())
    }

    pub fn active_editing_scene_mut<'a>(
        &self,
        project: &'a mut BroadcastProject,
    ) -> Option<&'a mut Scene> {
        let id = if project.studio_mode {
            project.preview_scene_id.clone()
        } else {
            project.program_scene_id.clone()
        };
        if let Some(pos) = project.scenes.iter().position(|s| s.id == id) {
            project.scenes.get_mut(pos)
        } else {
            project.scenes.first_mut()
        }
    }

    /// Applies pure project-state mutations cleanly so unit tests can verify every Scene, Source & Audio DSP edit.
    /// Returns `true` if `project` was modified and should be pushed to `BroadcastEngine::update_project`.
    pub fn apply_project_mutation(
        &mut self,
        project: &mut BroadcastProject,
        msg: &BroadcastMsg,
    ) -> bool {
        match msg {
            BroadcastMsg::ToggleStudioMode => {
                project.studio_mode = !project.studio_mode;
                self.tbar_value = 0.0;
                true
            }
            BroadcastMsg::CycleTransitionKind => {
                project.transition.kind = match project.transition.kind.as_str() {
                    "cut" => "fade",
                    "fade" => "slide_left",
                    "slide_left" => "slide_right",
                    "slide_right" => "obsidian_wipe",
                    "obsidian_wipe" => "zoom",
                    _ => "cut",
                }
                .to_string();
                true
            }
            BroadcastMsg::SetTransitionDuration(ms) => {
                project.transition.duration_ms = (*ms).clamp(50, 2000);
                true
            }
            BroadcastMsg::AddScene => {
                let id = Uuid::new_v4().to_string();
                let sc = Scene {
                    id: id.clone(),
                    name: format!("Scene {}", project.scenes.len() + 1),
                    hotkey: None,
                    sources: Vec::new(),
                };
                project.scenes.push(sc);
                if project.studio_mode {
                    project.preview_scene_id = id;
                } else {
                    project.program_scene_id = id;
                }
                self.selected_source_id = None;
                true
            }
            BroadcastMsg::DuplicateScene => {
                if let Some(mut copy) = self.active_editing_scene(project).cloned() {
                    copy.id = Uuid::new_v4().to_string();
                    copy.name = format!("{} (Copy)", copy.name);
                    copy.hotkey = None;
                    for s in &mut copy.sources {
                        s.id = Uuid::new_v4().to_string();
                    }
                    let new_id = copy.id.clone();
                    project.scenes.push(copy);
                    if project.studio_mode {
                        project.preview_scene_id = new_id;
                    } else {
                        project.program_scene_id = new_id;
                    }
                    return true;
                }
                false
            }
            BroadcastMsg::DeleteScene => {
                if project.scenes.len() <= 1 {
                    return false;
                }
                let Some(target_id) = self.active_editing_scene(project).map(|s| s.id.clone())
                else {
                    return false;
                };
                project.scenes.retain(|s| s.id != target_id);
                let fallback = project.scenes[0].id.clone();
                if project.program_scene_id == target_id {
                    project.program_scene_id = fallback.clone();
                }
                if project.preview_scene_id == target_id {
                    project.preview_scene_id = fallback;
                }
                self.selected_source_id = None;
                true
            }
            BroadcastMsg::RenameActiveScene(name) => {
                if let Some(sc) = self.active_editing_scene_mut(project) {
                    sc.name = name.clone();
                    return true;
                }
                false
            }
            BroadcastMsg::SetActiveSceneHotkey(hk) => {
                if let Some(sc) = self.active_editing_scene_mut(project) {
                    let trimmed = hk.trim();
                    sc.hotkey = if trimmed.is_empty() {
                        None
                    } else {
                        Some(trimmed.to_string())
                    };
                    return true;
                }
                false
            }
            BroadcastMsg::ToggleSourceVisible(src_id) => {
                if let Some(sc) = self.active_editing_scene_mut(project) {
                    if let Some(src) = sc.sources.iter_mut().find(|s| &s.id == src_id) {
                        src.visible = !src.visible;
                        return true;
                    }
                }
                false
            }
            BroadcastMsg::ToggleSourceLocked(src_id) => {
                if let Some(sc) = self.active_editing_scene_mut(project) {
                    if let Some(src) = sc.sources.iter_mut().find(|s| &s.id == src_id) {
                        src.locked = !src.locked;
                        return true;
                    }
                }
                false
            }
            BroadcastMsg::MoveSourceOrder(src_id, dir) => {
                if let Some(sc) = self.active_editing_scene_mut(project) {
                    if let Some(pos) = sc.sources.iter().position(|s| &s.id == src_id) {
                        let new_pos = (pos as i32 + *dir).clamp(0, sc.sources.len() as i32 - 1) as usize;
                        if new_pos != pos {
                            let item = sc.sources.remove(pos);
                            sc.sources.insert(new_pos, item);
                            return true;
                        }
                    }
                }
                false
            }
            BroadcastMsg::DeleteSource(src_id) => {
                if let Some(sc) = self.active_editing_scene_mut(project) {
                    let before = sc.sources.len();
                    sc.sources.retain(|s| &s.id != src_id);
                    if self.selected_source_id.as_deref() == Some(src_id.as_str()) {
                        self.selected_source_id = None;
                    }
                    return sc.sources.len() != before;
                }
                false
            }
            BroadcastMsg::FitSourceToCanvas(src_id) => {
                let (cw, ch) = (project.canvas_width, project.canvas_height);
                if let Some(sc) = self.active_editing_scene_mut(project) {
                    if let Some(src) = sc.sources.iter_mut().find(|s| &s.id == src_id) {
                        src.transform = SourceTransform::full_canvas(cw, ch);
                        return true;
                    }
                }
                false
            }
            BroadcastMsg::PipBottomRightSource(src_id) => {
                let (cw, ch) = (project.canvas_width, project.canvas_height);
                if let Some(sc) = self.active_editing_scene_mut(project) {
                    if let Some(src) = sc.sources.iter_mut().find(|s| &s.id == src_id) {
                        src.transform = SourceTransform::pip_bottom_right(cw, ch);
                        src.filters.corner_radius = 18.0;
                        src.filters.border_width = 2.5;
                        src.filters.border_color = "#22D3EE".into();
                        return true;
                    }
                }
                false
            }
            BroadcastMsg::MoveSourceDelta(src_id, dx, dy) => {
                if let Some(sc) = self.active_editing_scene_mut(project) {
                    if let Some(src) = sc.sources.iter_mut().find(|s| &s.id == src_id && !s.locked) {
                        src.transform.x += dx;
                        src.transform.y += dy;
                        return true;
                    }
                }
                false
            }
            BroadcastMsg::ResizeSourceDelta(src_id, dw, dh) => {
                if let Some(sc) = self.active_editing_scene_mut(project) {
                    if let Some(src) = sc.sources.iter_mut().find(|s| &s.id == src_id && !s.locked) {
                        src.transform.width = (src.transform.width + dw).max(64.0);
                        src.transform.height = (src.transform.height + dh).max(48.0);
                        return true;
                    }
                }
                false
            }
            BroadcastMsg::AddDisplaySource(idx) => {
                let (cw, ch) = (project.canvas_width, project.canvas_height);
                let mon_opt = self
                    .devices
                    .as_ref()
                    .and_then(|d| d.monitors.get(*idx).cloned());
                let (mon_id, label) = match mon_opt {
                    Some(m) => (Some(m.id), format!("Display {} ({}×{})", idx + 1, m.width, m.height)),
                    None => (None, format!("Display {}", idx + 1)),
                };
                let src = SceneSource {
                    id: Uuid::new_v4().to_string(),
                    name: label,
                    kind: SourceKind::Display {
                        monitor_id: mon_id,
                        monitor_index: *idx,
                        capture_cursor: true,
                    },
                    visible: true,
                    locked: false,
                    transform: SourceTransform::full_canvas(cw, ch),
                    filters: SourceFilters::default(),
                };
                let new_id = src.id.clone();
                if let Some(sc) = self.active_editing_scene_mut(project) {
                    sc.sources.push(src);
                    self.selected_source_id = Some(new_id);
                    self.add_source_drawer = None;
                    return true;
                }
                false
            }
            BroadcastMsg::AddWindowSource(hwnd) => {
                let (cw, ch) = (project.canvas_width, project.canvas_height);
                let win_opt = self
                    .devices
                    .as_ref()
                    .and_then(|d| d.windows.iter().find(|w| w.hwnd == *hwnd).cloned());
                let Some(win) = win_opt else {
                    return false;
                };
                let src = SceneSource {
                    id: Uuid::new_v4().to_string(),
                    name: format!("Window: {}", win.process_name),
                    kind: SourceKind::Window {
                        hwnd: win.hwnd,
                        title: win.title,
                        process_name: win.process_name,
                        capture_cursor: true,
                    },
                    visible: true,
                    locked: false,
                    transform: SourceTransform::full_canvas(cw, ch),
                    filters: SourceFilters::default(),
                };
                let new_id = src.id.clone();
                if let Some(sc) = self.active_editing_scene_mut(project) {
                    sc.sources.push(src);
                    self.selected_source_id = Some(new_id);
                    self.add_source_drawer = None;
                    return true;
                }
                false
            }
            BroadcastMsg::AddWebcamSource(dev_idx) => {
                let (cw, ch) = (project.canvas_width, project.canvas_height);
                let dev_name = self
                    .devices
                    .as_ref()
                    .and_then(|d| d.webcams.iter().find(|w| w.index == *dev_idx))
                    .map(|w| w.name.clone())
                    .unwrap_or_else(|| format!("Webcam {dev_idx}"));
                let src = SceneSource {
                    id: Uuid::new_v4().to_string(),
                    name: dev_name.clone(),
                    kind: SourceKind::Webcam {
                        device_index: *dev_idx,
                        device_name: dev_name,
                    },
                    visible: true,
                    locked: false,
                    transform: SourceTransform::pip_bottom_right(cw, ch),
                    filters: SourceFilters {
                        corner_radius: 18.0,
                        border_width: 2.5,
                        border_color: "#22D3EE".into(),
                        ..SourceFilters::default()
                    },
                };
                let new_id = src.id.clone();
                if let Some(sc) = self.active_editing_scene_mut(project) {
                    sc.sources.push(src);
                    self.selected_source_id = Some(new_id);
                    self.add_source_drawer = None;
                    return true;
                }
                false
            }
            BroadcastMsg::AddTextSource => {
                let content = if self.new_text_content.trim().is_empty() {
                    "MinCapture Live · {TIME}".to_string()
                } else {
                    self.new_text_content.clone()
                };
                let src = SceneSource {
                    id: Uuid::new_v4().to_string(),
                    name: format!("Text: {}", content.chars().take(18).collect::<String>()),
                    kind: SourceKind::Text {
                        content,
                        font_size: 46.0,
                        color: "#F8FAFC".into(),
                        bg_color: "#090D18".into(),
                        bg_opacity: 0.72,
                        bold: true,
                    },
                    visible: true,
                    locked: false,
                    transform: SourceTransform {
                        x: 64.0,
                        y: 64.0,
                        width: 640.0,
                        height: 92.0,
                        ..SourceTransform::default()
                    },
                    filters: SourceFilters {
                        corner_radius: 14.0,
                        border_width: 1.5,
                        border_color: "#22D3EE".into(),
                        ..SourceFilters::default()
                    },
                };
                let new_id = src.id.clone();
                if let Some(sc) = self.active_editing_scene_mut(project) {
                    sc.sources.push(src);
                    self.selected_source_id = Some(new_id);
                    self.add_source_drawer = None;
                    return true;
                }
                false
            }
            BroadcastMsg::AddColorSource => {
                let (cw, ch) = (project.canvas_width, project.canvas_height);
                let src = SceneSource {
                    id: Uuid::new_v4().to_string(),
                    name: "Laser Cyan-Indigo Backdrop".into(),
                    kind: SourceKind::Color {
                        color_a: "#090D1A".into(),
                        color_b: "#1E1B4B".into(),
                        gradient_angle: 135.0,
                    },
                    visible: true,
                    locked: false,
                    transform: SourceTransform::full_canvas(cw, ch),
                    filters: SourceFilters::default(),
                };
                let new_id = src.id.clone();
                if let Some(sc) = self.active_editing_scene_mut(project) {
                    sc.sources.insert(0, src);
                    self.selected_source_id = Some(new_id);
                    self.add_source_drawer = None;
                    return true;
                }
                false
            }

            // Source Filter mutations
            BroadcastMsg::SetSourceOpacity(v) => {
                self.mutate_selected_source(project, |s| s.filters.opacity = v.clamp(0.05, 1.0))
            }
            BroadcastMsg::SetSourceCornerRadius(v) => {
                self.mutate_selected_source(project, |s| s.filters.corner_radius = v.clamp(0.0, 200.0))
            }
            BroadcastMsg::SetSourceBorderWidth(v) => {
                self.mutate_selected_source(project, |s| s.filters.border_width = v.clamp(0.0, 16.0))
            }
            BroadcastMsg::SetSourceRotation(v) => {
                self.mutate_selected_source(project, |s| s.transform.rotation_deg = v.clamp(-180.0, 180.0))
            }
            BroadcastMsg::ToggleSourceFlipH => {
                self.mutate_selected_source(project, |s| s.transform.flip_h = !s.transform.flip_h)
            }
            BroadcastMsg::ToggleChromaKey => self.mutate_selected_source(project, |s| {
                s.filters.chroma_key.enabled = !s.filters.chroma_key.enabled
            }),
            BroadcastMsg::CycleChromaKeyColor => self.mutate_selected_source(project, |s| {
                s.filters.chroma_key.key_color = match s.filters.chroma_key.key_color.as_str() {
                    "#00FF00" => "#0000FF".into(),
                    "#0000FF" => "#00D4FF".into(),
                    _ => "#00FF00".into(),
                };
            }),
            BroadcastMsg::SetChromaSimilarity(v) => self.mutate_selected_source(project, |s| {
                s.filters.chroma_key.similarity = v.clamp(0.01, 0.80)
            }),
            BroadcastMsg::SetChromaSmoothness(v) => self.mutate_selected_source(project, |s| {
                s.filters.chroma_key.smoothness = v.clamp(0.01, 0.50)
            }),
            BroadcastMsg::SetChromaSpill(v) => self.mutate_selected_source(project, |s| {
                s.filters.chroma_key.spill_reduction = v.clamp(0.0, 1.0)
            }),
            BroadcastMsg::SetColorBrightness(v) => self.mutate_selected_source(project, |s| {
                s.filters.color_correction.brightness = v.clamp(-0.5, 0.5)
            }),
            BroadcastMsg::SetColorContrast(v) => self.mutate_selected_source(project, |s| {
                s.filters.color_correction.contrast = v.clamp(0.5, 2.0)
            }),
            BroadcastMsg::SetColorSaturation(v) => self.mutate_selected_source(project, |s| {
                s.filters.color_correction.saturation = v.clamp(0.0, 2.0)
            }),
            BroadcastMsg::SetColorGamma(v) => self.mutate_selected_source(project, |s| {
                s.filters.color_correction.gamma = v.clamp(0.5, 2.0)
            }),
            BroadcastMsg::ResetSourceFilters => {
                self.mutate_selected_source(project, |s| s.filters = SourceFilters::default())
            }
            BroadcastMsg::UpdateSelectedTextContent(txt) => {
                self.mutate_selected_source(project, |s| {
                    if let SourceKind::Text { ref mut content, .. } = s.kind {
                        *content = txt.clone();
                    }
                })
            }

            // Audio Mixer & Full DSP mutations
            BroadcastMsg::SetAudioGain(id, db) => self.mutate_audio(project, id, |c| {
                c.gain_db = db.clamp(-40.0, 12.0);
            }),
            BroadcastMsg::ToggleAudioMute(id) => self.mutate_audio(project, id, |c| {
                c.muted = !c.muted;
            }),
            BroadcastMsg::ToggleAudioMono(id) => self.mutate_audio(project, id, |c| {
                c.mono = !c.mono;
            }),
            BroadcastMsg::SetAudioSyncOffset(id, ms) => self.mutate_audio(project, id, |c| {
                c.sync_offset_ms = (*ms).clamp(-500, 500);
            }),
            BroadcastMsg::ToggleAudioTrack(id, idx) => self.mutate_audio(project, id, |c| {
                if *idx < 4 {
                    c.tracks[*idx] = !c.tracks[*idx];
                }
            }),
            BroadcastMsg::ToggleRnnoise(id) => self.mutate_audio(project, id, |c| {
                c.dsp.rnnoise_enabled = !c.dsp.rnnoise_enabled;
            }),
            BroadcastMsg::ToggleNoiseGate(id) => self.mutate_audio(project, id, |c| {
                c.dsp.noise_gate_enabled = !c.dsp.noise_gate_enabled;
            }),
            BroadcastMsg::SetGateCloseDb(id, db) => self.mutate_audio(project, id, |c| {
                c.dsp.gate_close_db = db.clamp(-70.0, -10.0);
            }),
            BroadcastMsg::SetGateOpenDb(id, db) => self.mutate_audio(project, id, |c| {
                c.dsp.gate_open_db = db.clamp(-65.0, -5.0);
            }),
            BroadcastMsg::ToggleCompressor(id) => self.mutate_audio(project, id, |c| {
                c.dsp.compressor_enabled = !c.dsp.compressor_enabled;
            }),
            BroadcastMsg::SetCompThreshold(id, db) => self.mutate_audio(project, id, |c| {
                c.dsp.comp_threshold_db = db.clamp(-45.0, -2.0);
            }),
            BroadcastMsg::SetCompRatio(id, r) => self.mutate_audio(project, id, |c| {
                c.dsp.comp_ratio = r.clamp(1.5, 16.0);
            }),
            BroadcastMsg::SetCompMakeup(id, db) => self.mutate_audio(project, id, |c| {
                c.dsp.comp_makeup_db = db.clamp(0.0, 18.0);
            }),
            BroadcastMsg::ToggleLimiter(id) => self.mutate_audio(project, id, |c| {
                c.dsp.limiter_enabled = !c.dsp.limiter_enabled;
            }),
            BroadcastMsg::SetLimiterCeiling(id, db) => self.mutate_audio(project, id, |c| {
                c.dsp.limiter_ceiling_db = db.clamp(-12.0, -0.1);
            }),

            // Output / RTMP / Virtual Cam Settings
            BroadcastMsg::CycleResolution => {
                let (w, h) = match (project.canvas_width, project.canvas_height) {
                    (1920, 1080) => (2560, 1440),
                    (2560, 1440) => (3840, 2160),
                    (3840, 2160) => (1280, 720),
                    _ => (1920, 1080),
                };
                project.canvas_width = w;
                project.canvas_height = h;
                true
            }
            BroadcastMsg::CycleFps => {
                project.fps = match project.fps {
                    30 => 60,
                    60 => 120,
                    _ => 30,
                };
                true
            }
            BroadcastMsg::CycleEncoder => {
                project.output.encoder = match project.output.encoder.as_str() {
                    "auto" => "h264_nvenc",
                    "h264_nvenc" => "hevc_nvenc",
                    "hevc_nvenc" => "av1_nvenc",
                    "av1_nvenc" => "h264_qsv",
                    "h264_qsv" => "h264_amf",
                    "h264_amf" => "libx264",
                    _ => "auto",
                }
                .to_string();
                true
            }
            BroadcastMsg::CycleRateControl => {
                project.output.rate_control = match project.output.rate_control.as_str() {
                    "vbr" => "cbr",
                    "cbr" => "cqp",
                    _ => "vbr",
                }
                .to_string();
                true
            }
            BroadcastMsg::SetBitrateKbps(kbps) => {
                project.output.bitrate_kbps = (*kbps).clamp(2500, 45000);
                true
            }
            BroadcastMsg::CycleContainer => {
                project.output.container = match project.output.container.as_str() {
                    "mkv" => "mp4",
                    "mp4" => "mov",
                    "mov" => "webm",
                    _ => "mkv",
                }
                .to_string();
                true
            }
            BroadcastMsg::ToggleAutoRemux => {
                project.output.auto_remux_mp4 = !project.output.auto_remux_mp4;
                true
            }
            BroadcastMsg::CycleReplayDuration => {
                project.output.replay_duration_sec = match project.output.replay_duration_sec {
                    30 => 60,
                    60 => 120,
                    _ => 30,
                };
                true
            }
            BroadcastMsg::CycleRtmpService => {
                let (svc, url) = match project.output.rtmp.service.as_str() {
                    "youtube" => ("twitch", "rtmp://live.twitch.tv/app"),
                    "twitch" => ("facebook", "rtmps://live-api-s.facebook.com:443/rtmp"),
                    "facebook" => ("kick", "rtmps://fa723fc1b171.global-contribute.live-video.net/app"),
                    "kick" => ("custom", ""),
                    _ => ("youtube", "rtmp://a.rtmp.youtube.com/live2"),
                };
                project.output.rtmp.service = svc.to_string();
                if !url.is_empty() {
                    project.output.rtmp.server_url = url.to_string();
                }
                true
            }
            BroadcastMsg::SetRtmpUrl(url) => {
                project.output.rtmp.server_url = url.clone();
                true
            }
            BroadcastMsg::SetRtmpKey(key) => {
                project.output.rtmp.stream_key = key.clone();
                true
            }
            BroadcastMsg::CycleVcamTarget => {
                project.output.virtual_cam.target = match project.output.virtual_cam.target.as_str() {
                    "program" => "preview",
                    "preview" => "scene",
                    _ => "program",
                }
                .to_string();
                true
            }
            BroadcastMsg::CycleVcamFps => {
                project.output.virtual_cam.fps = if project.output.virtual_cam.fps >= 50 { 30 } else { 60 };
                true
            }
            BroadcastMsg::ToggleVcamMirror => {
                project.output.virtual_cam.mirror_horizontal =
                    !project.output.virtual_cam.mirror_horizontal;
                true
            }
            _ => false,
        }
    }

    pub fn add_file_source(
        &mut self,
        project: &mut BroadcastProject,
        is_media: bool,
        file_path: String,
    ) -> bool {
        let (cw, ch) = (project.canvas_width, project.canvas_height);
        let short_name = std::path::Path::new(&file_path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(if is_media { "Media" } else { "Image" })
            .to_string();
        let src = SceneSource {
            id: Uuid::new_v4().to_string(),
            name: short_name,
            kind: if is_media {
                SourceKind::Media {
                    file_path,
                    looping: true,
                }
            } else {
                SourceKind::Image { file_path }
            },
            visible: true,
            locked: false,
            transform: SourceTransform::full_canvas(cw, ch),
            filters: SourceFilters::default(),
        };
        let new_id = src.id.clone();
        if let Some(sc) = self.active_editing_scene_mut(project) {
            sc.sources.push(src);
            self.selected_source_id = Some(new_id);
            self.add_source_drawer = None;
            return true;
        }
        false
    }

    fn mutate_selected_source<F: FnOnce(&mut SceneSource)>(
        &self,
        project: &mut BroadcastProject,
        f: F,
    ) -> bool {
        let Some(ref target_id) = self.selected_source_id else {
            return false;
        };
        let target_id = target_id.clone();
        if let Some(sc) = self.active_editing_scene_mut(project) {
            if let Some(src) = sc.sources.iter_mut().find(|s| s.id == target_id) {
                f(src);
                return true;
            }
        }
        false
    }

    fn mutate_audio<F: FnOnce(&mut mincapture_core::broadcast::model::AudioChannelConfig)>(
        &self,
        project: &mut BroadcastProject,
        channel_id: &str,
        f: F,
    ) -> bool {
        if let Some(ch) = project.audio_channels.iter_mut().find(|c| c.id == channel_id) {
            f(ch);
            return true;
        }
        false
    }
}

// ============================================================================
// Interactive Live DX12 Raw-RGBA8 Broadcast Viewport Canvas
// ============================================================================

#[derive(Debug, Default)]
struct ViewportInteraction {
    dragging: Option<(String, bool, Point)>, // (source_id, is_resize_se, last_view_pos)
}

struct BroadcastViewportCanvas<'a> {
    frame_handle: Option<&'a iced_image::Handle>,
    scene: Option<&'a Scene>,
    selected_source_id: Option<&'a str>,
    canvas_w: f32,
    canvas_h: f32,
    label: &'a str,
    accent: Color,
    interactive: bool,
}

impl<'a> BroadcastViewportCanvas<'a> {
    fn fit_rect(&self, bounds: Size) -> Rectangle {
        let cw = self.canvas_w.max(1.0);
        let ch = self.canvas_h.max(1.0);
        let scale = (bounds.width / cw).min(bounds.height / ch);
        let w = cw * scale;
        let h = ch * scale;
        Rectangle::new(
            Point::new((bounds.width - w) * 0.5, (bounds.height - h) * 0.5),
            Size::new(w, h),
        )
    }
}

impl<'a> canvas::Program<BroadcastMsg> for BroadcastViewportCanvas<'a> {
    type State = ViewportInteraction;

    fn update(
        &self,
        state: &mut Self::State,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<BroadcastMsg>> {
        if !self.interactive {
            return None;
        }
        let scene = self.scene?;
        let fit = self.fit_rect(bounds.size());
        let scale = fit.width / self.canvas_w.max(1.0);

        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let pos = cursor.position_in(bounds)?;
                // Check bottom-right resize handle of selected source first
                if let Some(sel_id) = self.selected_source_id {
                    if let Some(src) = scene.sources.iter().find(|s| s.id == sel_id && !s.locked) {
                        let hx = fit.x + (src.transform.x + src.transform.width) * scale;
                        let hy = fit.y + (src.transform.y + src.transform.height) * scale;
                        if (pos.x - hx).abs() <= 12.0 && (pos.y - hy).abs() <= 12.0 {
                            state.dragging = Some((src.id.clone(), true, pos));
                            return Some(canvas::Action::capture());
                        }
                    }
                }
                // Hit-test topmost visible source
                let cx = (pos.x - fit.x) / scale.max(0.001);
                let cy = (pos.y - fit.y) / scale.max(0.001);
                if let Some(hit) = scene.sources.iter().rev().find(|s| {
                    s.visible
                        && cx >= s.transform.x
                        && cx <= s.transform.x + s.transform.width
                        && cy >= s.transform.y
                        && cy <= s.transform.y + s.transform.height
                }) {
                    if !hit.locked {
                        state.dragging = Some((hit.id.clone(), false, pos));
                    }
                    return Some(
                        canvas::Action::publish(BroadcastMsg::SelectSource(Some(hit.id.clone())))
                            .and_capture(),
                    );
                }
                return Some(canvas::Action::publish(BroadcastMsg::SelectSource(None)).and_capture());
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                if let Some((ref src_id, is_resize, last_pos)) = state.dragging {
                    let pos = cursor.position_in(bounds)?;
                    let dx = (pos.x - last_pos.x) / scale.max(0.001);
                    let dy = (pos.y - last_pos.y) / scale.max(0.001);
                    if dx.abs() >= 1.0 || dy.abs() >= 1.0 {
                        let id = src_id.clone();
                        state.dragging = Some((id.clone(), is_resize, pos));
                        let msg = if is_resize {
                            BroadcastMsg::ResizeSourceDelta(id, dx, dy)
                        } else {
                            BroadcastMsg::MoveSourceDelta(id, dx, dy)
                        };
                        return Some(canvas::Action::publish(msg).and_capture());
                    }
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if state.dragging.take().is_some() {
                    return Some(
                        canvas::Action::publish(BroadcastMsg::CommitSourceTransform).and_capture(),
                    );
                }
            }
            _ => {}
        }
        None
    }

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry<Renderer>> {
        let mut frame = Frame::new(renderer, bounds.size());
        frame.fill_rectangle(Point::ORIGIN, bounds.size(), Color::from_rgb8(6, 9, 18));

        let fit = self.fit_rect(bounds.size());
        if let Some(handle) = self.frame_handle {
            frame.draw_image(fit, canvas::Image::new(handle.clone()));
        } else {
            frame.fill_rectangle(fit.position(), fit.size(), Color::from_rgb8(11, 16, 30));
            frame.fill_text(CanvasText {
                content: "DX12 COMPOSITOR STANDBY · START PREVIEW".into(),
                position: Point::new(fit.x + fit.width * 0.5, fit.y + fit.height * 0.5),
                color: Color::from_rgb8(100, 116, 139),
                size: iced::Pixels(12.5),
                font: MONO_BOLD,
                align_x: alignment::Horizontal::Center.into(),
                align_y: alignment::Vertical::Center,
                ..CanvasText::default()
            });
        }

        // Draw selected source interactive bounding box & SE resize handle
        if self.interactive {
            if let (Some(scene), Some(sel_id)) = (self.scene, self.selected_source_id) {
                if let Some(src) = scene.sources.iter().find(|s| s.id == sel_id && s.visible) {
                    let scale = fit.width / self.canvas_w.max(1.0);
                    let rx = fit.x + src.transform.x * scale;
                    let ry = fit.y + src.transform.y * scale;
                    let rw = src.transform.width * scale;
                    let rh = src.transform.height * scale;
                    frame.stroke_rectangle(
                        Point::new(rx, ry),
                        Size::new(rw, rh),
                        Stroke::default().with_color(self.accent).with_width(2.0),
                    );
                    if !src.locked {
                        let se = Path::rounded_rectangle(
                            Point::new(rx + rw - 6.0, ry + rh - 6.0),
                            Size::new(12.0, 12.0),
                            3.0.into(),
                        );
                        frame.fill(&se, self.accent);
                        frame.stroke(
                            &se,
                            Stroke::default().with_color(Color::BLACK).with_width(1.2),
                        );
                    }
                }
            }
        }

        // Top-left viewport badge (PROGRAM / PREVIEW)
        let badge = Path::rounded_rectangle(Point::new(10.0, 10.0), Size::new(112.0, 22.0), 6.0.into());
        frame.fill(&badge, Color::from_rgba8(8, 12, 24, 0.86));
        frame.stroke(
            &badge,
            Stroke::default().with_color(self.accent).with_width(1.0),
        );
        frame.fill_text(CanvasText {
            content: self.label.to_string(),
            position: Point::new(18.0, 14.0),
            color: self.accent,
            size: iced::Pixels(10.5),
            font: MONO_BOLD,
            ..CanvasText::default()
        });

        vec![frame.into_geometry()]
    }
}

// ============================================================================
// Complete Broadcast Studio Tab View
// ============================================================================

pub fn view_broadcast_studio<'a>(
    project: &'a BroadcastProject,
    status: &'a BroadcastRuntimeStatus,
    meters: &'a [ChannelMeterReading],
    ui: &'a BroadcastUiState,
    t: StudioTheme,
    is_vi: bool,
) -> Element<'a, BroadcastMsg> {
    // 1. Spatial Bento Telemetry Bar (4 balanced modular glass tiles)
    let bento_kpi = |value: String, label: &'a str, accent_col: Color| -> Element<'a, BroadcastMsg> {
        container(
            column![
                text(label)
                    .font(MONO_BOLD)
                    .size(9.5)
                    .color(t.text_muted),
                text(value)
                    .font(MONO_BOLD)
                    .size(16.5)
                    .color(accent_col),
            ]
            .spacing(3),
        )
        .width(Length::FillPortion(1))
        .padding(Padding::from([12, 14]))
        .style(bento_card_style(t))
        .into()
    };

    let metrics = row![
        bento_kpi(
            format!("{:.1} / {} FPS", status.fps_actual, status.fps_target.max(project.fps)),
            "DX12 ZERO-JPEG",
            t.accent_text,
        ),
        bento_kpi(
            format!("{:.2} ms", status.render_time_ms),
            "GPU FRAME TIME",
            t.text_primary,
        ),
        bento_kpi(
            format!("{} / {}", status.dropped_frames, status.total_frames),
            "DROPPED / TOTAL",
            if status.dropped_frames > 0 { t.warn_text } else { t.ok_text },
        ),
        bento_kpi(
            format!("{:.1} GB", status.disk_free_gb),
            if is_vi { "Ổ ĐĨA TRỐNG" } else { "DISK FREE" },
            t.accent_text,
        ),
    ]
    .spacing(12);

    // 2. Live Preview Viewports (Program + optional Studio Mode Preview)
    let prog_scene = project
        .scenes
        .iter()
        .find(|s| s.id == project.program_scene_id)
        .or_else(|| project.scenes.first());
    let prev_scene = project
        .scenes
        .iter()
        .find(|s| s.id == project.preview_scene_id)
        .or(prog_scene);

    let viewports: Element<'a, BroadcastMsg> = if project.studio_mode {
        let preview_vp = Canvas::new(BroadcastViewportCanvas {
            frame_handle: ui.preview_frame.as_ref().or(ui.program_frame.as_ref()),
            scene: prev_scene,
            selected_source_id: ui.selected_source_id.as_deref(),
            canvas_w: project.canvas_width as f32,
            canvas_h: project.canvas_height as f32,
            label: "PREVIEW (EDIT)",
            accent: t.accent_from,
            interactive: true,
        })
        .width(Length::FillPortion(5))
        .height(Length::Fixed(310.0));

        let tbar_col = container(
            column![
                text("T-BAR").font(MONO_BOLD).size(10.0).color(t.accent_text),
                slider(0.0..=1.0, ui.tbar_value, BroadcastMsg::SetTBar)
                    .step(0.01_f32)
                    .on_release(BroadcastMsg::CommitTBar)
                    .style(glass_slider_style(t)),
                text(format!("{}%", (ui.tbar_value * 100.0).round() as i32))
                    .font(MONO_MEDIUM)
                    .size(10.5)
                    .color(t.text_secondary),
                button(
                    text(if is_vi { "Chuyển cảnh" } else { "Transition" })
                        .font(UI_SEMIBOLD)
                        .size(11.0),
                )
                .padding(Padding::from([6, 10]))
                .style(primary_btn_style(t))
                .on_press(BroadcastMsg::TriggerTransition),
                button(
                    text(format!("{}ms", project.transition.duration_ms))
                        .font(MONO_MEDIUM)
                        .size(10.0),
                )
                .padding(Padding::from([4, 8]))
                .style(ghost_btn_style(t, false, 8.0))
                .on_press(BroadcastMsg::SetTransitionDuration(
                    match project.transition.duration_ms {
                        150 => 350,
                        350 => 650,
                        650 => 1000,
                        _ => 150,
                    },
                )),
                button(
                    text(project.transition.kind.as_str())
                        .font(MONO_MEDIUM)
                        .size(10.0),
                )
                .padding(Padding::from([4, 8]))
                .style(ghost_btn_style(t, false, 8.0))
                .on_press(BroadcastMsg::CycleTransitionKind),
            ]
            .spacing(8)
            .align_x(Alignment::Center),
        )
        .width(Length::Fixed(130.0))
        .padding(10)
        .style(inset_box_style(t));

        let program_vp = Canvas::new(BroadcastViewportCanvas {
            frame_handle: ui.program_frame.as_ref(),
            scene: prog_scene,
            selected_source_id: None,
            canvas_w: project.canvas_width as f32,
            canvas_h: project.canvas_height as f32,
            label: "● PROGRAM LIVE",
            accent: Color::from_rgb8(52, 211, 153),
            interactive: false,
        })
        .width(Length::FillPortion(5))
        .height(Length::Fixed(310.0));

        row![preview_vp, tbar_col, program_vp]
            .spacing(10)
            .align_y(Alignment::Center)
            .into()
    } else {
        Canvas::new(BroadcastViewportCanvas {
            frame_handle: ui.program_frame.as_ref(),
            scene: prog_scene,
            selected_source_id: ui.selected_source_id.as_deref(),
            canvas_w: project.canvas_width as f32,
            canvas_h: project.canvas_height as f32,
            label: "● PROGRAM LIVE",
            accent: t.accent_from,
            interactive: true,
        })
        .width(Length::Fill)
        .height(Length::Fixed(340.0))
        .into()
    };

    let viewport_header = row![
        container(
            text(format!(
                "DX12 COMPOSITOR · {}×{} · {} FPS",
                project.canvas_width, project.canvas_height, project.fps
            ))
            .font(MONO_BOLD)
            .size(10.0)
            .color(t.accent_text),
        )
        .padding(Padding::from([3, 9]))
        .style(badge_pill_style(t.accent_soft, t.accent_border, t.accent_text)),
        Space::new().width(Length::Fill),
        container(
            text(if status.recording {
                format!("● REC {}", format_elapsed_mmss(status.record_elapsed_ms))
            } else if status.streaming {
                format!("◉ LIVE {}", format_elapsed_mmss(status.stream_elapsed_ms))
            } else if status.preview_active {
                "● PREVIEW ACTIVE".into()
            } else {
                "DX12 STANDBY".into()
            })
            .font(MONO_BOLD)
            .size(10.0)
            .color(if status.recording || status.streaming {
                t.danger_text
            } else if status.preview_active {
                t.ok_text
            } else {
                t.text_secondary
            }),
        )
        .padding(Padding::from([3, 9]))
        .style(badge_pill_style(
            if status.recording || status.streaming {
                t.danger_bg
            } else if status.preview_active {
                t.ok_bg
            } else {
                t.surface_inset
            },
            if status.recording || status.streaming {
                t.danger
            } else if status.preview_active {
                t.ok
            } else {
                t.border_hairline
            },
            if status.recording || status.streaming {
                t.danger_text
            } else if status.preview_active {
                t.ok_text
            } else {
                t.text_secondary
            },
        )),
    ]
    .align_y(Alignment::Center);

    let viewport_card = container(column![viewport_header, viewports].spacing(8))
        .width(Length::Fill)
        .padding(12)
        .style(bento_card_style(t));

    // 3. Transport Bar
    let rec_label = if status.recording {
        format!(
            "■ {} ({})",
            if is_vi { "Dừng ghi" } else { "Stop Rec" },
            format_elapsed_mmss(status.record_elapsed_ms)
        )
    } else if is_vi {
        "● Ghi hình 60 FPS".into()
    } else {
        "● Record 60 FPS".into()
    };

    let transport = container(
        row![
            button(
                text(if status.preview_active {
                    if is_vi { "Tắt Preview" } else { "Stop Preview" }
                } else if is_vi {
                    "Bật Preview DX12"
                } else {
                    "Start Preview"
                })
                .font(UI_SEMIBOLD)
                .size(11.5),
            )
            .padding(Padding::from([8, 12]))
            .style(ghost_btn_style(t, status.preview_active, 9.0))
            .on_press(BroadcastMsg::TogglePreview),
            button(text(rec_label).font(UI_SEMIBOLD).size(12.0))
                .padding(Padding::from([8, 14]))
                .style(primary_btn_style(t))
                .on_press(BroadcastMsg::ToggleRecord),
            button(
                text(if status.paused { "▶" } else { "⏸" })
                    .font(UI_SEMIBOLD)
                    .size(11.5),
            )
            .padding(Padding::from([8, 10]))
            .style(ghost_btn_style(t, status.paused, 9.0))
            .on_press(BroadcastMsg::TogglePauseRecord),
            button(
                text(if status.replay_buffer_active {
                    "■ Replay ON"
                } else {
                    "↺ Replay Buffer"
                })
                .font(UI_MEDIUM)
                .size(11.5),
            )
            .padding(Padding::from([8, 11]))
            .style(ghost_btn_style(t, status.replay_buffer_active, 9.0))
            .on_press(BroadcastMsg::ToggleReplayBuffer),
            button(text(if is_vi { "Lưu Clip" } else { "Save Clip" }).size(11.5))
                .padding(Padding::from([8, 10]))
                .style(ghost_btn_style(t, false, 9.0))
                .on_press(BroadcastMsg::SaveReplay),
            button(
                text(if status.streaming {
                    format!("■ RTMP LIVE ({})", format_elapsed_mmss(status.stream_elapsed_ms))
                } else {
                    "◉ RTMP Stream".into()
                })
                .font(UI_MEDIUM)
                .size(11.5),
            )
            .padding(Padding::from([8, 11]))
            .style(ghost_btn_style(t, status.streaming, 9.0))
            .on_press(BroadcastMsg::ToggleStream),
            button(
                text(if status.virtual_cam_active {
                    format!("VCam ON ({})", status.virtual_cam_clients)
                } else {
                    "◎ Virtual Cam".into()
                })
                .font(UI_MEDIUM)
                .size(11.5),
            )
            .padding(Padding::from([8, 11]))
            .style(ghost_btn_style(t, status.virtual_cam_active, 9.0))
            .on_press(BroadcastMsg::ToggleVirtualCam),
            Space::new().width(Length::Fill),
            button(
                text(if project.studio_mode {
                    "Studio Mode: ON"
                } else {
                    "Studio Mode"
                })
                .font(MONO_MEDIUM)
                .size(11.0),
            )
            .padding(Padding::from([8, 11]))
            .style(ghost_btn_style(t, project.studio_mode, 9.0))
            .on_press(BroadcastMsg::ToggleStudioMode),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding(12)
    .style(bento_card_style(t));

    // 4. Scenes Deck + Sub-Panel Selector
    let edit_scene = ui.active_editing_scene(project);
    let mut scenes_row = row![].spacing(8).align_y(Alignment::Center);
    for sc in &project.scenes {
        let is_prog = sc.id == project.program_scene_id;
        let is_editing = edit_scene.map(|e| e.id == sc.id).unwrap_or(false);
        scenes_row = scenes_row.push(
            button(
                column![
                    row![
                        text(&sc.name).font(UI_SEMIBOLD).size(12.0),
                        if is_prog {
                            Element::from(
                                text("LIVE")
                                    .font(MONO_BOLD)
                                    .size(9.5)
                                    .color(t.ok_text),
                            )
                        } else {
                            Element::from(Space::new().width(0))
                        },
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                    text(format!(
                        "{} src{}",
                        sc.sources.len(),
                        sc.hotkey
                            .as_ref()
                            .map(|h| format!(" · {h}"))
                            .unwrap_or_default()
                    ))
                    .font(MONO_MEDIUM)
                    .size(10.0)
                    .color(t.text_muted),
                ]
                .spacing(2),
            )
            .padding(Padding::from([8, 12]))
            .style(ghost_btn_style(t, is_editing, 10.0))
            .on_press(BroadcastMsg::SelectScene(sc.id.clone())),
        );
    }

    let scene_crud_row = row![
        button(text(if is_vi { "+ Thêm cảnh" } else { "+ Scene" }).size(11.0))
            .padding(Padding::from([6, 10]))
            .style(ghost_btn_style(t, false, 8.0))
            .on_press(BroadcastMsg::AddScene),
        button(text(if is_vi { "Nhân bản" } else { "Duplicate" }).size(11.0))
            .padding(Padding::from([6, 10]))
            .style(ghost_btn_style(t, false, 8.0))
            .on_press(BroadcastMsg::DuplicateScene),
        button(text(if is_vi { "Xóa cảnh" } else { "Delete" }).size(11.0))
            .padding(Padding::from([6, 10]))
            .style(ghost_btn_style(t, false, 8.0))
            .on_press(BroadcastMsg::DeleteScene),
        Space::new().width(10),
        if let Some(sc) = edit_scene {
            Element::from(
                row![
                    text_input("Scene name...", &sc.name)
                        .on_input(BroadcastMsg::RenameActiveScene)
                        .padding(Padding::from([5, 9]))
                        .width(Length::Fixed(180.0))
                        .style(glass_input_style(t)),
                    text_input(
                        "Hotkey (e.g. Ctrl+Alt+1)",
                        sc.hotkey.as_deref().unwrap_or(""),
                    )
                    .on_input(BroadcastMsg::SetActiveSceneHotkey)
                    .padding(Padding::from([5, 9]))
                    .width(Length::Fixed(150.0))
                    .style(glass_input_style(t)),
                ]
                .spacing(6),
            )
        } else {
            Element::from(Space::new().width(0))
        },
        Space::new().width(Length::Fill),
        button(
            text(if is_vi { "Nguồn & Bộ lọc" } else { "Sources & Filters" })
                .font(UI_SEMIBOLD)
                .size(11.5),
        )
        .padding(Padding::from([6, 10]))
        .style(ghost_btn_style(
            t,
            ui.sub_panel == BroadcastSubPanel::SourcesAndFilters,
            8.0,
        ))
        .on_press(BroadcastMsg::SelectSubPanel(
            BroadcastSubPanel::SourcesAndFilters,
        )),
        button(
            text(if is_vi { "Âm thanh & DSP" } else { "Audio & DSP" })
                .font(UI_SEMIBOLD)
                .size(11.5),
        )
        .padding(Padding::from([6, 10]))
        .style(ghost_btn_style(t, ui.sub_panel == BroadcastSubPanel::AudioDsp, 8.0))
        .on_press(BroadcastMsg::SelectSubPanel(BroadcastSubPanel::AudioDsp)),
        button(
            text(if is_vi { "Xuất / RTMP / VCam" } else { "Output / RTMP / VCam" })
                .font(UI_SEMIBOLD)
                .size(11.5),
        )
        .padding(Padding::from([6, 10]))
        .style(ghost_btn_style(
            t,
            ui.sub_panel == BroadcastSubPanel::OutputAndRtmp,
            8.0,
        ))
        .on_press(BroadcastMsg::SelectSubPanel(
            BroadcastSubPanel::OutputAndRtmp,
        )),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let scenes_card = container(
        column![
            section_heading(t, if is_vi { "CẢNH PHÁT SÓNG (SCENES)" } else { "BROADCAST SCENES" }),
            scenes_row,
            scene_crud_row,
        ]
        .spacing(10),
    )
    .width(Length::Fill)
    .padding(14)
    .style(bento_card_style(t));

    // 5. Active Sub-Panel (Sources/Filters OR Audio/DSP OR Output/RTMP/VCam)
    let sub_panel_el: Element<'a, BroadcastMsg> = match ui.sub_panel {
        BroadcastSubPanel::SourcesAndFilters => {
            view_sources_and_filters_panel(edit_scene, ui, t, is_vi)
        }
        BroadcastSubPanel::AudioDsp => view_audio_dsp_panel(project, meters, ui, t, is_vi),
        BroadcastSubPanel::OutputAndRtmp => view_output_rtmp_vcam_panel(project, ui, t, is_vi),
    };

    column![metrics, viewport_card, transport, scenes_card, sub_panel_el]
        .spacing(14)
        .into()
}

fn view_sources_and_filters_panel<'a>(
    edit_scene: Option<&'a Scene>,
    ui: &'a BroadcastUiState,
    t: StudioTheme,
    is_vi: bool,
) -> Element<'a, BroadcastMsg> {
    // Left Column: Sources stack + 7-type Add bar
    let add_bar = row![
        button(text("+ Display").size(10.5))
            .padding(Padding::from([5, 8]))
            .style(ghost_btn_style(t, ui.add_source_drawer == Some(AddSourceKindChoice::Display), 7.0))
            .on_press(BroadcastMsg::ToggleAddSourceDrawer(Some(AddSourceKindChoice::Display))),
        button(text("+ Window").size(10.5))
            .padding(Padding::from([5, 8]))
            .style(ghost_btn_style(t, ui.add_source_drawer == Some(AddSourceKindChoice::Window), 7.0))
            .on_press(BroadcastMsg::ToggleAddSourceDrawer(Some(AddSourceKindChoice::Window))),
        button(text("+ Webcam").size(10.5))
            .padding(Padding::from([5, 8]))
            .style(ghost_btn_style(t, ui.add_source_drawer == Some(AddSourceKindChoice::Webcam), 7.0))
            .on_press(BroadcastMsg::ToggleAddSourceDrawer(Some(AddSourceKindChoice::Webcam))),
        button(text("+ Image").size(10.5))
            .padding(Padding::from([5, 8]))
            .style(ghost_btn_style(t, false, 7.0))
            .on_press(BroadcastMsg::PickImageSourceFile),
        button(text("+ Media").size(10.5))
            .padding(Padding::from([5, 8]))
            .style(ghost_btn_style(t, false, 7.0))
            .on_press(BroadcastMsg::PickMediaSourceFile),
        button(text("+ Text").size(10.5))
            .padding(Padding::from([5, 8]))
            .style(ghost_btn_style(t, ui.add_source_drawer == Some(AddSourceKindChoice::Text), 7.0))
            .on_press(BroadcastMsg::ToggleAddSourceDrawer(Some(AddSourceKindChoice::Text))),
        button(text("+ Color").size(10.5))
            .padding(Padding::from([5, 8]))
            .style(ghost_btn_style(t, false, 7.0))
            .on_press(BroadcastMsg::AddColorSource),
        button(text("↻").size(11.0))
            .padding(Padding::from([5, 8]))
            .style(ghost_btn_style(t, false, 7.0))
            .on_press(BroadcastMsg::RefreshDevices),
    ]
    .spacing(4);

    let mut left_col = column![
        section_heading(t, if is_vi { "NGUỒN CẢNH (7 LOẠI NGUỒN)" } else { "SCENE SOURCES (7 TYPES)" }),
        add_bar,
    ]
    .spacing(8);

    // Contextual Add-Source picker drawer
    if let Some(choice) = ui.add_source_drawer {
        let mut drawer = column![].spacing(6);
        match choice {
            AddSourceKindChoice::Display => {
                if let Some(ref inv) = ui.devices {
                    for (idx, m) in inv.monitors.iter().enumerate() {
                        drawer = drawer.push(
                            button(
                                text(format!("+ {} ({}×{})", m.name, m.width, m.height))
                                    .font(MONO_MEDIUM)
                                    .size(11.0),
                            )
                            .padding(Padding::from([6, 10]))
                            .style(ghost_btn_style(t, m.is_primary, 8.0))
                            .on_press(BroadcastMsg::AddDisplaySource(idx)),
                        );
                    }
                } else {
                    drawer = drawer.push(
                        button(text("+ Display 1 (Primary)").size(11.0))
                            .padding(Padding::from([6, 10]))
                            .style(primary_btn_style(t))
                            .on_press(BroadcastMsg::AddDisplaySource(0)),
                    );
                }
            }
            AddSourceKindChoice::Window => {
                if let Some(ref inv) = ui.devices {
                    for w in inv.windows.iter().take(8) {
                        let short: String = w.title.chars().take(36).collect();
                        drawer = drawer.push(
                            button(
                                text(format!("+ [{}] {}", w.process_name, short))
                                    .font(UI_MEDIUM)
                                    .size(11.0),
                            )
                            .padding(Padding::from([5, 10]))
                            .style(ghost_btn_style(t, false, 7.0))
                            .on_press(BroadcastMsg::AddWindowSource(w.hwnd)),
                        );
                    }
                }
            }
            AddSourceKindChoice::Webcam => {
                if let Some(ref inv) = ui.devices {
                    if inv.webcams.is_empty() {
                        drawer = drawer.push(
                            text(if is_vi { "Không tìm thấy Webcam." } else { "No webcams detected." })
                                .size(11.5)
                                .color(t.text_muted),
                        );
                    } else {
                        for cam in &inv.webcams {
                            drawer = drawer.push(
                                button(text(format!("+ {}", cam.name)).size(11.5))
                                    .padding(Padding::from([6, 10]))
                                    .style(ghost_btn_style(t, false, 8.0))
                                    .on_press(BroadcastMsg::AddWebcamSource(cam.index)),
                            );
                        }
                    }
                }
            }
            AddSourceKindChoice::Text => {
                drawer = drawer.push(
                    row![
                        text_input("Banner text ({TIME}, {REC_TIMER})...", &ui.new_text_content)
                            .on_input(BroadcastMsg::NewTextContentChanged)
                            .padding(Padding::from([6, 10]))
                            .style(glass_input_style(t)),
                        button(text(if is_vi { "Thêm" } else { "Add" }).font(UI_SEMIBOLD).size(11.5))
                            .padding(Padding::from([6, 12]))
                            .style(primary_btn_style(t))
                            .on_press(BroadcastMsg::AddTextSource),
                    ]
                    .spacing(6),
                );
            }
        }
        left_col = left_col.push(container(drawer).padding(10).style(inset_box_style(t)));
    }

    // Source rows (top-to-bottom like OBS)
    if let Some(sc) = edit_scene {
        for src in sc.sources.iter().rev() {
            let selected = ui.selected_source_id.as_deref() == Some(src.id.as_str());
            let kind_tag = match src.kind {
                SourceKind::Display { .. } => "DISP",
                SourceKind::Window { .. } => "WIN",
                SourceKind::Webcam { .. } => "CAM",
                SourceKind::Image { .. } => "IMG",
                SourceKind::Text { .. } => "TXT",
                SourceKind::Color { .. } => "CLR",
                SourceKind::Media { .. } => "VID",
            };
            left_col = left_col.push(
                container(
                    row![
                        button(
                            row![
                                container(text(kind_tag).font(MONO_BOLD).size(9.5).color(t.accent_text))
                                    .padding(Padding::from([2, 6]))
                                    .style(badge_pill_style(t.accent_soft, t.accent_border, t.accent_text)),
                                text(&src.name)
                                    .font(UI_SEMIBOLD)
                                    .size(12.0)
                                    .color(if src.visible { t.text_primary } else { t.text_muted }),
                            ]
                            .spacing(7)
                            .align_y(Alignment::Center),
                        )
                        .width(Length::Fill)
                        .padding(Padding::from([4, 6]))
                        .style(ghost_btn_style(t, selected, 8.0))
                        .on_press(BroadcastMsg::SelectSource(Some(src.id.clone()))),
                        button(text("▲").size(10.0))
                            .padding(Padding::from([4, 6]))
                            .style(ghost_btn_style(t, false, 6.0))
                            .on_press(BroadcastMsg::MoveSourceOrder(src.id.clone(), 1)),
                        button(text("▼").size(10.0))
                            .padding(Padding::from([4, 6]))
                            .style(ghost_btn_style(t, false, 6.0))
                            .on_press(BroadcastMsg::MoveSourceOrder(src.id.clone(), -1)),
                        button(text(if src.visible { "👁" } else { "⊘" }).size(11.0))
                            .padding(Padding::from([4, 6]))
                            .style(ghost_btn_style(t, src.visible, 6.0))
                            .on_press(BroadcastMsg::ToggleSourceVisible(src.id.clone())),
                        button(text(if src.locked { "🔒" } else { "🔓" }).size(10.5))
                            .padding(Padding::from([4, 6]))
                            .style(ghost_btn_style(t, src.locked, 6.0))
                            .on_press(BroadcastMsg::ToggleSourceLocked(src.id.clone())),
                        button(text("✕").size(10.5))
                            .padding(Padding::from([4, 7]))
                            .style(ghost_btn_style(t, false, 6.0))
                            .on_press(BroadcastMsg::DeleteSource(src.id.clone())),
                    ]
                    .spacing(4)
                    .align_y(Alignment::Center),
                )
                .padding(6)
                .style(inset_box_style(t)),
            );
        }
    }

    // Right Column: Selected Source Transform & GPU Filters Inspector
    let selected_src = edit_scene.and_then(|sc| {
        ui.selected_source_id
            .as_deref()
            .and_then(|id| sc.sources.iter().find(|s| s.id == id))
    });

    let right_col: Element<'a, BroadcastMsg> = if let Some(src) = selected_src {
        let f = &src.filters;
        let mut inspector = column![
            row![
                section_heading(
                    t,
                    if is_vi {
                        "CHỈNH SỬA NGUỒN & BỘ LỌC GPU"
                    } else {
                        "SOURCE TRANSFORM & GPU FILTERS"
                    },
                ),
                Space::new().width(Length::Fill),
                button(text("Fit 100%").size(10.5))
                    .padding(Padding::from([4, 8]))
                    .style(ghost_btn_style(t, false, 7.0))
                    .on_press(BroadcastMsg::FitSourceToCanvas(src.id.clone())),
                button(text("PiP").size(10.5))
                    .padding(Padding::from([4, 8]))
                    .style(ghost_btn_style(t, false, 7.0))
                    .on_press(BroadcastMsg::PipBottomRightSource(src.id.clone())),
                button(text(if src.transform.flip_h { "Flip H: ON" } else { "Flip H" }).size(10.5))
                    .padding(Padding::from([4, 8]))
                    .style(ghost_btn_style(t, src.transform.flip_h, 7.0))
                    .on_press(BroadcastMsg::ToggleSourceFlipH),
                button(text("Reset").size(10.5))
                    .padding(Padding::from([4, 8]))
                    .style(ghost_btn_style(t, false, 7.0))
                    .on_press(BroadcastMsg::ResetSourceFilters),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
            text(format!(
                "{} · Pos({:.0},{:.0}) Size({:.0}×{:.0}) Rot {:.0}°",
                src.name,
                src.transform.x,
                src.transform.y,
                src.transform.width,
                src.transform.height,
                src.transform.rotation_deg
            ))
            .font(MONO_MEDIUM)
            .size(11.0)
            .color(t.accent_text),
        ]
        .spacing(8);

        if let SourceKind::Text { ref content, .. } = src.kind {
            inspector = inspector.push(
                text_input("Text content...", content)
                    .on_input(BroadcastMsg::UpdateSelectedTextContent)
                    .padding(Padding::from([6, 10]))
                    .style(glass_input_style(t)),
            );
        }

        inspector = inspector
            .push(slider_row(
                t,
                format!("Opacity {:.0}%", f.opacity * 100.0),
                0.05..=1.0,
                f.opacity,
                0.01,
                BroadcastMsg::SetSourceOpacity,
            ))
            .push(slider_row(
                t,
                format!("Corner Radius {:.0}px", f.corner_radius),
                0.0..=180.0,
                f.corner_radius,
                1.0,
                BroadcastMsg::SetSourceCornerRadius,
            ))
            .push(slider_row(
                t,
                format!("Border {:.1}px", f.border_width),
                0.0..=14.0,
                f.border_width,
                0.5,
                BroadcastMsg::SetSourceBorderWidth,
            ))
            .push(slider_row(
                t,
                format!("Rotation {:.0}°", src.transform.rotation_deg),
                -180.0..=180.0,
                src.transform.rotation_deg,
                1.0,
                BroadcastMsg::SetSourceRotation,
            ))
            // Chroma Key
            .push(
                row![
                    button(
                        text(if f.chroma_key.enabled {
                            "Chroma Key: ON"
                        } else {
                            "Chroma Key: OFF"
                        })
                        .font(UI_SEMIBOLD)
                        .size(11.0),
                    )
                    .padding(Padding::from([5, 10]))
                    .style(ghost_btn_style(t, f.chroma_key.enabled, 8.0))
                    .on_press(BroadcastMsg::ToggleChromaKey),
                    button(
                        text(format!("Key {}", f.chroma_key.key_color))
                            .font(MONO_MEDIUM)
                            .size(10.5),
                    )
                    .padding(Padding::from([5, 9]))
                    .style(ghost_btn_style(t, false, 8.0))
                    .on_press(BroadcastMsg::CycleChromaKeyColor),
                ]
                .spacing(6),
            );

        if f.chroma_key.enabled {
            inspector = inspector
                .push(slider_row(
                    t,
                    format!("Similarity {:.2}", f.chroma_key.similarity),
                    0.01..=0.80,
                    f.chroma_key.similarity,
                    0.01,
                    BroadcastMsg::SetChromaSimilarity,
                ))
                .push(slider_row(
                    t,
                    format!("Smoothness {:.2}", f.chroma_key.smoothness),
                    0.01..=0.50,
                    f.chroma_key.smoothness,
                    0.01,
                    BroadcastMsg::SetChromaSmoothness,
                ))
                .push(slider_row(
                    t,
                    format!("Spill {:.2}", f.chroma_key.spill_reduction),
                    0.0..=1.0,
                    f.chroma_key.spill_reduction,
                    0.02,
                    BroadcastMsg::SetChromaSpill,
                ));
        }

        // Color Correction
        inspector = inspector
            .push(slider_row(
                t,
                format!("Brightness {:+.2}", f.color_correction.brightness),
                -0.5..=0.5,
                f.color_correction.brightness,
                0.02,
                BroadcastMsg::SetColorBrightness,
            ))
            .push(slider_row(
                t,
                format!("Contrast {:.2}", f.color_correction.contrast),
                0.5..=2.0,
                f.color_correction.contrast,
                0.02,
                BroadcastMsg::SetColorContrast,
            ))
            .push(slider_row(
                t,
                format!("Saturation {:.2}", f.color_correction.saturation),
                0.0..=2.0,
                f.color_correction.saturation,
                0.02,
                BroadcastMsg::SetColorSaturation,
            ))
            .push(slider_row(
                t,
                format!("Gamma {:.2}", f.color_correction.gamma),
                0.5..=2.0,
                f.color_correction.gamma,
                0.02,
                BroadcastMsg::SetColorGamma,
            ));

        inspector.into()
    } else {
        column![
            section_heading(
                t,
                if is_vi {
                    "BỘ LỌC & BIẾN ĐỔI NGUỒN"
                } else {
                    "SOURCE FILTERS & TRANSFORM"
                },
            ),
            text(if is_vi {
                "Chọn một nguồn bên trái hoặc nhấp trực tiếp trên khung Preview để kéo di chuyển, đổi kích thước và chỉnh Chroma Key / Color Correction."
            } else {
                "Select a source on the left or click directly inside the live preview viewport to move, resize, and tune Chroma Key / Color Correction."
            })
            .size(12.0)
            .color(t.text_muted),
        ]
        .spacing(8)
        .into()
    };

    row![
        container(left_col)
            .width(Length::FillPortion(5))
            .padding(14)
            .style(bento_card_style(t)),
        container(right_col)
            .width(Length::FillPortion(5))
            .padding(14)
            .style(bento_card_style(t)),
    ]
    .spacing(12)
    .into()
}

fn view_audio_dsp_panel<'a>(
    project: &'a BroadcastProject,
    meters: &'a [ChannelMeterReading],
    ui: &'a BroadcastUiState,
    t: StudioTheme,
    is_vi: bool,
) -> Element<'a, BroadcastMsg> {
    let mut mixer_col = column![row![
        section_heading(
            t,
            if is_vi {
                "BÀN TRỘN WASAPI 4 TRACK & AUDIO DSP (RNNOISE AI · GATE · COMP · LIMITER)"
            } else {
                "WASAPI 4-TRACK MIXER & AUDIO DSP CHAIN (RNNOISE AI · GATE · COMP · LIMITER)"
            },
        ),
        Space::new().width(Length::Fill),
        container(text("48 kHz").font(MONO_BOLD).size(10.0).color(t.accent_text))
            .padding(Padding::from([3, 9]))
            .style(badge_pill_style(t.accent_soft, t.accent_border, t.accent_text)),
    ]
    .align_y(Alignment::Center)]
    .spacing(12);

    for ch in &project.audio_channels {
        let ch_id = ch.id.clone();
        let meter = meters.iter().find(|m| m.channel_id == ch.id);
        let peak_l = meter.map(|m| m.peak_left_db).unwrap_or(-60.0);
        let peak_r = meter.map(|m| m.peak_right_db).unwrap_or(-60.0);
        let norm_l = if ch.muted {
            0.0
        } else {
            ((peak_l + 60.0) / 60.0).clamp(0.0, 1.0)
        };
        let norm_r = if ch.muted {
            0.0
        } else {
            ((peak_r + 60.0) / 60.0).clamp(0.0, 1.0)
        };

        let expanded = ui
            .selected_audio_id
            .as_deref()
            .map(|id| id == ch.id)
            .unwrap_or(ch.kind == "mic_input");

        let mut track_pills = row![].spacing(4);
        for tr_idx in 0..4 {
            let active = ch.tracks[tr_idx];
            let id_t = ch_id.clone();
            track_pills = track_pills.push(
                button(text(format!("T{}", tr_idx + 1)).font(MONO_BOLD).size(10.0))
                    .padding(Padding::from([3, 7]))
                    .style(ghost_btn_style(t, active, 6.0))
                    .on_press(BroadcastMsg::ToggleAudioTrack(id_t, tr_idx)),
            );
        }

        let id_gain = ch_id.clone();
        let id_mute = ch_id.clone();
        let id_mono = ch_id.clone();
        let id_rnn = ch_id.clone();
        let id_sel = ch_id.clone();

        let mut card = column![
            row![
                text(&ch.name)
                    .font(DISPLAY_SEMIBOLD)
                    .size(13.5)
                    .color(t.text_primary),
                text(format!("{:+.1} dB", ch.gain_db))
                    .font(MONO_BOLD)
                    .size(11.5)
                    .color(t.accent_text),
                text(format!("L:{:.0} R:{:.0} dB", peak_l, peak_r))
                    .font(MONO_MEDIUM)
                    .size(10.5)
                    .color(t.text_muted),
                Space::new().width(Length::Fill),
                track_pills,
                button(text(if ch.muted { "MUTED" } else { "LIVE" }).font(MONO_BOLD).size(10.5))
                    .padding(Padding::from([4, 9]))
                    .style(ghost_btn_style(t, !ch.muted, 7.0))
                    .on_press(BroadcastMsg::ToggleAudioMute(id_mute)),
                button(text(if ch.mono { "Mono" } else { "Stereo" }).size(10.5))
                    .padding(Padding::from([4, 8]))
                    .style(ghost_btn_style(t, ch.mono, 7.0))
                    .on_press(BroadcastMsg::ToggleAudioMono(id_mono)),
                button(
                    text(if ch.dsp.rnnoise_enabled {
                        "AI RNNoise: ON"
                    } else {
                        "AI RNNoise"
                    })
                    .font(MONO_MEDIUM)
                    .size(10.5),
                )
                .padding(Padding::from([4, 9]))
                .style(ghost_btn_style(t, ch.dsp.rnnoise_enabled, 7.0))
                .on_press(BroadcastMsg::ToggleRnnoise(id_rnn)),
                button(text(if expanded { "▾ DSP" } else { "▸ DSP" }).size(10.5))
                    .padding(Padding::from([4, 9]))
                    .style(ghost_btn_style(t, expanded, 7.0))
                    .on_press(BroadcastMsg::SelectAudioChannel(id_sel)),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
            progress_bar(0.0..=1.0, norm_l)
                .girth(5)
                .style(glass_progress_style(t)),
            progress_bar(0.0..=1.0, norm_r)
                .girth(5)
                .style(glass_progress_style(t)),
            slider_row(
                t,
                format!("Gain {:+.1} dB", ch.gain_db),
                -40.0..=12.0,
                ch.gain_db,
                0.5,
                move |v| BroadcastMsg::SetAudioGain(id_gain.clone(), v),
            ),
        ]
        .spacing(6);

        if expanded {
            let id_sync = ch_id.clone();
            let id_gate = ch_id.clone();
            let id_gclose = ch_id.clone();
            let id_gopen = ch_id.clone();
            let id_comp = ch_id.clone();
            let id_cthr = ch_id.clone();
            let id_crat = ch_id.clone();
            let id_cmak = ch_id.clone();
            let id_lim = ch_id.clone();
            let id_lceil = ch_id.clone();

            let dsp_box = container(
                column![
                    slider_row(
                        t,
                        format!("Sync Offset {} ms", ch.sync_offset_ms),
                        -500.0..=500.0,
                        ch.sync_offset_ms as f32,
                        10.0,
                        move |v| BroadcastMsg::SetAudioSyncOffset(id_sync.clone(), v.round() as i32),
                    ),
                    row![
                        button(
                            text(if ch.dsp.noise_gate_enabled {
                                "Noise Gate: ON"
                            } else {
                                "Noise Gate: OFF"
                            })
                            .size(11.0),
                        )
                        .padding(Padding::from([5, 10]))
                        .style(ghost_btn_style(t, ch.dsp.noise_gate_enabled, 8.0))
                        .on_press(BroadcastMsg::ToggleNoiseGate(id_gate)),
                        button(
                            text(if ch.dsp.compressor_enabled {
                                "Compressor: ON"
                            } else {
                                "Compressor: OFF"
                            })
                            .size(11.0),
                        )
                        .padding(Padding::from([5, 10]))
                        .style(ghost_btn_style(t, ch.dsp.compressor_enabled, 8.0))
                        .on_press(BroadcastMsg::ToggleCompressor(id_comp)),
                        button(
                            text(if ch.dsp.limiter_enabled {
                                "Limiter: ON"
                            } else {
                                "Limiter: OFF"
                            })
                            .size(11.0),
                        )
                        .padding(Padding::from([5, 10]))
                        .style(ghost_btn_style(t, ch.dsp.limiter_enabled, 8.0))
                        .on_press(BroadcastMsg::ToggleLimiter(id_lim)),
                    ]
                    .spacing(6),
                    slider_row(
                        t,
                        format!("Gate Close {:.0} dB", ch.dsp.gate_close_db),
                        -70.0..=-10.0,
                        ch.dsp.gate_close_db,
                        1.0,
                        move |v| BroadcastMsg::SetGateCloseDb(id_gclose.clone(), v),
                    ),
                    slider_row(
                        t,
                        format!("Gate Open {:.0} dB", ch.dsp.gate_open_db),
                        -65.0..=-5.0,
                        ch.dsp.gate_open_db,
                        1.0,
                        move |v| BroadcastMsg::SetGateOpenDb(id_gopen.clone(), v),
                    ),
                    slider_row(
                        t,
                        format!("Comp Thresh {:.0} dB", ch.dsp.comp_threshold_db),
                        -45.0..=-2.0,
                        ch.dsp.comp_threshold_db,
                        1.0,
                        move |v| BroadcastMsg::SetCompThreshold(id_cthr.clone(), v),
                    ),
                    slider_row(
                        t,
                        format!("Comp Ratio {:.1}:1", ch.dsp.comp_ratio),
                        1.5..=16.0,
                        ch.dsp.comp_ratio,
                        0.5,
                        move |v| BroadcastMsg::SetCompRatio(id_crat.clone(), v),
                    ),
                    slider_row(
                        t,
                        format!("Comp Makeup +{:.1} dB", ch.dsp.comp_makeup_db),
                        0.0..=18.0,
                        ch.dsp.comp_makeup_db,
                        0.5,
                        move |v| BroadcastMsg::SetCompMakeup(id_cmak.clone(), v),
                    ),
                    slider_row(
                        t,
                        format!("Limiter Ceiling {:.1} dB", ch.dsp.limiter_ceiling_db),
                        -12.0..=-0.1,
                        ch.dsp.limiter_ceiling_db,
                        0.2,
                        move |v| BroadcastMsg::SetLimiterCeiling(id_lceil.clone(), v),
                    ),
                ]
                .spacing(6),
            )
            .padding(10)
            .style(inset_box_style(t));
            card = card.push(dsp_box);
        }

        mixer_col = mixer_col.push(
            container(card)
                .width(Length::Fill)
                .padding(12)
                .style(inset_box_style(t)),
        );
    }

    container(mixer_col)
        .width(Length::Fill)
        .padding(16)
        .style(bento_card_style(t))
        .into()
}

fn view_output_rtmp_vcam_panel<'a>(
    project: &'a BroadcastProject,
    ui: &'a BroadcastUiState,
    t: StudioTheme,
    is_vi: bool,
) -> Element<'a, BroadcastMsg> {
    let out = &project.output;
    let vcam_info = match &ui.vcam_driver {
        Some(st) if st.registered => format!(
            "✓ DirectShow 64-bit Registered ({})",
            st.friendly_name
        ),
        Some(st) if st.dll_available => {
            "mincapture-vcam64.dll found — Click Register Driver (Admin UAC)".into()
        }
        _ => "mincapture-vcam64.dll not found in resources/".into(),
    };

    let encoder_bento = container(
        column![
            row![
                section_heading(
                    t,
                    if is_vi {
                        "CẤU HÌNH VIDEO & ENCODER"
                    } else {
                        "VIDEO OUTPUT & ENCODER"
                    },
                ),
                Space::new().width(Length::Fill),
                container(
                    text(format!(
                        "{}×{} · {} FPS",
                        project.canvas_width, project.canvas_height, project.fps
                    ))
                    .font(MONO_BOLD)
                    .size(10.0)
                    .color(t.accent_text),
                )
                .padding(Padding::from([3, 8]))
                .style(badge_pill_style(t.accent_soft, t.accent_border, t.accent_text)),
            ]
            .align_y(Alignment::Center),
            row![
                button(
                    text(format!("{}×{}", project.canvas_width, project.canvas_height))
                        .font(MONO_MEDIUM)
                        .size(11.0),
                )
                .padding(Padding::from([6, 10]))
                .style(ghost_btn_style(t, true, 9.0))
                .on_press(BroadcastMsg::CycleResolution),
                button(text(format!("{} FPS", project.fps)).font(MONO_MEDIUM).size(11.0))
                    .padding(Padding::from([6, 10]))
                    .style(ghost_btn_style(t, true, 9.0))
                    .on_press(BroadcastMsg::CycleFps),
                button(text(format!("Encoder: {}", out.encoder)).font(MONO_MEDIUM).size(11.0))
                    .padding(Padding::from([6, 10]))
                    .style(ghost_btn_style(t, false, 9.0))
                    .on_press(BroadcastMsg::CycleEncoder),
                button(
                    text(format!("Rate: {}", out.rate_control.to_uppercase()))
                        .font(MONO_MEDIUM)
                        .size(11.0),
                )
                .padding(Padding::from([6, 10]))
                .style(ghost_btn_style(t, false, 9.0))
                .on_press(BroadcastMsg::CycleRateControl),
            ]
            .spacing(6),
            row![
                button(
                    text(format!("Container: {}", out.container.to_uppercase()))
                        .font(MONO_MEDIUM)
                        .size(11.0),
                )
                .padding(Padding::from([6, 10]))
                .style(ghost_btn_style(t, false, 9.0))
                .on_press(BroadcastMsg::CycleContainer),
                button(
                    text(if out.auto_remux_mp4 {
                        "Auto Remux MP4: ON"
                    } else {
                        "Auto Remux MP4: OFF"
                    })
                    .size(11.0),
                )
                .padding(Padding::from([6, 10]))
                .style(ghost_btn_style(t, out.auto_remux_mp4, 9.0))
                .on_press(BroadcastMsg::ToggleAutoRemux),
                button(
                    text(format!("Replay: {}s", out.replay_duration_sec))
                        .font(MONO_MEDIUM)
                        .size(11.0),
                )
                .padding(Padding::from([6, 10]))
                .style(ghost_btn_style(t, false, 9.0))
                .on_press(BroadcastMsg::CycleReplayDuration),
            ]
            .spacing(6),
            slider_row(
                t,
                format!("Bitrate {} kbps", out.bitrate_kbps),
                2500.0..=45000.0,
                out.bitrate_kbps as f32,
                500.0,
                |v| BroadcastMsg::SetBitrateKbps(v.round() as u32),
            ),
        ]
        .spacing(10),
    )
    .width(Length::FillPortion(6))
    .padding(16)
    .style(bento_card_style(t));

    let rtmp_bento = container(
        column![
            row![
                section_heading(
                    t,
                    if is_vi { "PHÁT TRỰC TIẾP RTMP" } else { "RTMP LIVESTREAM" },
                ),
                Space::new().width(Length::Fill),
                button(
                    text(out.rtmp.service.to_uppercase())
                        .font(MONO_BOLD)
                        .size(10.5),
                )
                .padding(Padding::from([4, 10]))
                .style(ghost_btn_style(t, true, 999.0))
                .on_press(BroadcastMsg::CycleRtmpService),
            ]
            .align_y(Alignment::Center),
            text_input("rtmp://...", &out.rtmp.server_url)
                .on_input(BroadcastMsg::SetRtmpUrl)
                .padding(Padding::from([7, 10]))
                .style(glass_input_style(t)),
            row![
                text_input("Stream Key...", &out.rtmp.stream_key)
                    .secure(!ui.show_stream_key)
                    .on_input(BroadcastMsg::SetRtmpKey)
                    .padding(Padding::from([7, 10]))
                    .style(glass_input_style(t)),
                button(text(if ui.show_stream_key { "Hide" } else { "Show" }).size(11.0))
                    .padding(Padding::from([7, 10]))
                    .style(ghost_btn_style(t, ui.show_stream_key, 9.0))
                    .on_press(BroadcastMsg::ToggleShowStreamKey),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        ]
        .spacing(10),
    )
    .width(Length::FillPortion(4))
    .padding(16)
    .style(bento_card_style(t));

    let vcam_bento = container(
        row![
            column![
                text("VIRTUAL CAMERA 64-BIT DIRECTSHOW")
                    .font(MONO_BOLD)
                    .size(10.5)
                    .color(t.accent_text),
                text(vcam_info).size(11.5).color(t.text_secondary),
            ]
            .spacing(3)
            .width(Length::Fill),
            button(
                text(format!("Target: {}", out.virtual_cam.target))
                    .font(MONO_MEDIUM)
                    .size(11.0),
            )
            .padding(Padding::from([6, 10]))
            .style(ghost_btn_style(t, false, 9.0))
            .on_press(BroadcastMsg::CycleVcamTarget),
            button(
                text(format!("{} FPS", out.virtual_cam.fps))
                    .font(MONO_MEDIUM)
                    .size(11.0),
            )
            .padding(Padding::from([6, 10]))
            .style(ghost_btn_style(t, false, 9.0))
            .on_press(BroadcastMsg::CycleVcamFps),
            button(
                text(if out.virtual_cam.mirror_horizontal {
                    "Mirror: ON"
                } else {
                    "Mirror"
                })
                .size(11.0),
            )
            .padding(Padding::from([6, 10]))
            .style(ghost_btn_style(t, out.virtual_cam.mirror_horizontal, 9.0))
            .on_press(BroadcastMsg::ToggleVcamMirror),
            button(
                text(if is_vi { "Đăng ký Driver" } else { "Register Driver" })
                    .font(UI_SEMIBOLD)
                    .size(11.0),
            )
            .padding(Padding::from([6, 12]))
            .style(primary_btn_style(t))
            .on_press(BroadcastMsg::RegisterVcamDriver),
            button(text(if is_vi { "Gỡ Driver" } else { "Unregister" }).size(11.0))
                .padding(Padding::from([6, 10]))
                .style(ghost_btn_style(t, false, 9.0))
                .on_press(BroadcastMsg::UnregisterVcamDriver),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding(16)
    .style(bento_card_style(t));

    column![
        row![encoder_bento, rtmp_bento]
            .spacing(12)
            .align_y(Alignment::Start),
        vcam_bento,
    ]
    .spacing(12)
    .into()
}

fn slider_row<'a, F>(
    t: StudioTheme,
    label: String,
    range: std::ops::RangeInclusive<f32>,
    value: f32,
    step: f32,
    on_change: F,
) -> Element<'a, BroadcastMsg>
where
    F: Fn(f32) -> BroadcastMsg + 'a,
{
    row![
        text(label)
            .font(MONO_MEDIUM)
            .size(11.0)
            .color(t.text_secondary)
            .width(Length::Fixed(164.0)),
        slider(range, value, on_change)
            .step(step)
            .style(glass_slider_style(t)),
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broadcast_scene_source_and_dsp_mutations_update_project_cleanly() {
        let mut proj = BroadcastProject::default();
        let mut ui = BroadcastUiState::new();
        let init_scenes = proj.scenes.len();

        assert!(ui.apply_project_mutation(&mut proj, &BroadcastMsg::AddScene));
        assert_eq!(proj.scenes.len(), init_scenes + 1);

        assert!(ui.apply_project_mutation(&mut proj, &BroadcastMsg::AddTextSource));
        let sc = ui.active_editing_scene(&proj).unwrap();
        assert_eq!(sc.sources.len(), 1);
        assert!(ui.selected_source_id.is_some());

        assert!(ui.apply_project_mutation(&mut proj, &BroadcastMsg::ToggleChromaKey));
        assert!(ui.apply_project_mutation(&mut proj, &BroadcastMsg::SetChromaSimilarity(0.45)));
        let src = &ui.active_editing_scene(&proj).unwrap().sources[0];
        assert!(src.filters.chroma_key.enabled);
        assert!((src.filters.chroma_key.similarity - 0.45).abs() < 0.001);

        let mic_id = proj.audio_channels[1].id.clone();
        assert!(ui.apply_project_mutation(
            &mut proj,
            &BroadcastMsg::SetAudioGain(mic_id.clone(), 4.5)
        ));
        assert!(ui.apply_project_mutation(
            &mut proj,
            &BroadcastMsg::ToggleAudioTrack(mic_id.clone(), 3)
        ));
        assert!((proj.audio_channels[1].gain_db - 4.5).abs() < 0.01);
        assert!(proj.audio_channels[1].tracks[3]);
    }
}
