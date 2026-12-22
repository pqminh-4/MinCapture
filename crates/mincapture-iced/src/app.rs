//! Pure Rust Native Iced 0.14 Multi-Window Daemon UI for MinCapture (MinDesign v2 — Laser Cyan-Indigo).
//! 100% feature parity with Avalonia `native-ui` & `src-tauri`, directly connected to `mincapture-core` (zero FFI).

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use iced::futures::SinkExt;
use iced::keyboard;
use iced::widget::{
    button, column, container, image as iced_image, progress_bar, row, scrollable, slider, stack,
    text, text_input, Space,
};
use iced::{
    window, Alignment, Border, Color, Element, Event, Length, Padding, Point, Shadow, Size,
    Subscription, Task, Theme, Vector,
};
use mincapture_core::broadcast::model::{
    BroadcastDeviceInventory, BroadcastProject, BroadcastRuntimeStatus, ChannelMeterReading,
};
use mincapture_core::broadcast::sources::webcam::list_webcams;
use mincapture_core::broadcast::virtual_cam::{
    inspect_driver_status, register_driver, unregister_driver, VirtualCamDriverStatus,
};
use mincapture_core::capture::qr_color::{decode_qr_from_rgba, sample_pixel_rgba, PixelColor};
use mincapture_core::capture::screen::{
    capture_monitor_target, capture_virtual_desktop, crop_rgba_buffer, list_monitors_info,
    save_rgba_as_capture,
};
use mincapture_core::capture::scroll::capture_scrolling_region;
use mincapture_core::events::{CoreEventSink, EventSink};
use mincapture_core::ocr::models::{
    download_default_models, import_local_models, inspect_model_status,
};
use mincapture_core::ocr::{OcrModelStatus, OcrResult};
use mincapture_core::platform::clipboard;
use mincapture_core::platform::diagnostics::{
    collect_system_report, download_and_install_ffmpeg, import_ffmpeg_from_file,
    ComponentProgressEvent, SystemComponentsReport,
};
use mincapture_core::platform::windows_info::{
    enumerate_visible_windows, get_virtual_desktop_bounds,
};
use mincapture_core::recorder::export::{export_trimmed_media_with_id, ExportProgressEvent};
use mincapture_core::recorder::pipeline::RecordingStatePayload;
use mincapture_core::recorder::probe::probe_hardware;
use mincapture_core::state::{CachedCaptureSession, CoreState, MonitorInfo};
use mincapture_core::storage::db::{CaptureRecord, LibraryQuery, LibraryStats};
use mincapture_core::storage::settings::AppSettings;
use mincapture_core::updater::{
    check_for_native_updates, download_and_install_native_update, UpdateCheckResult,
    UpdateProgressEvent,
};
use minstudio_ui::chrome::{crafted_by_badge, spatial_header, TitlebarProps};
use minstudio_ui::dock::{
    bottom_action_dock, left_floating_dock, spatial_shell, DockItem, FloatingDockState,
    SpatialShellProps,
};
use minstudio_ui::fonts::{
    DISPLAY_SEMIBOLD, MONO_BOLD, MONO_MEDIUM, UI_MEDIUM, UI_REGULAR, UI_SEMIBOLD,
};
use minstudio_ui::theme::{
    badge_pill_style, bento_card_style, ghost_btn_style, glass_elevated_style, glass_input_style,
    glass_progress_style, glass_scrollable_style, glass_slider_style, inset_box_style,
    primary_btn_style, StudioTheme,
};
use minstudio_ui::widgets::{keycap, section_heading, v_divider};
use minstudio_ui::{
    apply_window_backdrop_for_window, bento_tile, AppId, BackdropBlurMode, BackdropStatus,
    GlassSettings, LayoutPreset, ThemeMode,
};
use tokio::sync::mpsc;

use crate::annotations::{rasterize_annotated_image, AnnotationItem};
use crate::broadcast_ui::{view_broadcast_studio, BroadcastMsg, BroadcastUiState};
use crate::loupe::{pixel_loupe_canvas, sample_loupe_patch};
use crate::overlay::{view_overlay, OverlayCommit, OverlayMsg, OverlayState};
use crate::platform::{
    self, get_primary_screen_logical_size, get_system_dpi_scale, hwnd_from_window,
    load_window_icon, open_file_default, open_path_in_explorer, register_global_hotkeys,
    set_startup_registry, set_window_click_through, set_window_exclude_from_capture,
    set_window_opacity, set_window_physical_bounds_topmost, shared_platform,
    take_platform_receiver, PlatformCommand,
};
use crate::secondary::{
    format_elapsed_mmss, view_input_hud, view_pin_window, view_recorder_hud, InputEventPayload,
    InputHudState, PinMsg, PinWindowState, RecorderHudMsg,
};
use crate::studio_ui::{view_annotation_studio, AnnotationStudioState, StudioMsg};

// ============================================================================
// Core Event Sink Stream
// ============================================================================

#[derive(Debug, Clone)]
pub enum CoreEvent {
    BroadcastStatus(BroadcastRuntimeStatus),
    BroadcastMeters(Vec<ChannelMeterReading>),
    BroadcastError(String),
    RecorderState(RecordingStatePayload),
    InputHud(InputEventPayload),
    ComponentProgress(ComponentProgressEvent),
    ScrollProgress {
        step: usize,
        max_frames: usize,
        total_height: u32,
    },
    ExportProgress(ExportProgressEvent),
    UpdateProgress(UpdateProgressEvent),
}

struct IcedCoreSink {
    tx: mpsc::UnboundedSender<CoreEvent>,
}

impl CoreEventSink for IcedCoreSink {
    fn emit_json(&self, event: &str, payload_json: String) {
        match event {
            "mincapture://broadcast-stats" | "mincapture://broadcast-status" => {
                if let Ok(st) = serde_json::from_str::<BroadcastRuntimeStatus>(&payload_json) {
                    let _ = self.tx.send(CoreEvent::BroadcastStatus(st));
                }
            }
            "mincapture://broadcast-meters" => {
                if let Ok(meters) = serde_json::from_str::<Vec<ChannelMeterReading>>(&payload_json) {
                    let _ = self.tx.send(CoreEvent::BroadcastMeters(meters));
                }
            }
            "mincapture://broadcast-error" => {
                let msg = serde_json::from_str::<String>(&payload_json)
                    .unwrap_or_else(|_| payload_json.trim_matches('"').to_string());
                let _ = self.tx.send(CoreEvent::BroadcastError(msg));
            }
            "mincapture://recorder-state" => {
                if let Ok(st) = serde_json::from_str::<RecordingStatePayload>(&payload_json) {
                    let _ = self.tx.send(CoreEvent::RecorderState(st));
                }
            }
            "mincapture://input-event" => {
                if let Ok(ev) = serde_json::from_str::<InputEventPayload>(&payload_json) {
                    let _ = self.tx.send(CoreEvent::InputHud(ev));
                }
            }
            "mincapture://component-progress" => {
                if let Ok(ev) = serde_json::from_str::<ComponentProgressEvent>(&payload_json) {
                    let _ = self.tx.send(CoreEvent::ComponentProgress(ev));
                }
            }
            "mincapture://scroll-progress" => {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&payload_json) {
                    let step = v.get("step").and_then(|x| x.as_u64()).unwrap_or(0) as usize;
                    let max_frames =
                        v.get("maxFrames").and_then(|x| x.as_u64()).unwrap_or(20) as usize;
                    let total_height =
                        v.get("totalHeight").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                    let _ = self.tx.send(CoreEvent::ScrollProgress {
                        step,
                        max_frames,
                        total_height,
                    });
                }
            }
            "mincapture://export-progress" => {
                if let Ok(ev) = serde_json::from_str::<ExportProgressEvent>(&payload_json) {
                    let _ = self.tx.send(CoreEvent::ExportProgress(ev));
                }
            }
            "mincapture://update-progress" => {
                if let Ok(ev) = serde_json::from_str::<UpdateProgressEvent>(&payload_json) {
                    let _ = self.tx.send(CoreEvent::UpdateProgress(ev));
                }
            }
            _ => {}
        }
    }
}

static CORE_EVENT_RX: OnceLock<Mutex<Option<mpsc::UnboundedReceiver<CoreEvent>>>> = OnceLock::new();

fn take_core_event_rx() -> Option<mpsc::UnboundedReceiver<CoreEvent>> {
    CORE_EVENT_RX.get().and_then(|m| m.lock().ok()?.take())
}

// ============================================================================
// Multi-Window & App State Types
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StudioTab {
    CaptureHud,
    AnnotationStudio,
    OcrLab,
    Broadcast,
    Library,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowKind {
    Main,
    Overlay,
    Pin,
    RecorderHud,
    InputHud,
}

#[derive(Debug, Clone)]
pub struct CaptureSnapshotOutput {
    pub record: CaptureRecord,
    pub preview_rgba: Vec<u8>,
    pub preview_w: u32,
    pub preview_h: u32,
    pub full_rgba: Arc<Vec<u8>>,
    pub full_w: u32,
    pub full_h: u32,
    pub center_color: Option<PixelColor>,
    pub loupe_patch: Vec<Color>,
    pub qr_decoded: Option<String>,
    pub pending_studio_items: Vec<AnnotationItem>,
    pub open_studio: bool,
    pub open_pin: bool,
}

#[derive(Debug, Clone)]
pub struct TrimmerState {
    pub record: CaptureRecord,
    pub start_sec: String,
    pub end_sec: String,
    pub format: String, // "mp4" | "gif" | "webp"
    pub gif_fps: u32,
    pub gif_width: u32,
    pub exporting: bool,
    pub progress_pct: f32,
}

#[derive(Debug, Clone)]
pub enum Message {
    // Window & Daemon lifecycle
    WindowOpened(window::Id),
    WindowCloseRequested(window::Id),
    WindowClosed(window::Id),
    WindowResized(window::Id, Size),
    DragMainWindow,
    MinimizeMainWindow,
    ToggleMaximizeMainWindow,
    RequestCloseMainWindow,
    QuitApp,
    Noop,

    // Global Keyboard / Modifiers / Command Palette
    ModifiersChanged(keyboard::Modifiers),
    KeyPressed(keyboard::Key, keyboard::Modifiers),
    ToggleCommandPalette,
    PaletteQueryChanged(String),

    // Theme & Navigation
    // MinDesign v3.2 VisionOS Theme, Floating Dock & Live Glass Settings
    BackdropApplied(BackdropStatus),
    #[allow(dead_code)]
    CycleThemeMode,
    SetThemeMode(ThemeMode),
    ToggleGlassPanel,
    ApplyGlassSettings(GlassSettings),
    SetBackdropFrost(f32),
    SetMenuExpandedFrost(f32),
    SetBackdropBlurMode(BackdropBlurMode),
    DockHover(bool),
    ToggleDockPin,
    DockAnimTick(Instant),
    CursorMoved(window::Id, [f32; 2]),
    ToggleLanguage,
    SelectTab(StudioTab),

    // Platform Signals (Tray + Global Hotkeys)
    PlatformSignal(PlatformCommand),
    CoreSignal(CoreEvent),

    // Capture & Overlay
    StartOverlay(String), // "region" | "ocr" | "scroll" | "color" | "record"
    OverlayReady(Result<Arc<CachedCaptureSession>, String>),
    OverlayEvent(OverlayMsg),
    CaptureFullscreen,
    CaptureMonitor(u32),
    CycleCaptureDelay,
    CaptureFinished(Result<CaptureSnapshotOutput, String>),
    ScrollCaptureFinished(Result<CaptureSnapshotOutput, String>),
    CopyColorHex(String),
    CopyText(String),
    CopyLatestImage,
    CopyCaptureImage(String),
    OpenLatestInStudio,

    // Floating PinWindow
    PinCaptureRecord(CaptureRecord),
    PinLatestCapture,
    PinLoaded(Result<(CaptureRecord, image::RgbaImage), String>),
    PinEvent(window::Id, PinMsg),
    PinOcrFinished(window::Id, Result<OcrResult, String>),

    // Quick Recorder & Input HUD (`InputHookController`)
    ToggleQuickRecord,
    StartRegionRecording {
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    },
    QuickRecordStarted(Result<RecordingStatePayload, String>),
    QuickRecordStopped(Result<CaptureRecord, String>),
    RecorderHudEvent(RecorderHudMsg),
    ToggleInputHud,
    ToggleClickRipplesPref,
    ToggleKeystrokesPref,
    ToggleHideHudPref,
    TickLiveAnim,
    TickRecorderClock,

    // Annotation Studio
    StudioEvent(StudioMsg),
    StudioSaved(Result<CaptureSnapshotOutput, String>),

    // OCR Lab & Auto-Download PP-OCRv5
    RunOcrOnLatest,
    RunOcrOnRecord(CaptureRecord),
    OcrFinished(Result<OcrResult, String>),
    RefreshOcrStatus,
    DownloadOcrModels,
    OcrModelsDownloaded(Result<OcrModelStatus, String>),
    ImportOcrModels,
    CycleOcrEngine,
    CycleOcrLanguage,
    ToggleOcrAutoCopy,
    ToggleOcrPreserveIndent,

    // Broadcast Studio (60fps Raw Frame Preview + Scenes/Sources/DSP)
    BroadcastTick,
    BroadcastEvent(BroadcastMsg),
    BroadcastActionDone(Result<BroadcastRuntimeStatus, String>),
    BroadcastRecordSaved(Result<CaptureRecord, String>),
    BroadcastDevicesLoaded(BroadcastDeviceInventory),
    BroadcastFilePicked(bool, Option<String>),
    VcamDriverResult(Result<VirtualCamDriverStatus, String>),

    // Library (SQLite FTS5) & Video Trimmer
    SearchLibraryChanged(String),
    FilterKind(Option<String>),
    ToggleFavoritesFilter,
    ToggleCaptureFavorite(String, bool),
    OpenCaptureInStudio(CaptureRecord),
    RevealInExplorer(String),
    OpenExternalFile(String),
    DeleteCapture(String),
    RefreshLibrary,
    OpenTrimmer(CaptureRecord),
    CloseTrimmer,
    TrimmerStartChanged(String),
    TrimmerEndChanged(String),
    TrimmerCycleFormat,
    TrimmerCycleGifFps,
    TrimmerCycleGifWidth,
    StartTrimExport,
    CancelTrimExport,
    TrimExportFinished(Result<CaptureRecord, String>),

    // Settings, Diagnostics, FFmpeg Auto-Download & Ed25519 Auto-Updater
    PickSaveDir,
    SaveDirPicked(Option<String>),
    CycleImageFormat,
    ToggleAutoCopy,
    ToggleOpenStudioAfterCapture,
    ToggleOcrAutoIndex,
    ToggleMinimizeToTray,
    ToggleLaunchAtStartup,
    UpdateHotkeyField(String, String),
    ApplyHotkeysNow,
    SaveSettings,
    RefreshSystemReport,
    SystemReportLoaded(SystemComponentsReport),
    DownloadFfmpeg,
    FfmpegDownloadDone(Result<String, String>),
    ImportFfmpegExe,
    CheckForUpdates,
    UpdateCheckDone(Result<UpdateCheckResult, String>),
    SilentUpdateCheckDone(Result<UpdateCheckResult, String>),
    InstallNativeUpdate,
    UpdateInstallDone(Result<bool, String>),

    DismissToast,
}

pub struct MinCaptureApp {
    core: Option<Arc<CoreState>>,
    sink: EventSink,
    theme_mode: ThemeMode,
    backdrop_status: BackdropStatus,
    glass: GlassSettings,
    dock: FloatingDockState,
    glass_panel_open: bool,
    cursor_norm: [f32; 2],
    main_size: Size,
    started_at: Instant,
    last_dock_tick: Option<Instant>,
    is_vi: bool,
    active_tab: StudioTab,

    // Multi-window daemon registry
    windows: HashMap<window::Id, WindowKind>,
    main_window_id: Option<window::Id>,
    restore_main_after_overlay: bool,
    overlay_window: Option<(window::Id, OverlayState)>,
    pin_windows: HashMap<window::Id, PinWindowState>,
    recorder_hud_id: Option<window::Id>,
    input_hud_id: Option<window::Id>,
    input_hud_state: InputHudState,

    // Keyboard & Command Palette
    modifiers: keyboard::Modifiers,
    palette_open: bool,
    palette_query: String,

    // Core data & Capture state
    monitors: Vec<MonitorInfo>,
    settings: AppSettings,
    ocr_status: Option<OcrModelStatus>,
    ocr_busy: bool,
    ocr_downloading: bool,
    last_ocr: Option<OcrResult>,

    latest_capture: Option<CaptureRecord>,
    latest_preview: Option<iced_image::Handle>,
    center_color: Option<PixelColor>,
    loupe_patch: Vec<Color>,
    qr_decoded: Option<String>,
    capture_busy: bool,
    scroll_status: Option<String>,

    // Annotation Studio
    studio: AnnotationStudioState,

    // Quick Recorder & Input Hook
    recorder_state: RecordingStatePayload,
    input_hud_enabled: bool,

    // Broadcast Studio
    broadcast_project: BroadcastProject,
    broadcast_status: BroadcastRuntimeStatus,
    meters: Vec<ChannelMeterReading>,
    broadcast_ui: BroadcastUiState,

    // Library & Trimmer
    library_search: String,
    library_kind_filter: Option<String>,
    favorites_only: bool,
    library_items: Vec<CaptureRecord>,
    library_stats: LibraryStats,
    trimmer: Option<TrimmerState>,

    // Diagnostics, FFmpeg downloader & Updater
    sys_report: Option<SystemComponentsReport>,
    ffmpeg_busy: bool,
    ffmpeg_progress: Option<ComponentProgressEvent>,
    update_check: Option<UpdateCheckResult>,
    update_progress: Option<UpdateProgressEvent>,
    update_busy: bool,

    toast: Option<(String, bool)>,
}

impl MinCaptureApp {
    pub fn boot(start_minimized: bool) -> (Self, Task<Message>) {
        let (tx, rx) = mpsc::unbounded_channel::<CoreEvent>();
        let _ = CORE_EVENT_RX.set(Mutex::new(Some(rx)));
        let sink: EventSink = Arc::new(IcedCoreSink { tx });

        let monitors = list_monitors_info().unwrap_or_default();
        let (core, settings, ocr_status, bc_proj, bc_stat, vcam_st, lib_items, lib_stats, boot_err) =
            match CoreState::init() {
                Ok(st) => {
                    // Enable zero-JPEG 60 FPS raw RGBA8 frame delivery for Native Iced Broadcast Studio!
                    st.broadcast.set_raw_preview_mode(true);
                    let st = Arc::new(st);
                    let settings = st
                        .settings
                        .read()
                        .map(|g| g.clone())
                        .unwrap_or_default();
                    let ocr_status = Some(inspect_model_status(&st.models_dir));
                    let bc_proj = st.broadcast.get_project().unwrap_or_default();
                    let bc_stat = st.broadcast.snapshot_status(&st.current_save_dir());
                    let vcam_st = Some(inspect_driver_status(&st.data_dir));
                    let (items, stats) = load_library_snapshot(&st, "", None, false);
                    (
                        Some(st),
                        settings,
                        ocr_status,
                        bc_proj,
                        bc_stat,
                        vcam_st,
                        items,
                        stats,
                        None,
                    )
                }
                Err(err) => (
                    None,
                    AppSettings::default(),
                    None,
                    BroadcastProject::default(),
                    BroadcastRuntimeStatus::default(),
                    None,
                    Vec::new(),
                    empty_library_stats(),
                    Some((format!("CoreState init error: {err}"), true)),
                ),
            };

        let is_vi = settings.language != "en";
        if let Some(shared) = shared_platform() {
            shared.set_language(is_vi);
        }
        // Register all global hotkeys + Broadcast scene hotkeys right on boot!
        register_global_hotkeys(&settings.hotkeys, Some(&bc_proj));

        let mut broadcast_ui = BroadcastUiState::new();
        broadcast_ui.vcam_driver = vcam_st;

        let layout_preset = LayoutPreset::default_for_app(AppId::MinCapture);
        let mut app = Self {
            core,
            sink,
            theme_mode: ThemeMode::VisionGlass,
            backdrop_status: BackdropStatus::AcrylicActive,
            glass: GlassSettings::balanced().with_menu_expanded_frost(0.92),
            dock: layout_preset.initial_dock_state(),
            glass_panel_open: false,
            cursor_norm: [-1.0, -1.0],
            main_size: Size::new(1280.0, 820.0),
            started_at: Instant::now(),
            last_dock_tick: None,
            is_vi,
            active_tab: StudioTab::CaptureHud,
            windows: HashMap::new(),
            main_window_id: None,
            restore_main_after_overlay: false,
            overlay_window: None,
            pin_windows: HashMap::new(),
            recorder_hud_id: None,
            input_hud_id: None,
            input_hud_state: InputHudState::default(),
            modifiers: keyboard::Modifiers::default(),
            palette_open: false,
            palette_query: String::new(),
            monitors,
            settings,
            ocr_status,
            ocr_busy: false,
            ocr_downloading: false,
            last_ocr: None,
            latest_capture: None,
            latest_preview: None,
            center_color: None,
            loupe_patch: Vec::new(),
            qr_decoded: None,
            capture_busy: false,
            scroll_status: None,
            studio: AnnotationStudioState::default(),
            recorder_state: RecordingStatePayload::default(),
            input_hud_enabled: false,
            broadcast_project: bc_proj,
            broadcast_status: bc_stat,
            meters: Vec::new(),
            broadcast_ui,
            library_search: String::new(),
            library_kind_filter: None,
            favorites_only: false,
            library_items: lib_items,
            library_stats: lib_stats,
            trimmer: None,
            sys_report: None,
            ffmpeg_busy: false,
            ffmpeg_progress: None,
            update_check: None,
            update_progress: None,
            update_busy: false,
            toast: boot_err,
        };

        let mut tasks: Vec<Task<Message>> = Vec::new();
        if !start_minimized {
            tasks.push(app.open_or_focus_main_window());
        }
        tasks.push(app.spawn_refresh_system_report());
        tasks.push(app.spawn_refresh_broadcast_devices());
        if app.settings.auto_check_updates {
            if let Some(core) = app.core.clone() {
                tasks.push(Task::perform(
                    async move { check_for_native_updates(&core, false).await },
                    Message::SilentUpdateCheckDone,
                ));
            }
        }

        (app, Task::batch(tasks))
    }

    pub fn studio_theme(&self) -> StudioTheme {
        StudioTheme::with_glass(
            AppId::MinCapture,
            self.theme_mode,
            None,
            self.backdrop_status,
            self.glass,
        )
    }

    fn sync_main_backdrop(&self) -> Task<Message> {
        // Apply native DWM Acrylic/ClearGlass & Win32 WM_STYLECHANGING guard ONLY to
        // `main_window_id`, NEVER touching Overlay, Pin, RecorderHud, or InputHud!
        if let Some(id) = self.main_window_id {
            apply_window_backdrop_for_window(
                id,
                self.theme_mode,
                self.glass.blur_mode,
                Message::BackdropApplied,
            )
        } else {
            Task::none()
        }
    }

    pub fn title(&self, id: window::Id) -> String {
        match self.windows.get(&id) {
            Some(WindowKind::Overlay) => "MinCapture Overlay".into(),
            Some(WindowKind::Pin) => self
                .pin_windows
                .get(&id)
                .map(|p| format!("Pin · {}", p.record.title))
                .unwrap_or_else(|| "MinCapture Pin".into()),
            Some(WindowKind::RecorderHud) => "MinCapture Recorder HUD".into(),
            Some(WindowKind::InputHud) => "MinCapture Input HUD".into(),
            _ => format!("MinCapture v{} · MinStudio", env!("CARGO_PKG_VERSION")),
        }
    }

    pub fn theme(&self, id: window::Id) -> Theme {
        let t = self.studio_theme();
        match self.windows.get(&id) {
            Some(WindowKind::Overlay | WindowKind::Pin | WindowKind::RecorderHud | WindowKind::InputHud) => {
                Theme::custom(
                    "MinCapture Transparent",
                    iced::theme::Palette {
                        background: Color::TRANSPARENT,
                        text: t.text_primary,
                        primary: t.accent_from,
                        success: t.ok,
                        warning: t.warn,
                        danger: t.danger,
                    },
                )
            }
            _ => t.iced_theme(),
        }
    }

    pub fn style(&self, theme: &Theme) -> iced::theme::Style {
        let p = theme.palette();
        iced::theme::Style {
            background_color: p.background,
            text_color: p.text,
        }
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let mut subs = vec![
            Subscription::run(core_event_stream),
            Subscription::run(platform_event_stream),
            window::close_requests().map(Message::WindowCloseRequested),
            window::close_events().map(Message::WindowClosed),
            window::resize_events().map(|(id, sz)| Message::WindowResized(id, sz)),
            if self.theme_mode == ThemeMode::OpticalLite {
                iced::event::listen_with(listen_capture_events_lite)
            } else {
                iced::event::listen_with(listen_capture_events_full)
            },
        ];

        if self.dock.is_animating() {
            subs.push(window::frames().map(Message::DockAnimTick));
        }

        // 60 FPS Zero-JPEG Raw RGBA8 Broadcast Preview Frame Poller
        if self.active_tab == StudioTab::Broadcast
            && self.broadcast_status.preview_active
            && self.main_window_id.is_some()
        {
            subs.push(iced::time::every(Duration::from_millis(16)).map(|_| Message::BroadcastTick));
        }

        // 60 FPS Input HUD Click Ripple & Keystroke Animation Ticker
        if self.input_hud_id.is_some() && self.input_hud_state.is_animating() {
            subs.push(iced::time::every(Duration::from_millis(16)).map(|_| Message::TickLiveAnim));
        }

        // 4 Hz Quick Recorder Elapsed Clock Ticker
        if self.recorder_hud_id.is_some()
            || self.recorder_state.status == "recording"
            || self.recorder_state.status == "paused"
        {
            subs.push(
                iced::time::every(Duration::from_millis(250)).map(|_| Message::TickRecorderClock),
            );
        }

        Subscription::batch(subs)
    }

    fn open_or_focus_main_window(&mut self) -> Task<Message> {
        if let Some(id) = self.main_window_id {
            return Task::batch([window::minimize(id, false), window::gain_focus(id)]);
        }

        let mut settings = window::Settings {
            size: Size::new(1280.0, 820.0),
            min_size: Some(Size::new(960.0, 640.0)),
            position: window::Position::Centered,
            decorations: false,
            resizable: true,
            transparent: true,
            icon: load_window_icon(),
            exit_on_close_request: false,
            ..Default::default()
        };
        #[cfg(target_os = "windows")]
        {
            settings.platform_specific.undecorated_shadow = true;
            settings.platform_specific.corner_preference =
                window::settings::platform::CornerPreference::Round;
        }

        let (id, open_task) = window::open(settings);
        self.main_window_id = Some(id);
        self.windows.insert(id, WindowKind::Main);
        open_task.map(Message::WindowOpened)
    }

    fn close_all_and_exit(&mut self) -> Task<Message> {
        if let Some(core) = self.core.clone() {
            std::thread::spawn(move || core.shutdown_all());
        }
        platform::shutdown_platform_runtime();
        iced::exit()
    }

    fn push_toast(&mut self, msg: impl Into<String>, is_err: bool) {
        self.toast = Some((msg.into(), is_err));
    }

    fn spawn_refresh_system_report(&self) -> Task<Message> {
        let Some(core) = self.core.clone() else {
            return Task::none();
        };
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    collect_system_report(&core.data_dir, &core.models_dir)
                })
                .await
                .ok()
            },
            |opt| match opt {
                Some(rep) => Message::SystemReportLoaded(rep),
                None => Message::Noop,
            },
        )
    }

    fn spawn_refresh_broadcast_devices(&self) -> Task<Message> {
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    let monitors = list_monitors_info().unwrap_or_default();
                    let windows = enumerate_visible_windows();
                    let webcams = list_webcams();
                    let hw = probe_hardware();
                    BroadcastDeviceInventory {
                        monitors,
                        windows,
                        webcams,
                        audio_outputs: hw.audio_output_devices,
                        audio_inputs: hw.audio_input_devices,
                        encoders: hw.encoders,
                        recommended_encoder: hw.recommended_encoder,
                    }
                })
                .await
                .ok()
            },
            |opt| match opt {
                Some(inv) => Message::BroadcastDevicesLoaded(inv),
                None => Message::Noop,
            },
        )
    }

    fn start_overlay_capture(&mut self, mode: String) -> Task<Message> {
        if self.overlay_window.is_some() || self.capture_busy {
            return Task::none();
        }
        let Some(core) = self.core.clone() else {
            return Task::none();
        };
        self.capture_busy = true;
        let delay_secs = self.settings.delay_seconds;

        // Minimize main window cleanly before freezing desktop so MinCapture never ghosts into capture!
        let hide_task = if let Some(main_id) = self.main_window_id {
            self.restore_main_after_overlay = true;
            window::minimize(main_id, true)
        } else {
            self.restore_main_after_overlay = false;
            Task::none()
        };

        let capture_task = Task::perform(
            async move {
                let wait_ms = if delay_secs > 0 {
                    delay_secs as u64 * 1000
                } else {
                    140
                };
                tokio::time::sleep(Duration::from_millis(wait_ms)).await;
                tokio::task::spawn_blocking(move || {
                    let session = capture_virtual_desktop(&mode)?;
                    let arc = Arc::new(session.clone());
                    if let Ok(mut map) = core.sessions.write() {
                        map.clear();
                        map.insert(session.id.clone(), session);
                    }
                    Ok(arc)
                })
                .await
                .map_err(|e| e.to_string())?
            },
            Message::OverlayReady,
        );

        Task::batch([hide_task, capture_task])
    }

    fn spawn_pin_window(&mut self, record: CaptureRecord, img: image::RgbaImage) -> Task<Message> {
        let pin = PinWindowState::new(record, &img);
        let sz = pin.logical_size;

        let mut settings = window::Settings {
            size: sz,
            position: window::Position::Centered,
            decorations: false,
            resizable: false,
            transparent: true,
            level: window::Level::AlwaysOnTop,
            icon: load_window_icon(),
            exit_on_close_request: false,
            ..Default::default()
        };
        #[cfg(target_os = "windows")]
        {
            settings.platform_specific.skip_taskbar = true;
            settings.platform_specific.corner_preference =
                window::settings::platform::CornerPreference::Round;
        }

        let (id, open_task) = window::open(settings);
        self.windows.insert(id, WindowKind::Pin);
        self.pin_windows.insert(id, pin);
        Task::batch([open_task.map(Message::WindowOpened), window::gain_focus(id)])
    }

    fn open_recorder_hud_window(&mut self) -> Task<Message> {
        if let Some(id) = self.recorder_hud_id {
            return window::gain_focus(id);
        }
        let (sw, sh) = get_primary_screen_logical_size();
        let hud_w = 520.0_f32;
        let hud_h = 48.0_f32;
        let pos = Point::new(((sw - hud_w) * 0.5).max(16.0), (sh - hud_h - 62.0).max(16.0));
        let hide_from_cap = self.settings.recorder.hide_hud_from_capture;

        let mut settings = window::Settings {
            size: Size::new(hud_w, hud_h),
            position: window::Position::Specific(pos),
            decorations: false,
            resizable: false,
            transparent: true,
            level: window::Level::AlwaysOnTop,
            exit_on_close_request: false,
            ..Default::default()
        };
        #[cfg(target_os = "windows")]
        {
            settings.platform_specific.skip_taskbar = true;
            settings.platform_specific.corner_preference =
                window::settings::platform::CornerPreference::Round;
        }

        let (id, open_task) = window::open(settings);
        self.windows.insert(id, WindowKind::RecorderHud);
        self.recorder_hud_id = Some(id);
        let apply_affinity = window::run(id, move |w| {
            if let Some(hwnd) = hwnd_from_window(w) {
                set_window_exclude_from_capture(hwnd, hide_from_cap);
            }
        })
        .discard();
        Task::batch([open_task.map(Message::WindowOpened), apply_affinity])
    }

    fn set_input_hud_active(&mut self, enable: bool) -> Task<Message> {
        let Some(core) = self.core.clone() else {
            return Task::none();
        };
        let clicks = self.settings.recorder.show_click_effects;
        let keys = self.settings.recorder.show_keystrokes;
        let active = core
            .input_hook
            .lock()
            .map(|mut hook| {
                if enable {
                    let c = if !clicks && !keys { true } else { clicks };
                    hook.set_enabled_with_filters(&self.sink, true, c, keys)
                } else {
                    hook.stop();
                    false
                }
            })
            .unwrap_or(false);

        self.input_hud_enabled = active;

        if active {
            if self.input_hud_id.is_some() {
                return Task::none();
            }
            let (vx, vy, vw, vh) = get_virtual_desktop_bounds();
            let scale = get_system_dpi_scale().max(1.0);
            let mut settings = window::Settings {
                size: Size::new((vw.max(640) as f32) / scale, (vh.max(480) as f32) / scale),
                position: window::Position::Specific(Point::new(
                    vx as f32 / scale,
                    vy as f32 / scale,
                )),
                decorations: false,
                resizable: false,
                transparent: true,
                level: window::Level::AlwaysOnTop,
                exit_on_close_request: false,
                ..Default::default()
            };
            #[cfg(target_os = "windows")]
            {
                settings.platform_specific.skip_taskbar = true;
                settings.platform_specific.corner_preference =
                    window::settings::platform::CornerPreference::DoNotRound;
            }
            let (id, open_task) = window::open(settings);
            self.windows.insert(id, WindowKind::InputHud);
            self.input_hud_id = Some(id);
            let setup = window::run(id, move |w| {
                if let Some(hwnd) = hwnd_from_window(w) {
                    set_window_click_through(hwnd);
                    set_window_physical_bounds_topmost(hwnd, vx, vy, vw, vh, false);
                }
            })
            .discard();
            Task::batch([
                open_task.map(Message::WindowOpened),
                window::enable_mouse_passthrough(id),
                setup,
            ])
        } else if let Some(id) = self.input_hud_id.take() {
            self.windows.remove(&id);
            self.input_hud_state.ripples.clear();
            self.input_hud_state.keys.clear();
            window::close(id)
        } else {
            Task::none()
        }
    }

    fn handle_overlay_commit(&mut self, commit: OverlayCommit) -> Task<Message> {
        let close_ov = if let Some((ov_id, _)) = self.overlay_window.take() {
            self.windows.remove(&ov_id);
            window::close(ov_id)
        } else {
            Task::none()
        };

        let restore_main = if self.restore_main_after_overlay
            && !matches!(commit.action.as_str(), "scroll" | "record" | "pin")
        {
            self.restore_main_after_overlay = false;
            if let Some(mid) = self.main_window_id {
                Task::batch([window::minimize(mid, false), window::gain_focus(mid)])
            } else {
                Task::none()
            }
        } else {
            Task::none()
        };

        // 1. Color Picker Mode
        if commit.action == "color" {
            if let Some(hex) = commit.sampled_color {
                let _ = clipboard::copy_text_to_clipboard(&hex);
                self.push_toast(
                    if self.is_vi {
                        format!("Đã sao chép mã màu: {hex}")
                    } else {
                        format!("Copied color: {hex}")
                    },
                    false,
                );
            }
            return Task::batch([close_ov, restore_main]);
        }

        // 2. Scrolling Capture Mode (`capture_scrolling_region`)
        if commit.action == "scroll" {
            let Some(core) = self.core.clone() else {
                return close_ov;
            };
            let sink = self.sink.clone();
            let settings = self.settings.clone();
            self.capture_busy = true;
            self.scroll_status = Some(if self.is_vi {
                "Đang chụp cuộn tự động (nhấn Esc để dừng sớm)...".into()
            } else {
                "Auto-scrolling & stitching (press Esc to stop early)...".into()
            });
            let scroll_task = Task::perform(
                async move {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    tokio::task::spawn_blocking(move || {
                        let stitched = capture_scrolling_region(
                            Some(&sink),
                            commit.abs_x,
                            commit.abs_y,
                            commit.width,
                            commit.height,
                            25,
                            260,
                        )?;
                        finalize_capture_snapshot(
                            &core,
                            &settings,
                            &stitched,
                            "scroll",
                            commit.source_app,
                            Vec::new(),
                            true,
                            false,
                        )
                    })
                    .await
                    .map_err(|e| e.to_string())?
                },
                Message::ScrollCaptureFinished,
            );
            return Task::batch([close_ov, scroll_task]);
        }

        // 3. Quick Screen Recording Mode
        if commit.action == "record" {
            let start_rec = Task::done(Message::StartRegionRecording {
                x: commit.abs_x,
                y: commit.abs_y,
                width: commit.width,
                height: commit.height,
            });
            return Task::batch([close_ov, start_rec]);
        }

        // 4. Cropped Region Actions: copy | save | studio | pin | ocr | qr
        let Some(core) = self.core.clone() else {
            return Task::batch([close_ov, restore_main]);
        };
        let settings = self.settings.clone();
        let action = commit.action.clone();
        let source_app = commit.source_app.clone();
        let annotations = commit.annotations.clone();

        if action == "ocr" {
            self.ocr_busy = true;
            self.active_tab = StudioTab::OcrLab;
            let ocr_cfg = settings.ocr.clone();
            let ocr_task = Task::perform(
                async move {
                    tokio::task::spawn_blocking(move || {
                        let sess = core
                            .sessions
                            .read()
                            .ok()
                            .and_then(|m| m.get(&commit.session_id).cloned())
                            .ok_or_else(|| "Capture session expired".to_string())?;
                        let cropped = crop_rgba_buffer(
                            &sess.rgba,
                            sess.width,
                            sess.height,
                            commit.x,
                            commit.y,
                            commit.width,
                            commit.height,
                        )?;
                        let mut mgr = core.ocr.lock().map_err(|e| e.to_string())?;
                        mgr.recognize_with_language(
                            &core.models_dir,
                            &cropped,
                            &ocr_cfg.engine,
                            &ocr_cfg.language,
                            ocr_cfg.preserve_code_indent,
                        )
                    })
                    .await
                    .map_err(|e| e.to_string())?
                },
                Message::OcrFinished,
            );
            return Task::batch([close_ov, restore_main, ocr_task]);
        }

        if action == "qr" {
            let qr_task = Task::perform(
                async move {
                    tokio::task::spawn_blocking(move || {
                        let sess = core
                            .sessions
                            .read()
                            .ok()
                            .and_then(|m| m.get(&commit.session_id).cloned())
                            .ok_or_else(|| "Capture session expired".to_string())?;
                        let cropped = crop_rgba_buffer(
                            &sess.rgba,
                            sess.width,
                            sess.height,
                            commit.x,
                            commit.y,
                            commit.width,
                            commit.height,
                        )?;
                        decode_qr_from_rgba(&cropped)
                            .ok_or_else(|| "No QR/Barcode detected in selected region".to_string())
                    })
                    .await
                    .map_err(|e| e.to_string())?
                },
                |res| match res {
                    Ok(qr) => Message::CopyText(qr),
                    Err(err) => Message::CaptureFinished(Err(err)),
                },
            );
            return Task::batch([close_ov, restore_main, qr_task]);
        }

        self.capture_busy = true;
        let open_studio = action == "studio";
        let open_pin = action == "pin";
        let force_copy = action == "copy";

        let cap_task = Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    let sess = core
                        .sessions
                        .read()
                        .ok()
                        .and_then(|m| m.get(&commit.session_id).cloned())
                        .ok_or_else(|| "Capture session expired".to_string())?;
                    let cropped = crop_rgba_buffer(
                        &sess.rgba,
                        sess.width,
                        sess.height,
                        commit.x,
                        commit.y,
                        commit.width,
                        commit.height,
                    )?;
                    // For studio mode, keep annotations editable; for copy/save/pin, bake inline annotations directly!
                    let (final_img, pending_items) = if open_studio {
                        (cropped, annotations)
                    } else if !annotations.is_empty() {
                        (
                            rasterize_annotated_image(&cropped, &annotations, None, None),
                            Vec::new(),
                        )
                    } else {
                        (cropped, Vec::new())
                    };
                    let mut eff_settings = settings;
                    if force_copy {
                        eff_settings.auto_copy_screenshot = true;
                    }
                    finalize_capture_snapshot(
                        &core,
                        &eff_settings,
                        &final_img,
                        "screenshot",
                        source_app,
                        pending_items,
                        open_studio,
                        open_pin,
                    )
                })
                .await
                .map_err(|e| e.to_string())?
            },
            Message::CaptureFinished,
        );

        Task::batch([close_ov, restore_main, cap_task])
    }

    pub fn update(&mut self, msg: Message) -> Task<Message> {
        match msg {
            Message::Noop => Task::none(),
            Message::WindowOpened(id) => {
                if self.main_window_id == Some(id) {
                    self.sync_main_backdrop()
                } else {
                    Task::none()
                }
            }
            Message::WindowResized(id, sz) => {
                if self.main_window_id == Some(id) {
                    self.main_size = Size::new(sz.width.max(1.0), sz.height.max(1.0));
                }
                if let Some((ov_id, ref mut ov)) = self.overlay_window {
                    if ov_id == id {
                        ov.viewport_size = sz;
                    }
                }
                Task::none()
            }
            Message::WindowCloseRequested(id) => match self.windows.get(&id).copied() {
                Some(WindowKind::Main) => self.handle_close_main(),
                Some(WindowKind::Overlay) => {
                    self.overlay_window = None;
                    self.windows.remove(&id);
                    window::close(id)
                }
                Some(WindowKind::Pin) => {
                    self.pin_windows.remove(&id);
                    self.windows.remove(&id);
                    window::close(id)
                }
                Some(WindowKind::RecorderHud) => {
                    self.recorder_hud_id = None;
                    self.windows.remove(&id);
                    window::close(id)
                }
                Some(WindowKind::InputHud) => self.set_input_hud_active(false),
                None => window::close(id),
            },
            Message::WindowClosed(id) => {
                self.windows.remove(&id);
                if self.main_window_id == Some(id) {
                    self.main_window_id = None;
                }
                if self.overlay_window.as_ref().map(|(oid, _)| *oid) == Some(id) {
                    self.overlay_window = None;
                }
                self.pin_windows.remove(&id);
                if self.recorder_hud_id == Some(id) {
                    self.recorder_hud_id = None;
                }
                if self.input_hud_id == Some(id) {
                    self.input_hud_id = None;
                }
                Task::none()
            }

            Message::DragMainWindow => self
                .main_window_id
                .map(window::drag)
                .unwrap_or_else(Task::none),
            Message::MinimizeMainWindow => self
                .main_window_id
                .map(|id| window::minimize(id, true))
                .unwrap_or_else(Task::none),
            Message::ToggleMaximizeMainWindow => self
                .main_window_id
                .map(window::toggle_maximize)
                .unwrap_or_else(Task::none),
            Message::RequestCloseMainWindow => self.handle_close_main(),
            Message::QuitApp => self.close_all_and_exit(),

            // Keyboard & Command Palette
            Message::ModifiersChanged(m) => {
                self.modifiers = m;
                Task::none()
            }
            Message::KeyPressed(key, mods) => {
                // Global Escape closes Overlay / Command Palette
                if key == keyboard::Key::Named(keyboard::key::Named::Escape) {
                    if let Some((ov_id, _)) = self.overlay_window.take() {
                        self.windows.remove(&ov_id);
                        let restore = if self.restore_main_after_overlay {
                            self.restore_main_after_overlay = false;
                            self.main_window_id
                                .map(|m| Task::batch([window::minimize(m, false), window::gain_focus(m)]))
                                .unwrap_or_else(Task::none)
                        } else {
                            Task::none()
                        };
                        return Task::batch([window::close(ov_id), restore]);
                    }
                    if self.palette_open {
                        self.palette_open = false;
                        return Task::none();
                    }
                }

                // Overlay keyboard shortcuts: C/Tab cycles color format, Enter commits
                if let Some((_, ref mut ov)) = self.overlay_window {
                    if key == keyboard::Key::Named(keyboard::key::Named::Tab)
                        || matches!(key, keyboard::Key::Character(ref c) if c.eq_ignore_ascii_case("c"))
                    {
                        ov.update(OverlayMsg::CycleColorFormat);
                        return Task::none();
                    }
                    if key == keyboard::Key::Named(keyboard::key::Named::Enter) && ov.has_selection {
                        let default_action = match ov.session.mode.as_str() {
                            "ocr" => "ocr",
                            "scroll" => "scroll",
                            "record" => "record",
                            _ => "copy",
                        };
                        let commit = ov.build_commit(default_action);
                        return self.handle_overlay_commit(commit);
                    }
                }

                // Ctrl+K Command Palette
                if mods.control()
                    && matches!(key, keyboard::Key::Character(ref c) if c.eq_ignore_ascii_case("k"))
                {
                    self.palette_open = !self.palette_open;
                    self.palette_query.clear();
                    return Task::none();
                }

                // Ctrl+Z / Ctrl+Y in Annotation Studio
                if mods.control() && self.active_tab == StudioTab::AnnotationStudio {
                    if matches!(key, keyboard::Key::Character(ref c) if c.eq_ignore_ascii_case("z")) {
                        self.studio.update(StudioMsg::Undo);
                    } else if matches!(key, keyboard::Key::Character(ref c) if c.eq_ignore_ascii_case("y"))
                    {
                        self.studio.update(StudioMsg::Redo);
                    }
                }
                Task::none()
            }
            Message::ToggleCommandPalette => {
                self.palette_open = !self.palette_open;
                self.palette_query.clear();
                Task::none()
            }
            Message::PaletteQueryChanged(q) => {
                self.palette_query = q;
                Task::none()
            }

            Message::BackdropApplied(status) => {
                self.backdrop_status = status;
                Task::none()
            }
            Message::CycleThemeMode => {
                self.theme_mode = next_theme_mode(self.theme_mode);
                self.sync_main_backdrop()
            }
            Message::SetThemeMode(mode) => {
                self.theme_mode = mode;
                self.sync_main_backdrop()
            }
            Message::ToggleGlassPanel => {
                // Theme & Glass settings live exclusively inside Settings tab
                self.glass_panel_open = false;
                self.active_tab = StudioTab::Settings;
                Task::none()
            }
            Message::ApplyGlassSettings(glass) => {
                self.glass = glass;
                self.sync_main_backdrop()
            }
            Message::SetBackdropFrost(v) => {
                self.glass.backdrop_frost = v.clamp(0.0, 1.0);
                Task::none()
            }
            Message::SetMenuExpandedFrost(v) => {
                self.glass.menu_expanded_frost = v.clamp(0.65, 0.98);
                Task::none()
            }
            Message::SetBackdropBlurMode(blur) => {
                self.glass.blur_mode = blur;
                self.sync_main_backdrop()
            }
            Message::DockHover(hovered) => {
                self.dock.set_hovered(hovered);
                self.last_dock_tick = None;
                Task::none()
            }
            Message::ToggleDockPin => {
                self.dock.toggle_pin();
                self.last_dock_tick = None;
                Task::none()
            }
            Message::DockAnimTick(now) => {
                let dt = self
                    .last_dock_tick
                    .map(|prev| now.saturating_duration_since(prev).as_secs_f32())
                    .unwrap_or(0.016);
                self.last_dock_tick = Some(now);
                self.dock.tick(dt);
                if !self.dock.is_animating() {
                    self.last_dock_tick = None;
                }
                Task::none()
            }
            Message::CursorMoved(win_id, pos) => {
                if self.main_window_id == Some(win_id) {
                    let w = self.main_size.width.max(1.0);
                    let h = self.main_size.height.max(1.0);
                    self.cursor_norm = [(pos[0] / w).clamp(0.0, 1.0), (pos[1] / h).clamp(0.0, 1.0)];
                }
                Task::none()
            }
            Message::ToggleLanguage => {
                self.is_vi = !self.is_vi;
                self.settings.language = if self.is_vi { "vi".into() } else { "en".into() };
                if let Some(shared) = shared_platform() {
                    shared.set_language(self.is_vi);
                }
                Task::none()
            }
            Message::SelectTab(tab) => {
                self.active_tab = tab;
                self.palette_open = false;
                match tab {
                    StudioTab::Library => {
                        self.reload_library();
                        Task::none()
                    }
                    StudioTab::Broadcast => self.spawn_refresh_broadcast_devices(),
                    StudioTab::Settings => self.spawn_refresh_system_report(),
                    _ => Task::none(),
                }
            }

            // Platform commands from Win32 System Tray & Global Hotkeys
            Message::PlatformSignal(cmd) => match cmd {
                PlatformCommand::ShowMain => self.open_or_focus_main_window(),
                PlatformCommand::StartOverlay(mode) => self.start_overlay_capture(mode),
                PlatformCommand::CaptureFullscreen => self.update(Message::CaptureFullscreen),
                PlatformCommand::ToggleQuickRecord => self.update(Message::ToggleQuickRecord),
                PlatformCommand::PinLatest => self.update(Message::PinLatestCapture),
                PlatformCommand::OpenBroadcast => {
                    self.active_tab = StudioTab::Broadcast;
                    Task::batch([
                        self.open_or_focus_main_window(),
                        self.spawn_refresh_broadcast_devices(),
                    ])
                }
                PlatformCommand::CheckUpdates => {
                    self.active_tab = StudioTab::Settings;
                    Task::batch([
                        self.open_or_focus_main_window(),
                        self.update(Message::CheckForUpdates),
                    ])
                }
                PlatformCommand::SwitchScene(sc_id) => {
                    self.update(Message::BroadcastEvent(BroadcastMsg::SelectScene(sc_id)))
                }
                PlatformCommand::SaveReplay => {
                    self.update(Message::BroadcastEvent(BroadcastMsg::SaveReplay))
                }
                PlatformCommand::HotkeyConflicts(list) => {
                    let joined = list
                        .iter()
                        .map(|(c, _)| c.as_str())
                        .collect::<Vec<_>>()
                        .join(", ");
                    self.push_toast(
                        if self.is_vi {
                            format!("Xung đột phím tắt toàn cục: {joined}")
                        } else {
                            format!("Global hotkey conflict: {joined}")
                        },
                        true,
                    );
                    Task::none()
                }
                PlatformCommand::QuitApp => self.close_all_and_exit(),
            },

            // Core Event Sink signals
            Message::CoreSignal(ev) => match ev {
                CoreEvent::BroadcastStatus(st) => {
                    self.broadcast_status = st;
                    Task::none()
                }
                CoreEvent::BroadcastMeters(m) => {
                    self.meters = m;
                    Task::none()
                }
                CoreEvent::BroadcastError(err) => {
                    self.push_toast(format!("Broadcast: {err}"), true);
                    Task::none()
                }
                CoreEvent::RecorderState(st) => {
                    let active = st.status == "recording" || st.status == "paused";
                    if let Some(shared) = shared_platform() {
                        shared.set_recording(active);
                    }
                    self.recorder_state = st;
                    if !active {
                        if let Some(hud_id) = self.recorder_hud_id.take() {
                            self.windows.remove(&hud_id);
                            return window::close(hud_id);
                        }
                    }
                    Task::none()
                }
                CoreEvent::InputHud(ev) => {
                    self.input_hud_state.push_event(ev);
                    Task::none()
                }
                CoreEvent::ComponentProgress(p) => {
                    self.ffmpeg_progress = Some(p);
                    Task::none()
                }
                CoreEvent::ScrollProgress {
                    step,
                    max_frames,
                    total_height,
                } => {
                    self.scroll_status = Some(format!(
                        "Scroll frame {step}/{max_frames} · {total_height}px"
                    ));
                    Task::none()
                }
                CoreEvent::ExportProgress(ep) => {
                    if let Some(ref mut tr) = self.trimmer {
                        tr.progress_pct = ep.percent;
                    }
                    Task::none()
                }
                CoreEvent::UpdateProgress(up) => {
                    self.update_progress = Some(up);
                    Task::none()
                }
            },

            // Overlay lifecycle
            Message::StartOverlay(mode) => self.start_overlay_capture(mode),
            Message::OverlayReady(Ok(session)) => {
                self.capture_busy = false;
                let vx = session.virtual_x;
                let vy = session.virtual_y;
                let vw = session.width as i32;
                let vh = session.height as i32;
                let scale = get_system_dpi_scale().max(1.0);
                let logical_sz = Size::new(
                    (session.width as f32 / scale).max(640.0),
                    (session.height as f32 / scale).max(480.0),
                );
                let mut settings = window::Settings {
                    size: logical_sz,
                    position: window::Position::Specific(Point::new(
                        vx as f32 / scale,
                        vy as f32 / scale,
                    )),
                    decorations: false,
                    resizable: false,
                    transparent: true,
                    level: window::Level::AlwaysOnTop,
                    exit_on_close_request: false,
                    ..Default::default()
                };
                #[cfg(target_os = "windows")]
                {
                    settings.platform_specific.skip_taskbar = true;
                    settings.platform_specific.corner_preference =
                        window::settings::platform::CornerPreference::DoNotRound;
                }
                let (id, open_task) = window::open(settings);
                self.windows.insert(id, WindowKind::Overlay);
                self.overlay_window = Some((id, OverlayState::new(session, logical_sz)));
                let snap_bounds = window::run(id, move |w| {
                    if let Some(hwnd) = hwnd_from_window(w) {
                        set_window_physical_bounds_topmost(hwnd, vx, vy, vw, vh, true);
                    }
                })
                .discard();
                Task::batch([
                    open_task.map(Message::WindowOpened),
                    snap_bounds,
                    window::gain_focus(id),
                ])
            }
            Message::OverlayReady(Err(err)) => {
                self.capture_busy = false;
                self.push_toast(err, true);
                if self.restore_main_after_overlay {
                    self.restore_main_after_overlay = false;
                    return self.open_or_focus_main_window();
                }
                Task::none()
            }
            Message::OverlayEvent(ov_msg) => {
                let outcome = self
                    .overlay_window
                    .as_mut()
                    .and_then(|(_, st)| st.update(ov_msg));
                match outcome {
                    Some(Ok(commit)) => self.handle_overlay_commit(commit),
                    Some(Err(())) => {
                        let close_ov = if let Some((ov_id, _)) = self.overlay_window.take() {
                            self.windows.remove(&ov_id);
                            window::close(ov_id)
                        } else {
                            Task::none()
                        };
                        let restore = if self.restore_main_after_overlay {
                            self.restore_main_after_overlay = false;
                            self.main_window_id
                                .map(|m| Task::batch([window::minimize(m, false), window::gain_focus(m)]))
                                .unwrap_or_else(Task::none)
                        } else {
                            Task::none()
                        };
                        Task::batch([close_ov, restore])
                    }
                    None => Task::none(),
                }
            }

            // Instant Fullscreen & Monitor Capture
            Message::CycleCaptureDelay => {
                self.settings.delay_seconds = match self.settings.delay_seconds {
                    0 => 3,
                    3 => 5,
                    _ => 0,
                };
                Task::none()
            }
            Message::CaptureFullscreen => {
                let Some(core) = self.core.clone() else {
                    return Task::none();
                };
                self.capture_busy = true;
                let settings = self.settings.clone();
                let open_st = settings.open_studio_after_capture;
                Task::perform(
                    async move {
                        if settings.delay_seconds > 0 {
                            tokio::time::sleep(Duration::from_secs(settings.delay_seconds as u64))
                                .await;
                        }
                        tokio::task::spawn_blocking(move || {
                            let session = capture_virtual_desktop("fullscreen")?;
                            let img = image::RgbaImage::from_raw(
                                session.width,
                                session.height,
                                (*session.rgba).clone(),
                            )
                            .ok_or_else(|| "Invalid RGBA buffer dimensions".to_string())?;
                            finalize_capture_snapshot(
                                &core,
                                &settings,
                                &img,
                                "screenshot",
                                None,
                                Vec::new(),
                                open_st,
                                false,
                            )
                        })
                        .await
                        .map_err(|e| e.to_string())?
                    },
                    Message::CaptureFinished,
                )
            }
            Message::CaptureMonitor(monitor_id) => {
                let Some(core) = self.core.clone() else {
                    return Task::none();
                };
                self.capture_busy = true;
                let settings = self.settings.clone();
                let open_st = settings.open_studio_after_capture;
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let (img, label) = capture_monitor_target(Some(monitor_id), false)?;
                            finalize_capture_snapshot(
                                &core,
                                &settings,
                                &img,
                                "screenshot",
                                Some(label),
                                Vec::new(),
                                open_st,
                                false,
                            )
                        })
                        .await
                        .map_err(|e| e.to_string())?
                    },
                    Message::CaptureFinished,
                )
            }
            Message::CaptureFinished(Ok(out)) | Message::ScrollCaptureFinished(Ok(out)) => {
                self.capture_busy = false;
                self.scroll_status = None;
                self.latest_preview = Some(iced_image::Handle::from_rgba(
                    out.preview_w,
                    out.preview_h,
                    out.preview_rgba,
                ));
                self.center_color = out.center_color;
                self.loupe_patch = out.loupe_patch;
                self.qr_decoded = out.qr_decoded;
                self.latest_capture = Some(out.record.clone());
                self.reload_library();

                let full_img = image::RgbaImage::from_raw(
                    out.full_w,
                    out.full_h,
                    (*out.full_rgba).clone(),
                );

                let mut tasks = Vec::new();
                if out.open_studio {
                    if let Some(ref img) = full_img {
                        self.studio.load_image(
                            out.record.clone(),
                            img.clone(),
                            out.pending_studio_items,
                        );
                        self.active_tab = StudioTab::AnnotationStudio;
                        tasks.push(self.open_or_focus_main_window());
                    }
                }
                if out.open_pin {
                    if let Some(img) = full_img {
                        tasks.push(self.spawn_pin_window(out.record.clone(), img));
                    }
                }

                self.push_toast(
                    if self.is_vi {
                        format!("Đã chụp & lưu: {}", out.record.title)
                    } else {
                        format!("Captured & saved: {}", out.record.title)
                    },
                    false,
                );
                Task::batch(tasks)
            }
            Message::CaptureFinished(Err(err)) | Message::ScrollCaptureFinished(Err(err)) => {
                self.capture_busy = false;
                self.scroll_status = None;
                self.push_toast(err, true);
                Task::none()
            }

            Message::CopyColorHex(hex) => {
                let _ = clipboard::copy_text_to_clipboard(&hex);
                self.push_toast(format!("Copied {hex}"), false);
                Task::none()
            }
            Message::CopyText(txt) => {
                let _ = clipboard::copy_text_to_clipboard(&txt);
                self.push_toast(
                    if self.is_vi {
                        format!("Đã sao chép ({} ký tự).", txt.chars().count())
                    } else {
                        format!("Copied text ({} chars).", txt.chars().count())
                    },
                    false,
                );
                Task::none()
            }
            Message::CopyLatestImage => {
                if let Some(ref rec) = self.latest_capture {
                    match clipboard::copy_image_file_to_clipboard(&rec.file_path) {
                        Ok(()) => self.push_toast(
                            if self.is_vi {
                                "Đã sao chép ảnh vào Clipboard."
                            } else {
                                "Copied image to clipboard."
                            },
                            false,
                        ),
                        Err(e) => self.push_toast(e, true),
                    }
                }
                Task::none()
            }
            Message::CopyCaptureImage(path) => {
                match clipboard::copy_image_file_to_clipboard(&path) {
                    Ok(()) => self.push_toast(
                        if self.is_vi {
                            "Đã sao chép ảnh vào Clipboard."
                        } else {
                            "Copied image to clipboard."
                        },
                        false,
                    ),
                    Err(e) => self.push_toast(e, true),
                }
                Task::none()
            }
            Message::OpenLatestInStudio => {
                if let Some(rec) = self
                    .latest_capture
                    .clone()
                    .or_else(|| self.library_items.first().cloned())
                {
                    return self.update(Message::OpenCaptureInStudio(rec));
                }
                Task::none()
            }

            // Floating PinWindow management
            Message::PinLatestCapture => {
                let target = self
                    .latest_capture
                    .clone()
                    .or_else(|| {
                        self.library_items
                            .iter()
                            .find(|r| r.kind == "screenshot" || r.kind == "scroll")
                            .cloned()
                    });
                if let Some(rec) = target {
                    return self.update(Message::PinCaptureRecord(rec));
                }
                self.push_toast(
                    if self.is_vi {
                        "Chưa có ảnh chụp nào để ghim."
                    } else {
                        "No screenshot available to pin."
                    },
                    true,
                );
                Task::none()
            }
            Message::PinCaptureRecord(rec) => {
                if rec.kind == "recording" || rec.kind == "gif" {
                    self.push_toast(
                        if self.is_vi {
                            "Không thể ghim tệp video."
                        } else {
                            "Cannot pin video recordings."
                        },
                        true,
                    );
                    return Task::none();
                }
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let img = image::open(&rec.file_path)
                                .map_err(|e| format!("Cannot open image: {e}"))?
                                .to_rgba8();
                            Ok((rec, img))
                        })
                        .await
                        .map_err(|e| e.to_string())?
                    },
                    Message::PinLoaded,
                )
            }
            Message::PinLoaded(Ok((rec, img))) => self.spawn_pin_window(rec, img),
            Message::PinLoaded(Err(err)) => {
                self.push_toast(err, true);
                Task::none()
            }
            Message::PinEvent(pin_id, pmsg) => match pmsg {
                PinMsg::Drag => window::drag(pin_id),
                PinMsg::ZoomDelta(dy) => {
                    if let Some(pin) = self.pin_windows.get_mut(&pin_id) {
                        let next_sz = pin.adjust_zoom(dy);
                        return window::resize(pin_id, next_sz);
                    }
                    Task::none()
                }
                PinMsg::OpacityDelta(delta) => {
                    if let Some(pin) = self.pin_windows.get_mut(&pin_id) {
                        let op = pin.adjust_opacity(delta);
                        return window::run(pin_id, move |w| {
                            if let Some(hwnd) = hwnd_from_window(w) {
                                set_window_opacity(hwnd, op);
                            }
                        })
                        .discard();
                    }
                    Task::none()
                }
                PinMsg::CopyImage => {
                    if let Some(pin) = self.pin_windows.get_mut(&pin_id) {
                        if clipboard::copy_image_file_to_clipboard(&pin.record.file_path).is_ok() {
                            pin.set_badge(if self.is_vi { "Đã copy ảnh" } else { "Copied image" });
                        }
                    }
                    Task::none()
                }
                PinMsg::RunOcr => {
                    let Some(core) = self.core.clone() else {
                        return Task::none();
                    };
                    let Some(pin) = self.pin_windows.get_mut(&pin_id) else {
                        return Task::none();
                    };
                    pin.ocr_busy = true;
                    pin.set_badge("OCR...");
                    let path = pin.record.file_path.clone();
                    let ocr_cfg = self.settings.ocr.clone();
                    Task::perform(
                        async move {
                            tokio::task::spawn_blocking(move || {
                                let img = image::open(&path)
                                    .map_err(|e| format!("Failed opening image: {e}"))?
                                    .to_rgba8();
                                let mut mgr = core.ocr.lock().map_err(|e| e.to_string())?;
                                mgr.recognize_with_language(
                                    &core.models_dir,
                                    &img,
                                    &ocr_cfg.engine,
                                    &ocr_cfg.language,
                                    ocr_cfg.preserve_code_indent,
                                )
                            })
                            .await
                            .map_err(|e| e.to_string())?
                        },
                        move |res| Message::PinOcrFinished(pin_id, res),
                    )
                }
                PinMsg::Close => {
                    self.pin_windows.remove(&pin_id);
                    self.windows.remove(&pin_id);
                    window::close(pin_id)
                }
            },
            Message::PinOcrFinished(pin_id, Ok(res)) => {
                if let Some(pin) = self.pin_windows.get_mut(&pin_id) {
                    pin.ocr_busy = false;
                    if res.full_text.trim().is_empty() {
                        pin.set_badge(if self.is_vi {
                            "Không tìm thấy chữ"
                        } else {
                            "No text found"
                        });
                    } else {
                        let _ = clipboard::copy_text_to_clipboard(&res.full_text);
                        pin.set_badge(format!("OCR: {} chars copied", res.full_text.chars().count()));
                    }
                }
                Task::none()
            }
            Message::PinOcrFinished(pin_id, Err(err)) => {
                if let Some(pin) = self.pin_windows.get_mut(&pin_id) {
                    pin.ocr_busy = false;
                    pin.set_badge(format!("OCR err: {err}"));
                }
                Task::none()
            }

            // Quick Recorder + Floating Recorder HUD + Input HUD (`InputHookController`)
            Message::ToggleQuickRecord => {
                let Some(core) = self.core.clone() else {
                    return Task::none();
                };
                let is_active = core.recorder.lock().map(|r| r.is_active()).unwrap_or(false);
                if is_active {
                    let sink = self.sink.clone();
                    return Task::perform(
                        async move {
                            tokio::task::spawn_blocking(move || {
                                let rec = core
                                    .recorder
                                    .lock()
                                    .map_err(|e| e.to_string())?
                                    .stop(&sink)?;
                                if let Ok(db) = core.db.lock() {
                                    let _ = db.insert_capture(&rec);
                                }
                                Ok(rec)
                            })
                            .await
                            .map_err(|e| e.to_string())?
                        },
                        Message::QuickRecordStopped,
                    );
                }
                // Start recording primary monitor immediately (or user can choose region from Overlay)
                let (vx, vy, vw, vh) = get_virtual_desktop_bounds();
                let (rx, ry, rw, rh) = self
                    .monitors
                    .iter()
                    .find(|m| m.is_primary)
                    .or_else(|| self.monitors.first())
                    .map(|m| (m.x, m.y, m.width, m.height))
                    .unwrap_or((vx, vy, vw.max(640) as u32, vh.max(480) as u32));
                self.update(Message::StartRegionRecording {
                    x: rx,
                    y: ry,
                    width: rw,
                    height: rh,
                })
            }
            Message::StartRegionRecording {
                x,
                y,
                width,
                height,
            } => {
                let Some(core) = self.core.clone() else {
                    return Task::none();
                };
                let sink = self.sink.clone();
                let settings = self.settings.clone();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let mut rec = core.recorder.lock().map_err(|e| e.to_string())?;
                            rec.start(
                                &sink,
                                x,
                                y,
                                width,
                                height,
                                &settings,
                                &core.data_dir,
                                core.current_save_dir(),
                                core.thumbs_dir.clone(),
                            )
                        })
                        .await
                        .map_err(|e| e.to_string())?
                    },
                    Message::QuickRecordStarted,
                )
            }
            Message::QuickRecordStarted(Ok(st)) => {
                self.recorder_state = st;
                if let Some(shared) = shared_platform() {
                    shared.set_recording(true);
                }
                let mut tasks = vec![self.open_recorder_hud_window()];
                if self.settings.recorder.show_click_effects
                    || self.settings.recorder.show_keystrokes
                {
                    tasks.push(self.set_input_hud_active(true));
                }
                Task::batch(tasks)
            }
            Message::QuickRecordStarted(Err(err)) => {
                self.push_toast(err, true);
                Task::none()
            }
            Message::QuickRecordStopped(Ok(rec)) => {
                self.recorder_state = RecordingStatePayload::default();
                if let Some(shared) = shared_platform() {
                    shared.set_recording(false);
                }
                let mut tasks = Vec::new();
                if let Some(hud_id) = self.recorder_hud_id.take() {
                    self.windows.remove(&hud_id);
                    tasks.push(window::close(hud_id));
                }
                if self.input_hud_enabled {
                    tasks.push(self.set_input_hud_active(false));
                }
                self.reload_library();
                self.push_toast(
                    if self.is_vi {
                        format!("Đã lưu video: {}", rec.title)
                    } else {
                        format!("Saved recording: {}", rec.title)
                    },
                    false,
                );
                Task::batch(tasks)
            }
            Message::QuickRecordStopped(Err(err)) => {
                self.push_toast(err, true);
                Task::none()
            }
            Message::RecorderHudEvent(hmsg) => match hmsg {
                RecorderHudMsg::Drag => self
                    .recorder_hud_id
                    .map(window::drag)
                    .unwrap_or_else(Task::none),
                RecorderHudMsg::TogglePause => {
                    if let Some(core) = &self.core {
                        if let Ok(mut rec) = core.recorder.lock() {
                            let res = if self.recorder_state.status == "paused" {
                                rec.resume(&self.sink)
                            } else {
                                rec.pause(&self.sink)
                            };
                            if let Ok(st) = res {
                                self.recorder_state = st;
                            }
                        }
                    }
                    Task::none()
                }
                RecorderHudMsg::ToggleMicMute => {
                    if let Some(core) = &self.core {
                        if let Ok(mut rec) = core.recorder.lock() {
                            if let Ok(st) = rec.set_mute(
                                &self.sink,
                                Some(!self.recorder_state.mic_muted),
                                None,
                            ) {
                                self.recorder_state = st;
                            }
                        }
                    }
                    Task::none()
                }
                RecorderHudMsg::ToggleSystemMute => {
                    if let Some(core) = &self.core {
                        if let Ok(mut rec) = core.recorder.lock() {
                            if let Ok(st) = rec.set_mute(
                                &self.sink,
                                None,
                                Some(!self.recorder_state.system_muted),
                            ) {
                                self.recorder_state = st;
                            }
                        }
                    }
                    Task::none()
                }
                RecorderHudMsg::ToggleInputHud => self.set_input_hud_active(!self.input_hud_enabled),
                RecorderHudMsg::Stop => self.update(Message::ToggleQuickRecord),
            },
            Message::ToggleInputHud => self.set_input_hud_active(!self.input_hud_enabled),
            Message::ToggleClickRipplesPref => {
                self.settings.recorder.show_click_effects =
                    !self.settings.recorder.show_click_effects;
                if self.input_hud_enabled {
                    return self.set_input_hud_active(true);
                }
                Task::none()
            }
            Message::ToggleKeystrokesPref => {
                self.settings.recorder.show_keystrokes = !self.settings.recorder.show_keystrokes;
                if self.input_hud_enabled {
                    return self.set_input_hud_active(true);
                }
                Task::none()
            }
            Message::ToggleHideHudPref => {
                self.settings.recorder.hide_hud_from_capture =
                    !self.settings.recorder.hide_hud_from_capture;
                Task::none()
            }
            Message::TickLiveAnim => {
                self.input_hud_state.prune();
                Task::none()
            }
            Message::TickRecorderClock => {
                if let Some(core) = &self.core {
                    if let Ok(rec) = core.recorder.lock() {
                        self.recorder_state = rec.snapshot_state();
                    }
                }
                Task::none()
            }

            // Annotation Studio
            Message::StudioEvent(smsg) => match smsg {
                StudioMsg::SaveAnnotated => {
                    let Some(core) = self.core.clone() else {
                        return Task::none();
                    };
                    let Some(final_img) = self.studio.render_final_rgba() else {
                        return Task::none();
                    };
                    let settings = self.settings.clone();
                    Task::perform(
                        async move {
                            tokio::task::spawn_blocking(move || {
                                finalize_capture_snapshot(
                                    &core,
                                    &settings,
                                    &final_img,
                                    "screenshot",
                                    Some("MinCapture Studio".into()),
                                    Vec::new(),
                                    false,
                                    false,
                                )
                            })
                            .await
                            .map_err(|e| e.to_string())?
                        },
                        Message::StudioSaved,
                    )
                }
                StudioMsg::CopyAnnotated => {
                    if let Some(img) = self.studio.render_final_rgba() {
                        match clipboard::copy_rgba_to_clipboard(
                            img.width() as usize,
                            img.height() as usize,
                            img.as_raw(),
                        ) {
                            Ok(()) => self.push_toast(
                                if self.is_vi {
                                    "Đã sao chép ảnh chú thích vào Clipboard!"
                                } else {
                                    "Copied annotated image to clipboard!"
                                },
                                false,
                            ),
                            Err(e) => self.push_toast(e, true),
                        }
                    }
                    Task::none()
                }
                StudioMsg::PinAnnotated => {
                    let Some(core) = self.core.clone() else {
                        return Task::none();
                    };
                    let Some(final_img) = self.studio.render_final_rgba() else {
                        return Task::none();
                    };
                    let settings = self.settings.clone();
                    Task::perform(
                        async move {
                            tokio::task::spawn_blocking(move || {
                                finalize_capture_snapshot(
                                    &core,
                                    &settings,
                                    &final_img,
                                    "screenshot",
                                    Some("MinCapture Studio".into()),
                                    Vec::new(),
                                    false,
                                    true,
                                )
                            })
                            .await
                            .map_err(|e| e.to_string())?
                        },
                        Message::CaptureFinished,
                    )
                }
                StudioMsg::RunOcrOnStudio => {
                    let Some(core) = self.core.clone() else {
                        return Task::none();
                    };
                    let Some(img) = self.studio.render_final_rgba() else {
                        return Task::none();
                    };
                    self.ocr_busy = true;
                    self.active_tab = StudioTab::OcrLab;
                    let ocr_cfg = self.settings.ocr.clone();
                    Task::perform(
                        async move {
                            tokio::task::spawn_blocking(move || {
                                let mut mgr = core.ocr.lock().map_err(|e| e.to_string())?;
                                mgr.recognize_with_language(
                                    &core.models_dir,
                                    &img,
                                    &ocr_cfg.engine,
                                    &ocr_cfg.language,
                                    ocr_cfg.preserve_code_indent,
                                )
                            })
                            .await
                            .map_err(|e| e.to_string())?
                        },
                        Message::OcrFinished,
                    )
                }
                other => {
                    self.studio.update(other);
                    Task::none()
                }
            },
            Message::StudioSaved(Ok(out)) => {
                self.latest_capture = Some(out.record.clone());
                self.latest_preview = Some(iced_image::Handle::from_rgba(
                    out.preview_w,
                    out.preview_h,
                    out.preview_rgba,
                ));
                self.reload_library();
                self.push_toast(
                    if self.is_vi {
                        format!("Đã xuất ảnh chú thích: {}", out.record.title)
                    } else {
                        format!("Saved annotated capture: {}", out.record.title)
                    },
                    false,
                );
                Task::none()
            }
            Message::StudioSaved(Err(err)) => {
                self.push_toast(err, true);
                Task::none()
            }

            // OCR Lab & PP-OCRv5 Auto-Downloader
            Message::RunOcrOnLatest => {
                let target_rec = self
                    .latest_capture
                    .clone()
                    .or_else(|| {
                        self.library_items
                            .iter()
                            .find(|r| r.kind == "screenshot" || r.kind == "scroll")
                            .cloned()
                    });
                let Some(rec) = target_rec else {
                    self.push_toast(
                        if self.is_vi {
                            "Chưa có ảnh chụp nào để chạy OCR."
                        } else {
                            "No capture available for OCR."
                        },
                        true,
                    );
                    return Task::none();
                };
                self.update(Message::RunOcrOnRecord(rec))
            }
            Message::RunOcrOnRecord(rec) => {
                let Some(core) = self.core.clone() else {
                    return Task::none();
                };
                self.ocr_busy = true;
                self.active_tab = StudioTab::OcrLab;
                let ocr_cfg = self.settings.ocr.clone();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let dyn_img = image::open(&rec.file_path)
                                .map_err(|e| format!("Failed opening capture: {e}"))?;
                            let rgba = dyn_img.to_rgba8();
                            let res = {
                                let mut mgr = core.ocr.lock().map_err(|e| e.to_string())?;
                                mgr.recognize_with_language(
                                    &core.models_dir,
                                    &rgba,
                                    &ocr_cfg.engine,
                                    &ocr_cfg.language,
                                    ocr_cfg.preserve_code_indent,
                                )?
                            };
                            let blocks_json = serde_json::to_string(&res.blocks).ok();
                            if let Ok(db) = core.db.lock() {
                                let _ = db.update_ocr(
                                    &rec.id,
                                    &res.full_text,
                                    blocks_json.as_deref(),
                                );
                            }
                            Ok(res)
                        })
                        .await
                        .map_err(|e| e.to_string())?
                    },
                    Message::OcrFinished,
                )
            }
            Message::OcrFinished(Ok(res)) => {
                self.ocr_busy = false;
                if self.settings.ocr.auto_copy && !res.full_text.trim().is_empty() {
                    let _ = clipboard::copy_text_to_clipboard(&res.full_text);
                }
                self.last_ocr = Some(res);
                self.reload_library();
                Task::none()
            }
            Message::OcrFinished(Err(err)) => {
                self.ocr_busy = false;
                self.push_toast(err, true);
                Task::none()
            }
            Message::RefreshOcrStatus => {
                if let Some(core) = &self.core {
                    self.ocr_status = Some(inspect_model_status(&core.models_dir));
                }
                Task::none()
            }
            Message::DownloadOcrModels => {
                let Some(core) = self.core.clone() else {
                    return Task::none();
                };
                if self.ocr_downloading {
                    return Task::none();
                }
                self.ocr_downloading = true;
                self.push_toast(
                    if self.is_vi {
                        "Đang tải PP-OCRv5 ONNX (~12.9 MB, xác thực SHA-256)..."
                    } else {
                        "Downloading PP-OCRv5 ONNX models (~12.9 MB, SHA-256 verified)..."
                    },
                    false,
                );
                Task::perform(
                    async move { download_default_models(&core.models_dir).await },
                    Message::OcrModelsDownloaded,
                )
            }
            Message::OcrModelsDownloaded(Ok(status)) => {
                self.ocr_downloading = false;
                self.ocr_status = Some(status);
                self.push_toast(
                    if self.is_vi {
                        "Đã tải & xác thực SHA-256 thành công PP-OCRv5 ONNX!"
                    } else {
                        "PP-OCRv5 ONNX models downloaded & SHA-256 verified!"
                    },
                    false,
                );
                self.spawn_refresh_system_report()
            }
            Message::OcrModelsDownloaded(Err(err)) => {
                self.ocr_downloading = false;
                self.push_toast(err, true);
                Task::none()
            }
            Message::ImportOcrModels => {
                let Some(core) = self.core.clone() else {
                    return Task::none();
                };
                Task::perform(
                    async move {
                        let det = rfd::AsyncFileDialog::new()
                            .set_title("Select PP-OCRv5 Detection Model (.onnx)")
                            .add_filter("ONNX", &["onnx"])
                            .pick_file()
                            .await
                            .ok_or_else(|| "Import cancelled".to_string())?;
                        let rec = rfd::AsyncFileDialog::new()
                            .set_title("Select PP-OCRv5 Recognition Model (.onnx)")
                            .add_filter("ONNX", &["onnx"])
                            .pick_file()
                            .await
                            .ok_or_else(|| "Import cancelled".to_string())?;
                        let dict = rfd::AsyncFileDialog::new()
                            .set_title("Select Character Dictionary (.txt / .yml)")
                            .add_filter("Dict", &["txt", "yml", "yaml"])
                            .pick_file()
                            .await
                            .ok_or_else(|| "Import cancelled".to_string())?;
                        let det_p = det.path().to_path_buf();
                        let rec_p = rec.path().to_path_buf();
                        let dict_p = dict.path().to_path_buf();
                        tokio::task::spawn_blocking(move || {
                            import_local_models(&core.models_dir, &det_p, &rec_p, &dict_p)
                        })
                        .await
                        .map_err(|e| e.to_string())?
                    },
                    Message::OcrModelsDownloaded,
                )
            }
            Message::CycleOcrEngine => {
                self.settings.ocr.engine = match self.settings.ocr.engine.as_str() {
                    "ppocr-onnx" => "winrt".into(),
                    "winrt" => "auto".into(),
                    _ => "ppocr-onnx".into(),
                };
                Task::none()
            }
            Message::CycleOcrLanguage => {
                self.settings.ocr.language = match self.settings.ocr.language.as_str() {
                    "vi-en" => "en".into(),
                    "en" => "cjk-en".into(),
                    _ => "vi-en".into(),
                };
                Task::none()
            }
            Message::ToggleOcrAutoCopy => {
                self.settings.ocr.auto_copy = !self.settings.ocr.auto_copy;
                Task::none()
            }
            Message::ToggleOcrPreserveIndent => {
                self.settings.ocr.preserve_code_indent = !self.settings.ocr.preserve_code_indent;
                Task::none()
            }

            // Broadcast Studio Live Preview Tick (`latest_raw_frame`)
            Message::BroadcastTick => {
                if let Some(core) = &self.core {
                    if let Some((seq, w, h, pixels)) = core.broadcast.latest_raw_frame(false) {
                        if seq != self.broadcast_ui.program_seq && w > 0 && h > 0 {
                            self.broadcast_ui.program_seq = seq;
                            self.broadcast_ui.program_frame =
                                Some(iced_image::Handle::from_rgba(w, h, (*pixels).clone()));
                        }
                    }
                    if self.broadcast_project.studio_mode {
                        if let Some((seq, w, h, pixels)) = core.broadcast.latest_raw_frame(true) {
                            if seq != self.broadcast_ui.preview_seq && w > 0 && h > 0 {
                                self.broadcast_ui.preview_seq = seq;
                                self.broadcast_ui.preview_frame =
                                    Some(iced_image::Handle::from_rgba(w, h, (*pixels).clone()));
                            }
                        }
                    }
                }
                Task::none()
            }

            // Broadcast Studio Actions & Editor
            Message::BroadcastEvent(bmsg) => self.handle_broadcast_msg(bmsg),
            Message::BroadcastDevicesLoaded(inv) => {
                self.broadcast_ui.devices = Some(inv);
                Task::none()
            }
            Message::BroadcastFilePicked(is_media, Some(path)) => {
                if self
                    .broadcast_ui
                    .add_file_source(&mut self.broadcast_project, is_media, path)
                {
                    self.push_broadcast_project();
                }
                Task::none()
            }
            Message::BroadcastFilePicked(_, None) => Task::none(),
            Message::BroadcastActionDone(Ok(st)) => {
                self.broadcast_status = st;
                Task::none()
            }
            Message::BroadcastActionDone(Err(err)) => {
                self.push_toast(err, true);
                Task::none()
            }
            Message::BroadcastRecordSaved(Ok(rec)) => {
                if let Some(core) = &self.core {
                    self.broadcast_status =
                        core.broadcast.snapshot_status(&core.current_save_dir());
                }
                self.reload_library();
                self.push_toast(format!("Saved Broadcast clip: {}", rec.title), false);
                Task::none()
            }
            Message::BroadcastRecordSaved(Err(err)) => {
                self.push_toast(err, true);
                Task::none()
            }
            Message::VcamDriverResult(Ok(st)) => {
                let ok_msg = if st.registered {
                    "MinCapture Virtual Camera 64-bit registered!"
                } else {
                    "MinCapture Virtual Camera unregistered."
                };
                self.broadcast_ui.vcam_driver = Some(st);
                self.push_toast(ok_msg, false);
                self.spawn_refresh_system_report()
            }
            Message::VcamDriverResult(Err(err)) => {
                self.push_toast(err, true);
                Task::none()
            }

            // Library FTS5 & Video Trimmer
            Message::SearchLibraryChanged(q) => {
                self.library_search = q;
                self.reload_library();
                Task::none()
            }
            Message::FilterKind(kind) => {
                self.library_kind_filter = kind;
                self.reload_library();
                Task::none()
            }
            Message::ToggleFavoritesFilter => {
                self.favorites_only = !self.favorites_only;
                self.reload_library();
                Task::none()
            }
            Message::ToggleCaptureFavorite(id, curr) => {
                if let Some(core) = &self.core {
                    if let Ok(db) = core.db.lock() {
                        let _ = db.update_meta(&id, None, None, Some(!curr));
                    }
                }
                self.reload_library();
                Task::none()
            }
            Message::OpenCaptureInStudio(rec) => {
                if rec.kind == "recording" || rec.kind == "gif" {
                    return self.update(Message::OpenTrimmer(rec));
                }
                match image::open(&rec.file_path) {
                    Ok(dyn_img) => {
                        self.studio
                            .load_image(rec.clone(), dyn_img.to_rgba8(), Vec::new());
                        self.active_tab = StudioTab::AnnotationStudio;
                    }
                    Err(e) => self.push_toast(format!("Cannot open image: {e}"), true),
                }
                Task::none()
            }
            Message::RevealInExplorer(path) => {
                open_path_in_explorer(&path);
                Task::none()
            }
            Message::OpenExternalFile(path) => {
                open_file_default(&path);
                Task::none()
            }
            Message::DeleteCapture(id) => {
                if let Some(core) = &self.core {
                    if let Ok(db) = core.db.lock() {
                        if let Ok(Some(removed)) = db.delete_capture(&id) {
                            let _ = std::fs::remove_file(&removed.file_path);
                            if let Some(tp) = removed.thumb_path {
                                let _ = std::fs::remove_file(tp);
                            }
                        }
                    }
                }
                self.reload_library();
                Task::none()
            }
            Message::RefreshLibrary => {
                self.reload_library();
                Task::none()
            }
            Message::OpenTrimmer(rec) => {
                let end_s = rec
                    .duration_ms
                    .map(|ms| format!("{:.1}", (ms as f64 / 1000.0).max(1.0)))
                    .unwrap_or_else(|| "10.0".into());
                self.trimmer = Some(TrimmerState {
                    record: rec,
                    start_sec: "0.0".into(),
                    end_sec: end_s,
                    format: "mp4".into(),
                    gif_fps: 15,
                    gif_width: 960,
                    exporting: false,
                    progress_pct: 0.0,
                });
                Task::none()
            }
            Message::CloseTrimmer => {
                self.trimmer = None;
                Task::none()
            }
            Message::TrimmerStartChanged(s) => {
                if let Some(ref mut tr) = self.trimmer {
                    tr.start_sec = s;
                }
                Task::none()
            }
            Message::TrimmerEndChanged(s) => {
                if let Some(ref mut tr) = self.trimmer {
                    tr.end_sec = s;
                }
                Task::none()
            }
            Message::TrimmerCycleFormat => {
                if let Some(ref mut tr) = self.trimmer {
                    tr.format = match tr.format.as_str() {
                        "mp4" => "gif",
                        "gif" => "webp",
                        _ => "mp4",
                    }
                    .into();
                }
                Task::none()
            }
            Message::TrimmerCycleGifFps => {
                if let Some(ref mut tr) = self.trimmer {
                    tr.gif_fps = match tr.gif_fps {
                        10 => 15,
                        15 => 24,
                        24 => 30,
                        _ => 10,
                    };
                }
                Task::none()
            }
            Message::TrimmerCycleGifWidth => {
                if let Some(ref mut tr) = self.trimmer {
                    tr.gif_width = match tr.gif_width {
                        640 => 960,
                        960 => 1280,
                        1280 => 1920,
                        _ => 640,
                    };
                }
                Task::none()
            }
            Message::StartTrimExport => {
                let Some(core) = self.core.clone() else {
                    return Task::none();
                };
                let Some(ref mut tr) = self.trimmer else {
                    return Task::none();
                };
                let start = tr.start_sec.trim().parse::<f64>().unwrap_or(0.0);
                let end = tr.end_sec.trim().parse::<f64>().unwrap_or(5.0);
                tr.exporting = true;
                tr.progress_pct = 2.0;
                let rec = tr.record.clone();
                let fmt = tr.format.clone();
                let fps = tr.gif_fps;
                let max_w = tr.gif_width;
                let sink = self.sink.clone();
                let tmpl = self.settings.file_name_template.clone();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let out = export_trimmed_media_with_id(
                                &sink,
                                &core.export_cancel,
                                &rec.id,
                                Path::new(&rec.file_path),
                                rec.width,
                                rec.height,
                                &core.current_save_dir(),
                                &core.thumbs_dir,
                                &tmpl,
                                start,
                                end,
                                &fmt,
                                fps,
                                max_w,
                            )?;
                            if let Ok(db) = core.db.lock() {
                                let _ = db.insert_capture(&out);
                            }
                            Ok(out)
                        })
                        .await
                        .map_err(|e| e.to_string())?
                    },
                    Message::TrimExportFinished,
                )
            }
            Message::CancelTrimExport => {
                if let Some(core) = &self.core {
                    core.export_cancel.store(true, Ordering::SeqCst);
                }
                Task::none()
            }
            Message::TrimExportFinished(Ok(rec)) => {
                if let Some(ref mut tr) = self.trimmer {
                    tr.exporting = false;
                    tr.progress_pct = 100.0;
                }
                self.reload_library();
                self.push_toast(format!("Exported clip: {}", rec.title), false);
                Task::none()
            }
            Message::TrimExportFinished(Err(err)) => {
                if let Some(ref mut tr) = self.trimmer {
                    tr.exporting = false;
                }
                self.push_toast(err, true);
                Task::none()
            }

            // Settings, FFmpeg Auto-Download & Ed25519 Auto-Updater
            Message::PickSaveDir => Task::perform(
                async {
                    rfd::AsyncFileDialog::new()
                        .pick_folder()
                        .await
                        .map(|h| h.path().to_string_lossy().into_owned())
                },
                Message::SaveDirPicked,
            ),
            Message::SaveDirPicked(Some(dir)) => {
                self.settings.save_dir = dir;
                Task::none()
            }
            Message::SaveDirPicked(None) => Task::none(),
            Message::CycleImageFormat => {
                self.settings.image_format = match self.settings.image_format.as_str() {
                    "png" => "webp".into(),
                    "webp" => "jpg".into(),
                    _ => "png".into(),
                };
                Task::none()
            }
            Message::ToggleAutoCopy => {
                self.settings.auto_copy_screenshot = !self.settings.auto_copy_screenshot;
                Task::none()
            }
            Message::ToggleOpenStudioAfterCapture => {
                self.settings.open_studio_after_capture = !self.settings.open_studio_after_capture;
                Task::none()
            }
            Message::ToggleOcrAutoIndex => {
                self.settings.ocr.auto_index_captures = !self.settings.ocr.auto_index_captures;
                Task::none()
            }
            Message::ToggleMinimizeToTray => {
                self.settings.minimize_to_tray = !self.settings.minimize_to_tray;
                Task::none()
            }
            Message::ToggleLaunchAtStartup => {
                let next = !self.settings.launch_at_startup;
                match set_startup_registry(next) {
                    Ok(()) => self.settings.launch_at_startup = next,
                    Err(e) => self.push_toast(e, true),
                }
                Task::none()
            }
            Message::UpdateHotkeyField(field, val) => {
                match field.as_str() {
                    "region" => self.settings.hotkeys.capture_region = val,
                    "fullscreen" => self.settings.hotkeys.capture_fullscreen = val,
                    "ocr" => self.settings.hotkeys.capture_ocr = val,
                    "scroll" => self.settings.hotkeys.capture_scroll = val,
                    "color" => self.settings.hotkeys.capture_color = val,
                    "record" => self.settings.hotkeys.record_toggle = val,
                    "pin" => self.settings.hotkeys.pin_last = val,
                    _ => {}
                }
                Task::none()
            }
            Message::ApplyHotkeysNow => {
                register_global_hotkeys(&self.settings.hotkeys, Some(&self.broadcast_project));
                self.push_toast(
                    if self.is_vi {
                        "Đã áp dụng lại phím tắt toàn cục Win32!"
                    } else {
                        "Re-registered Win32 global hotkeys!"
                    },
                    false,
                );
                Task::none()
            }
            Message::SaveSettings => {
                if let Some(core) = &self.core {
                    if let Ok(mut guard) = core.settings.write() {
                        *guard = self.settings.clone();
                    }
                    register_global_hotkeys(&self.settings.hotkeys, Some(&self.broadcast_project));
                    match self.settings.save(&core.settings_path()) {
                        Ok(()) => self.push_toast(
                            if self.is_vi {
                                "Đã lưu cấu hình MinCapture & đồng bộ phím tắt toàn cục."
                            } else {
                                "Saved MinCapture settings & synced global hotkeys."
                            },
                            false,
                        ),
                        Err(err) => self.push_toast(err, true),
                    }
                }
                Task::none()
            }
            Message::RefreshSystemReport => self.spawn_refresh_system_report(),
            Message::SystemReportLoaded(rep) => {
                self.sys_report = Some(rep);
                Task::none()
            }
            Message::DownloadFfmpeg => {
                let Some(core) = self.core.clone() else {
                    return Task::none();
                };
                if self.ffmpeg_busy {
                    return Task::none();
                }
                self.ffmpeg_busy = true;
                self.ffmpeg_progress = Some(ComponentProgressEvent {
                    component: "ffmpeg".into(),
                    stage: "downloading".into(),
                    percent: 2.0,
                    message: "Starting FFmpeg 7.1.1 pinned download...".into(),
                });
                let sink = self.sink.clone();
                Task::perform(
                    async move {
                        download_and_install_ffmpeg(&sink, &core.data_dir)
                            .await
                            .map(|p| p.to_string_lossy().to_string())
                    },
                    Message::FfmpegDownloadDone,
                )
            }
            Message::FfmpegDownloadDone(Ok(path)) => {
                self.ffmpeg_busy = false;
                self.push_toast(
                    if self.is_vi {
                        format!("Đã cài đặt & xác thực FFmpeg 7.1.1: {path}")
                    } else {
                        format!("Installed & verified FFmpeg 7.1.1: {path}")
                    },
                    false,
                );
                self.spawn_refresh_system_report()
            }
            Message::FfmpegDownloadDone(Err(err)) => {
                self.ffmpeg_busy = false;
                self.push_toast(err, true);
                Task::none()
            }
            Message::ImportFfmpegExe => {
                let Some(core) = self.core.clone() else {
                    return Task::none();
                };
                Task::perform(
                    async move {
                        let picked = rfd::AsyncFileDialog::new()
                            .set_title("Select ffmpeg.exe")
                            .add_filter("FFmpeg", &["exe"])
                            .pick_file()
                            .await
                            .ok_or_else(|| "Import cancelled".to_string())?;
                        let path = picked.path().to_path_buf();
                        tokio::task::spawn_blocking(move || {
                            import_ffmpeg_from_file(&core.data_dir, &path)
                                .map(|p| p.to_string_lossy().to_string())
                        })
                        .await
                        .map_err(|e| e.to_string())?
                    },
                    Message::FfmpegDownloadDone,
                )
            }
            Message::CheckForUpdates => {
                let Some(core) = self.core.clone() else {
                    return Task::none();
                };
                self.update_busy = true;
                Task::perform(
                    async move { check_for_native_updates(&core, true).await },
                    Message::UpdateCheckDone,
                )
            }
            Message::UpdateCheckDone(Ok(res)) => {
                self.update_busy = false;
                let msg = if res.available {
                    format!(
                        "Update v{} available (current v{})",
                        res.latest_version.as_deref().unwrap_or("?"),
                        res.current_version
                    )
                } else {
                    format!("MinCapture v{} is up to date!", res.current_version)
                };
                self.update_check = Some(res);
                self.push_toast(msg, false);
                Task::none()
            }
            Message::UpdateCheckDone(Err(err)) => {
                self.update_busy = false;
                self.push_toast(err, true);
                Task::none()
            }
            Message::SilentUpdateCheckDone(Ok(res)) => {
                if res.available {
                    let ver = res.latest_version.as_deref().unwrap_or("?");
                    let msg = if self.is_vi {
                        format!("Có bản cập nhật mới v{ver} — mở Cài đặt để nâng cấp (Ed25519)")
                    } else {
                        format!("Update v{ver} available — open Settings to install (Ed25519)")
                    };
                    self.update_check = Some(res);
                    self.push_toast(msg, false);
                }
                Task::none()
            }
            Message::SilentUpdateCheckDone(Err(_)) => Task::none(),
            Message::InstallNativeUpdate => {
                let Some(core) = self.core.clone() else {
                    return Task::none();
                };
                self.update_busy = true;
                let sink = self.sink.clone();
                Task::perform(
                    async move { download_and_install_native_update(&core, &sink).await },
                    Message::UpdateInstallDone,
                )
            }
            Message::UpdateInstallDone(Ok(launched)) => {
                self.update_busy = false;
                if launched {
                    return self.close_all_and_exit();
                }
                Task::none()
            }
            Message::UpdateInstallDone(Err(err)) => {
                self.update_busy = false;
                self.push_toast(err, true);
                Task::none()
            }

            Message::DismissToast => {
                self.toast = None;
                Task::none()
            }
        }
    }

    fn handle_close_main(&mut self) -> Task<Message> {
        if self.settings.minimize_to_tray {
            if let Some(id) = self.main_window_id.take() {
                self.windows.remove(&id);
                return window::close(id);
            }
            Task::none()
        } else {
            self.close_all_and_exit()
        }
    }

    fn push_broadcast_project(&mut self) {
        if let Some(core) = &self.core {
            if let Ok(updated) = core.broadcast.update_project(self.broadcast_project.clone()) {
                self.broadcast_project = updated;
            }
        }
        register_global_hotkeys(&self.settings.hotkeys, Some(&self.broadcast_project));
    }

    fn handle_broadcast_msg(&mut self, bmsg: BroadcastMsg) -> Task<Message> {
        let Some(core) = self.core.clone() else {
            return Task::none();
        };

        // Non-project UI state messages
        match &bmsg {
            BroadcastMsg::SelectSubPanel(sp) => {
                self.broadcast_ui.sub_panel = *sp;
                return Task::none();
            }
            BroadcastMsg::SelectSource(id_opt) => {
                self.broadcast_ui.selected_source_id = id_opt.clone();
                return Task::none();
            }
            BroadcastMsg::SelectAudioChannel(id) => {
                if self.broadcast_ui.selected_audio_id.as_deref() == Some(id.as_str()) {
                    self.broadcast_ui.selected_audio_id = None;
                } else {
                    self.broadcast_ui.selected_audio_id = Some(id.clone());
                }
                return Task::none();
            }
            BroadcastMsg::ToggleAddSourceDrawer(choice) => {
                if self.broadcast_ui.add_source_drawer == *choice {
                    self.broadcast_ui.add_source_drawer = None;
                } else {
                    self.broadcast_ui.add_source_drawer = *choice;
                }
                return self.spawn_refresh_broadcast_devices();
            }
            BroadcastMsg::NewTextContentChanged(s) => {
                self.broadcast_ui.new_text_content = s.clone();
                return Task::none();
            }
            BroadcastMsg::ToggleShowStreamKey => {
                self.broadcast_ui.show_stream_key = !self.broadcast_ui.show_stream_key;
                return Task::none();
            }
            BroadcastMsg::RefreshDevices => return self.spawn_refresh_broadcast_devices(),
            BroadcastMsg::PickImageSourceFile => {
                return Task::perform(
                    async {
                        rfd::AsyncFileDialog::new()
                            .add_filter("Images", &["png", "jpg", "jpeg", "webp", "bmp"])
                            .pick_file()
                            .await
                            .map(|h| h.path().to_string_lossy().into_owned())
                    },
                    |p| Message::BroadcastFilePicked(false, p),
                );
            }
            BroadcastMsg::PickMediaSourceFile => {
                return Task::perform(
                    async {
                        rfd::AsyncFileDialog::new()
                            .add_filter("Media", &["mp4", "mkv", "mov", "webm", "gif"])
                            .pick_file()
                            .await
                            .map(|h| h.path().to_string_lossy().into_owned())
                    },
                    |p| Message::BroadcastFilePicked(true, p),
                );
            }
            BroadcastMsg::SetTBar(val) => {
                self.broadcast_ui.tbar_value = *val;
                core.broadcast.set_tbar(*val);
                return Task::none();
            }
            BroadcastMsg::CommitTBar => {
                if self.broadcast_ui.tbar_value >= 0.90 {
                    if let Some(updated) = core.broadcast.trigger_transition(None, true) {
                        self.broadcast_project = updated;
                    }
                    self.broadcast_ui.tbar_value = 0.0;
                }
                return Task::none();
            }
            BroadcastMsg::TriggerTransition => {
                if let Some(updated) = core.broadcast.trigger_transition(None, false) {
                    self.broadcast_project = updated;
                }
                self.broadcast_ui.tbar_value = 0.0;
                return Task::none();
            }
            BroadcastMsg::SelectScene(scene_id) => {
                if self.broadcast_project.studio_mode {
                    self.broadcast_project.preview_scene_id = scene_id.clone();
                    self.push_broadcast_project();
                } else if let Some(updated) =
                    core.broadcast.trigger_transition(Some(scene_id.clone()), false)
                {
                    self.broadcast_project = updated;
                }
                self.broadcast_ui.selected_source_id = None;
                return Task::none();
            }
            BroadcastMsg::CommitSourceTransform => {
                self.push_broadcast_project();
                return Task::none();
            }
            BroadcastMsg::TogglePreview => {
                let sink = self.sink.clone();
                let active = self.broadcast_status.preview_active;
                return Task::perform(
                    async move {
                        let save_dir = core.current_save_dir();
                        let st = if active {
                            core.broadcast.stop_preview_if_idle(&save_dir)
                        } else {
                            core.broadcast.start_preview(sink, save_dir)
                        };
                        Ok(st)
                    },
                    Message::BroadcastActionDone,
                );
            }
            BroadcastMsg::ToggleRecord => {
                if self.broadcast_status.recording {
                    let tmpl = self.settings.file_name_template.clone();
                    return Task::perform(
                        async move {
                            tokio::task::spawn_blocking(move || {
                                let rec = core.broadcast.stop_record(
                                    &core.current_save_dir(),
                                    &core.thumbs_dir,
                                    &tmpl,
                                )?;
                                if let Ok(db) = core.db.lock() {
                                    let _ = db.insert_capture(&rec);
                                }
                                Ok(rec)
                            })
                            .await
                            .map_err(|e| e.to_string())?
                        },
                        Message::BroadcastRecordSaved,
                    );
                }
                let sink = self.sink.clone();
                return Task::perform(
                    async move { core.broadcast.start_record(sink, core.current_save_dir()) },
                    Message::BroadcastActionDone,
                );
            }
            BroadcastMsg::TogglePauseRecord => {
                let paused = self.broadcast_status.paused;
                return Task::perform(
                    async move {
                        let dir = core.current_save_dir();
                        if paused {
                            core.broadcast.resume_record(&dir)
                        } else {
                            core.broadcast.pause_record(&dir)
                        }
                    },
                    Message::BroadcastActionDone,
                );
            }
            BroadcastMsg::ToggleReplayBuffer => {
                let sink = self.sink.clone();
                let active = self.broadcast_status.replay_buffer_active;
                return Task::perform(
                    async move {
                        let dir = core.current_save_dir();
                        if active {
                            Ok(core.broadcast.stop_replay(&dir))
                        } else {
                            core.broadcast.start_replay(sink, dir)
                        }
                    },
                    Message::BroadcastActionDone,
                );
            }
            BroadcastMsg::SaveReplay => {
                let tmpl = self.settings.file_name_template.clone();
                return Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let rec = core.broadcast.save_replay(
                                &core.current_save_dir(),
                                &core.thumbs_dir,
                                &tmpl,
                            )?;
                            if let Ok(db) = core.db.lock() {
                                let _ = db.insert_capture(&rec);
                            }
                            Ok(rec)
                        })
                        .await
                        .map_err(|e| e.to_string())?
                    },
                    Message::BroadcastRecordSaved,
                );
            }
            BroadcastMsg::ToggleStream => {
                let sink = self.sink.clone();
                let active = self.broadcast_status.streaming;
                return Task::perform(
                    async move {
                        let dir = core.current_save_dir();
                        if active {
                            Ok(core.broadcast.stop_stream(&dir))
                        } else {
                            core.broadcast.start_stream(sink, dir)
                        }
                    },
                    Message::BroadcastActionDone,
                );
            }
            BroadcastMsg::ToggleVirtualCam => {
                let sink = self.sink.clone();
                let active = self.broadcast_status.virtual_cam_active;
                return Task::perform(
                    async move {
                        let dir = core.current_save_dir();
                        if active {
                            Ok(core.broadcast.stop_virtual_cam(&dir))
                        } else {
                            core.broadcast.start_virtual_cam(sink, dir)
                        }
                    },
                    Message::BroadcastActionDone,
                );
            }
            BroadcastMsg::RegisterVcamDriver => {
                return Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || register_driver(&core.data_dir))
                            .await
                            .map_err(|e| e.to_string())?
                    },
                    Message::VcamDriverResult,
                );
            }
            BroadcastMsg::UnregisterVcamDriver => {
                return Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || unregister_driver(&core.data_dir))
                            .await
                            .map_err(|e| e.to_string())?
                    },
                    Message::VcamDriverResult,
                );
            }
            _ => {}
        }

        // Pure BroadcastProject mutations (Scenes, Sources, Filters, Audio DSP, Output/RTMP)
        if self
            .broadcast_ui
            .apply_project_mutation(&mut self.broadcast_project, &bmsg)
        {
            self.push_broadcast_project();
        }
        Task::none()
    }

    fn reload_library(&mut self) {
        let Some(core) = &self.core else {
            return;
        };
        let (items, stats) = load_library_snapshot(
            core,
            &self.library_search,
            self.library_kind_filter.as_deref(),
            self.favorites_only,
        );
        self.library_items = items;
        self.library_stats = stats;
    }

    // ========================================================================
    // Multi-Window View Dispatcher
    // ========================================================================

    pub fn view(&self, window_id: window::Id) -> Element<'_, Message> {
        let t = self.studio_theme();
        match self.windows.get(&window_id).copied() {
            Some(WindowKind::Overlay) => {
                if let Some((_, ref ov)) = self.overlay_window {
                    return view_overlay(ov, t, self.is_vi).map(Message::OverlayEvent);
                }
                Space::new().into()
            }
            Some(WindowKind::Pin) => {
                if let Some(pin) = self.pin_windows.get(&window_id) {
                    return view_pin_window(pin, t, self.is_vi, self.modifiers.control())
                        .map(move |m| Message::PinEvent(window_id, m));
                }
                Space::new().into()
            }
            Some(WindowKind::RecorderHud) => {
                view_recorder_hud(&self.recorder_state, self.input_hud_enabled, t, self.is_vi)
                    .map(Message::RecorderHudEvent)
            }
            Some(WindowKind::InputHud) => view_input_hud(&self.input_hud_state),
            _ => self.view_main_window(t),
        }
    }

    fn view_main_window(&self, t: StudioTheme) -> Element<'_, Message> {
        let header = spatial_header(TitlebarProps {
            theme: t,
            subtitle: if self.is_vi {
                "Spatial Bento · Kính lúp 8x · DX12"
            } else {
                "Spatial Bento · 8x Loupe · DX12"
            },
            version: concat!("v", env!("CARGO_PKG_VERSION")),
            is_vi: self.is_vi,
            on_toggle_mode: None,
            on_toggle_lang: Message::ToggleLanguage,
            on_open_palette: Some(Message::ToggleCommandPalette),
            on_minimize: Some(Message::MinimizeMainWindow),
            on_maximize: Some(Message::ToggleMaximizeMainWindow),
            on_close: Some(Message::RequestCloseMainWindow),
            on_drag: Some(Message::DragMainWindow),
        });

        let dock_items = vec![
            DockItem {
                label: if self.is_vi { "Chụp & Kính lúp" } else { "Capture HUD" },
                sublabel: Some("8x Pixel Loupe"),
                monogram: "CP",
                accent: t.accent_from,
                active: self.active_tab == StudioTab::CaptureHud,
                on_press: Message::SelectTab(StudioTab::CaptureHud),
            },
            DockItem {
                label: if self.is_vi { "Chú thích Studio" } else { "Annotation" },
                sublabel: Some("Vector & Blur"),
                monogram: "AN",
                accent: t.accent_to,
                active: self.active_tab == StudioTab::AnnotationStudio,
                on_press: Message::SelectTab(StudioTab::AnnotationStudio),
            },
            DockItem {
                label: if self.is_vi { "OCR PP-OCRv5" } else { "Offline OCR" },
                sublabel: Some("VI + Latin ONNX"),
                monogram: "OC",
                accent: t.accent_lobe3,
                active: self.active_tab == StudioTab::OcrLab,
                on_press: Message::SelectTab(StudioTab::OcrLab),
            },
            DockItem {
                label: if self.is_vi { "Broadcast Studio" } else { "Broadcast DX12" },
                sublabel: Some("RTMP · VCam"),
                monogram: "BC",
                accent: t.danger,
                active: self.active_tab == StudioTab::Broadcast,
                on_press: Message::SelectTab(StudioTab::Broadcast),
            },
            DockItem {
                label: if self.is_vi { "Thư viện FTS5" } else { "FTS5 Library" },
                sublabel: Some(if self.is_vi { "Kho ảnh & Video" } else { "Media Archive" }),
                monogram: "LB",
                accent: t.ok,
                active: self.active_tab == StudioTab::Library,
                on_press: Message::SelectTab(StudioTab::Library),
            },
            DockItem {
                label: if self.is_vi { "Cài đặt & Tải" } else { "Settings" },
                sublabel: Some(if self.is_vi { "Kính & Công cụ" } else { "Glass & Tools" }),
                monogram: "ST",
                accent: t.accent_text,
                active: self.active_tab == StudioTab::Settings,
                on_press: Message::SelectTab(StudioTab::Settings),
            },
        ];

        let left_dock = left_floating_dock(
            t,
            self.dock,
            dock_items,
            self.is_vi,
            Message::DockHover(true),
            Message::DockHover(false),
            Message::ToggleDockPin,
        );

        let body: Element<'_, Message> = match self.active_tab {
            StudioTab::CaptureHud => self.view_capture_hud(t),
            StudioTab::AnnotationStudio => {
                view_annotation_studio(&self.studio, t, self.is_vi).map(Message::StudioEvent)
            }
            StudioTab::OcrLab => self.view_ocr_lab(t),
            StudioTab::Broadcast => view_broadcast_studio(
                &self.broadcast_project,
                &self.broadcast_status,
                &self.meters,
                &self.broadcast_ui,
                t,
                self.is_vi,
            )
            .map(Message::BroadcastEvent),
            StudioTab::Library => self.view_library(t),
            StudioTab::Settings => self.view_settings(t),
        };

        let is_recording =
            self.broadcast_status.recording || self.recorder_state.status == "recording";
        let status_label = if is_recording {
            "● REC"
        } else if self.input_hud_enabled {
            "◎ HUD"
        } else {
            "DX12"
        };

        let status_pill = container(
            row![
                text(status_label)
                    .font(MONO_BOLD)
                    .size(10.0)
                    .color(if is_recording {
                        t.danger_text
                    } else {
                        t.accent_text
                    }),
                text(format!(
                    "· {} Pins · {} FTS5",
                    self.pin_windows.len(),
                    self.library_stats.total_items
                ))
                .font(MONO_MEDIUM)
                .size(10.0)
                .color(t.text_secondary),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .padding(Padding::from([4, 10]))
        .style(badge_pill_style(
            if is_recording {
                t.danger_bg
            } else {
                t.surface_inset
            },
            if is_recording {
                t.danger
            } else {
                t.border_hairline
            },
            t.text_secondary,
        ));

        // ThemeMode & Glass Clarity controls live exclusively inside Settings tab
        let mut bottom_row = row![
            button(
                text(if self.is_vi { "◫ Chụp vùng" } else { "◫ Quick Region" })
                    .font(UI_SEMIBOLD)
                    .size(11.0),
            )
            .padding(Padding::from([5, 13]))
            .style(primary_btn_style(t))
            .on_press(Message::StartOverlay("region".into())),
            status_pill,
        ]
        .spacing(7)
        .align_y(Alignment::Center);

        if let Some(ref uc) = self.update_check {
            if uc.available {
                let ver_tag = format!("↑ v{}", uc.latest_version.as_deref().unwrap_or("?"));
                bottom_row = bottom_row.push(
                    button(text(ver_tag).font(MONO_BOLD).size(10.0))
                        .padding(Padding::from([4, 9]))
                        .style(ghost_btn_style(t, true, 999.0))
                        .on_press(Message::SelectTab(StudioTab::Settings)),
                );
            }
        }

        let bottom_row = bottom_row
            .push(v_divider(t, 18.0))
            .push(
                button(
                    text(if self.is_vi { "Thoát" } else { "Quit" })
                        .font(UI_MEDIUM)
                        .size(10.0),
                )
                .padding(Padding::from([4, 9]))
                .style(ghost_btn_style(t, false, 999.0))
                .on_press(Message::QuitApp),
            );

        let main_content = scrollable(
            container(body)
                .padding(Padding::from([8, 4]))
                .width(Length::Fill),
        )
        .height(Length::Fill)
        .style(glass_scrollable_style(t))
        .into();

        let shell = spatial_shell(SpatialShellProps {
            theme: t,
            time_sec: self.started_at.elapsed().as_secs_f32(),
            cursor_norm: self.cursor_norm,
            dock_state: self.dock,
            header,
            left_dock,
            main_content,
            bottom_dock: Some(bottom_action_dock(t, bottom_row)),
            modal_overlay: if self.palette_open {
                Some(self.view_command_palette(t))
            } else {
                None
            },
        });

        let mut layers: Vec<Element<'_, Message>> = vec![shell];

        // Floating Toast
        if let Some((msg, is_err)) = &self.toast {
            let (bg, bc, fg) = if *is_err {
                (t.danger_bg, t.danger, t.danger_text)
            } else {
                (t.ok_bg, t.ok, t.ok_text)
            };
            layers.push(
                container(
                    container(
                        row![
                            text(msg).font(UI_MEDIUM).size(12.0).color(fg),
                            button(text("✕").size(11.0).color(fg))
                                .padding(Padding::from([2, 6]))
                                .style(ghost_btn_style(t, false, 8.0))
                                .on_press(Message::DismissToast),
                        ]
                        .spacing(10)
                        .align_y(Alignment::Center),
                    )
                    .padding(Padding::from([8, 14]))
                    .style(badge_pill_style(bg, bc, fg)),
                )
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(Alignment::End)
                .align_y(Alignment::End)
                .padding(Padding::from([56, 22]))
                .into(),
            );
        }

        stack(layers)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    fn view_command_palette(&self, t: StudioTheme) -> Element<'_, Message> {
        let q = self.palette_query.to_ascii_lowercase();
        let all_cmds: Vec<(&str, &str, Message)> = vec![
            (
                "Capture Region Overlay (8x Loupe + Window Snap)",
                &self.settings.hotkeys.capture_region,
                Message::StartOverlay("region".into()),
            ),
            (
                "Capture Fullscreen Virtual Desktop",
                &self.settings.hotkeys.capture_fullscreen,
                Message::CaptureFullscreen,
            ),
            (
                "Scrolling Long Capture (Auto-Stitch)",
                &self.settings.hotkeys.capture_scroll,
                Message::StartOverlay("scroll".into()),
            ),
            (
                "OCR Region (PP-OCRv5 Offline)",
                &self.settings.hotkeys.capture_ocr,
                Message::StartOverlay("ocr".into()),
            ),
            (
                "8x Color Picker (OKLCH / HEX / RGB / HSL)",
                &self.settings.hotkeys.capture_color,
                Message::StartOverlay("color".into()),
            ),
            (
                "Toggle Screen Recording 60 FPS",
                &self.settings.hotkeys.record_toggle,
                Message::ToggleQuickRecord,
            ),
            (
                "Pin Latest Capture (Always-on-Top PinWindow)",
                &self.settings.hotkeys.pin_last,
                Message::PinLatestCapture,
            ),
            (
                "Open DX12 Broadcast Studio",
                "Tab",
                Message::SelectTab(StudioTab::Broadcast),
            ),
            (
                "Toggle Global Input HUD (Click Ripples + Keys)",
                "Hook",
                Message::ToggleInputHud,
            ),
            (
                "Download PP-OCRv5 ONNX Models",
                "OCR",
                Message::DownloadOcrModels,
            ),
            (
                "Download FFmpeg 7.1.1 (SHA-256)",
                "FFmpeg",
                Message::DownloadFfmpeg,
            ),
        ];

        let mut list = column![].spacing(5);
        for (label, shortcut, action) in all_cmds {
            if !q.is_empty() && !label.to_ascii_lowercase().contains(&q) {
                continue;
            }
            list = list.push(
                button(
                    row![
                        text(label).font(UI_MEDIUM).size(12.5).width(Length::Fill),
                        text(shortcut)
                            .font(MONO_MEDIUM)
                            .size(10.5)
                            .color(t.accent_text),
                    ]
                    .align_y(Alignment::Center),
                )
                .width(Length::Fill)
                .padding(Padding::from([8, 12]))
                .style(ghost_btn_style(t, false, 9.0))
                .on_press(action),
            );
        }

        let modal = container(
            column![
                row![
                    text("COMMAND PALETTE")
                        .font(MONO_BOLD)
                        .size(11.0)
                        .color(t.accent_text)
                        .width(Length::Fill),
                    button(text("Esc").font(MONO_MEDIUM).size(10.5))
                        .padding(Padding::from([3, 8]))
                        .style(ghost_btn_style(t, false, 7.0))
                        .on_press(Message::ToggleCommandPalette),
                ]
                .align_y(Alignment::Center),
                text_input(
                    if self.is_vi {
                        "Gõ lệnh: chụp vùng, cuộn, ghim, OCR, FFmpeg, Broadcast..."
                    } else {
                        "Type a command: region, scroll, pin, OCR, FFmpeg, Broadcast..."
                    },
                    &self.palette_query,
                )
                .on_input(Message::PaletteQueryChanged)
                .padding(Padding::from([9, 12]))
                .style(glass_input_style(t)),
                scrollable(list)
                    .height(Length::Fixed(290.0))
                    .style(glass_scrollable_style(t)),
            ]
            .spacing(10),
        )
        .width(Length::Fixed(560.0))
        .padding(16)
        .style(glass_elevated_style(t));

        container(modal)
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .padding(Padding {
                top: 76.0,
                right: 0.0,
                bottom: 0.0,
                left: 0.0,
            })
            .style(|_| container::Style {
                background: Some(iced::Background::Color(Color::from_rgba8(4, 8, 16, 0.58))),
                ..Default::default()
            })
            .into()
    }

    // ========================================================================
    // Tab 1: Option 1 — Spatial Bento Capture Dashboard
    // ========================================================================

    fn effective_save_dir(&self) -> String {
        if !self.settings.save_dir.trim().is_empty() {
            self.settings.save_dir.clone()
        } else if let Some(ref core) = self.core {
            core.current_save_dir().display().to_string()
        } else {
            "Pictures/MinCapture".into()
        }
    }

    fn view_capture_hud(&self, t: StudioTheme) -> Element<'_, Message> {
        let rec_active =
            self.recorder_state.status == "recording" || self.recorder_state.status == "paused";

        // 1. Top 4 Quick-Launch Capture Bento Tiles (20px corners, Laser Cyan-Indigo icon badges, JetBrains Mono keycaps)
        let region_tile = bento_capture_tile(
            t,
            "◫",
            if self.is_vi {
                "Chụp vùng".into()
            } else {
                "Region Capture".into()
            },
            if self.is_vi {
                "Kính lúp 8x & Tự bắt".into()
            } else {
                "8x Loupe & Smart Snap".into()
            },
            &self.settings.hotkeys.capture_region,
            t.accent_from,
            true,
            Message::StartOverlay("region".into()),
        );

        let window_tile = bento_capture_tile(
            t,
            "▣",
            if self.is_vi {
                "Chụp cửa sổ".into()
            } else {
                "Window Capture".into()
            },
            if self.is_vi {
                "Nhấn đơn bắt khung cửa sổ".into()
            } else {
                "Single-Click Window Snap".into()
            },
            "Win Snap",
            t.accent_to,
            false,
            Message::StartOverlay("window".into()),
        );

        let record_tile = bento_capture_tile(
            t,
            if rec_active { "■" } else { "●" },
            if rec_active {
                format!(
                    "{} ({})",
                    if self.is_vi { "Dừng quay" } else { "Stop Rec" },
                    format_elapsed_mmss(self.recorder_state.elapsed_ms)
                )
            } else if self.is_vi {
                "Quay màn hình".into()
            } else {
                "Screen Record".into()
            },
            if rec_active {
                if self.is_vi {
                    "Đang ghi DXGI 60 FPS".into()
                } else {
                    "Recording DXGI 60 FPS".into()
                }
            } else {
                format!(
                    "{} FPS · {}",
                    self.settings.recorder.fps,
                    self.settings.recorder.format.to_uppercase()
                )
            },
            &self.settings.hotkeys.record_toggle,
            if rec_active { t.danger } else { t.accent_lobe3 },
            rec_active,
            if rec_active {
                Message::ToggleQuickRecord
            } else {
                Message::StartOverlay("record".into())
            },
        );

        let scroll_tile = bento_capture_tile(
            t,
            "↕",
            if self.is_vi {
                "Chụp cuộn dài".into()
            } else {
                "Scrolling Capture".into()
            },
            if self.is_vi {
                "Tự cuộn & ghép trang dài".into()
            } else {
                "Auto-Stitch Long Page".into()
            },
            &self.settings.hotkeys.capture_scroll,
            t.accent_from,
            self.scroll_status.is_some(),
            Message::StartOverlay("scroll".into()),
        );

        let top_bento_tiles = row![region_tile, window_tile, record_tile, scroll_tile]
            .spacing(12)
            .width(Length::Fill);

        // 2. Compact Utility & Multi-Monitor Bento Strip (100% Quick-Tool Parity)
        let mut utility_row = row![
            button(
                text(if self.capture_busy {
                    "..."
                } else if self.is_vi {
                    "⊞ Toàn màn hình"
                } else {
                    "⊞ Fullscreen"
                })
                .font(UI_SEMIBOLD)
                .size(11.0),
            )
            .padding(Padding::from([6, 11]))
            .style(ghost_btn_style(t, false, 999.0))
            .on_press(Message::CaptureFullscreen),
            button(
                text(if self.is_vi { "Aa OCR vùng" } else { "Aa Region OCR" })
                    .font(UI_SEMIBOLD)
                    .size(11.0),
            )
            .padding(Padding::from([6, 11]))
            .style(ghost_btn_style(t, false, 999.0))
            .on_press(Message::StartOverlay("ocr".into())),
            button(
                text(if self.is_vi { "◎ Soi màu 8x" } else { "◎ Color 8x" })
                    .font(UI_SEMIBOLD)
                    .size(11.0),
            )
            .padding(Padding::from([6, 11]))
            .style(ghost_btn_style(t, false, 999.0))
            .on_press(Message::StartOverlay("color".into())),
            button(
                text(if self.is_vi { "📌 Ghim nổi" } else { "📌 Pin Last" })
                    .font(UI_SEMIBOLD)
                    .size(11.0),
            )
            .padding(Padding::from([6, 11]))
            .style(ghost_btn_style(t, !self.pin_windows.is_empty(), 999.0))
            .on_press(Message::PinLatestCapture),
            v_divider(t, 18.0),
            button(
                text(if self.input_hud_enabled {
                    "◎ Input HUD: ON"
                } else {
                    "◎ Input HUD"
                })
                .font(MONO_MEDIUM)
                .size(10.5),
            )
            .padding(Padding::from([6, 10]))
            .style(ghost_btn_style(t, self.input_hud_enabled, 999.0))
            .on_press(Message::ToggleInputHud),
            button(
                text(format!("Delay {}s", self.settings.delay_seconds))
                    .font(MONO_MEDIUM)
                    .size(10.5),
            )
            .padding(Padding::from([6, 10]))
            .style(ghost_btn_style(t, self.settings.delay_seconds > 0, 999.0))
            .on_press(Message::CycleCaptureDelay),
        ]
        .spacing(6)
        .align_y(Alignment::Center);

        if !self.monitors.is_empty() {
            utility_row = utility_row.push(Space::new().width(Length::Fill));
            for mon in self.monitors.iter().take(3) {
                utility_row = utility_row.push(
                    button(
                        text(format!("{} ({}×{})", mon.name, mon.width, mon.height))
                            .font(MONO_MEDIUM)
                            .size(10.0),
                    )
                    .padding(Padding::from([5, 9]))
                    .style(ghost_btn_style(t, mon.is_primary, 999.0))
                    .on_press(Message::CaptureMonitor(mon.id)),
                );
            }
        }

        let mut utility_col = column![utility_row].spacing(6).width(Length::Fill);
        if let Some(ref st) = self.scroll_status {
            utility_col = utility_col.push(
                text(st)
                    .font(MONO_BOLD)
                    .size(11.0)
                    .color(t.accent_text),
            );
        }
        let utility_strip = bento_tile(t, 10, utility_col);

        // 3. Middle Signature Bento Row: 8x Pixel Loupe & OKLCH Sampler + Live Capture & Broadcast Status Telemetry
        let loupe_body: Element<'_, Message> = if let Some(col) = &self.center_color {
            column![
                container(
                    column![
                        row![
                            text("HEX:")
                                .font(MONO_MEDIUM)
                                .size(11.0)
                                .color(t.text_muted),
                            text(&col.hex)
                                .font(MONO_BOLD)
                                .size(14.0)
                                .color(t.accent_text),
                            text("·")
                                .font(MONO_MEDIUM)
                                .size(11.0)
                                .color(t.text_muted),
                            text(&col.rgb)
                                .font(MONO_MEDIUM)
                                .size(11.0)
                                .color(t.text_primary),
                        ]
                        .spacing(6)
                        .align_y(Alignment::Center),
                        text(format!("{} · {}", col.oklch, col.hsl))
                            .font(MONO_MEDIUM)
                            .size(10.5)
                            .color(t.text_secondary),
                    ]
                    .spacing(4),
                )
                .width(Length::Fill)
                .padding(Padding::from([9, 12]))
                .style(inset_box_style(t)),
                row![
                    button(text("Copy HEX").font(UI_SEMIBOLD).size(11.0))
                        .padding(Padding::from([6, 12]))
                        .style(primary_btn_style(t))
                        .on_press(Message::CopyColorHex(col.hex.clone())),
                    button(text("Copy OKLCH").font(UI_SEMIBOLD).size(11.0))
                        .padding(Padding::from([6, 11]))
                        .style(ghost_btn_style(t, true, 999.0))
                        .on_press(Message::CopyColorHex(col.oklch.clone())),
                    button(
                        text(if self.is_vi { "Soi màu mới" } else { "Sample Pixel" })
                            .font(UI_MEDIUM)
                            .size(11.0),
                    )
                    .padding(Padding::from([6, 11]))
                    .style(ghost_btn_style(t, false, 999.0))
                    .on_press(Message::StartOverlay("color".into())),
                ]
                .spacing(6),
            ]
            .spacing(8)
            .into()
        } else {
            column![
                container(
                    column![
                        text("HEX: #22D3EE · RGB(34, 211, 238)")
                            .font(MONO_MEDIUM)
                            .size(11.5)
                            .color(t.accent_text),
                        text(if self.is_vi {
                            "OKLCH(0.81 0.14 205) · Sẵn sàng bắt khung cửa sổ & soi màu 8x"
                        } else {
                            "OKLCH(0.81 0.14 205) · Ready for 8x loupe & auto window snapping"
                        })
                        .font(MONO_MEDIUM)
                        .size(10.5)
                        .color(t.text_secondary),
                    ]
                    .spacing(4),
                )
                .width(Length::Fill)
                .padding(Padding::from([9, 12]))
                .style(inset_box_style(t)),
                row![
                    button(
                        text(if self.is_vi {
                            "◫ Mở Region HUD"
                        } else {
                            "◫ Start Region HUD"
                        })
                        .font(UI_SEMIBOLD)
                        .size(11.5),
                    )
                    .padding(Padding::from([7, 14]))
                    .style(primary_btn_style(t))
                    .on_press(Message::StartOverlay("region".into())),
                    button(
                        text(if self.is_vi { "Quay 60fps" } else { "Record 60fps" })
                            .font(UI_MEDIUM)
                            .size(11.5),
                    )
                    .padding(Padding::from([7, 13]))
                    .style(ghost_btn_style(t, false, 999.0))
                    .on_press(Message::StartOverlay("record".into())),
                ]
                .spacing(8),
            ]
            .spacing(8)
            .into()
        };

        let mut loupe_col = column![
            row![
                container(pixel_loupe_canvas(t, self.loupe_patch.clone(), 9, 0.36, 120.0))
                    .padding(5)
                    .style(inset_box_style(t)),
                column![
                    text("8× PIXEL LOUPE & OKLCH SAMPLER")
                        .font(MONO_BOLD)
                        .size(10.0)
                        .color(t.accent_text),
                    text(if self.is_vi {
                        "Bắt điểm ảnh chuẩn xác"
                    } else {
                        "Pixel-Exact Snapping"
                    })
                    .font(DISPLAY_SEMIBOLD)
                    .size(16.5)
                    .color(t.text_primary),
                    loupe_body,
                    if let Some(qr) = &self.qr_decoded {
                        Element::from(
                            row![
                                text(format!("QR: {qr}"))
                                    .font(MONO_MEDIUM)
                                    .size(11.0)
                                    .color(t.ok_text),
                                button(text("Copy QR").size(10.5))
                                    .padding(Padding::from([3, 9]))
                                    .style(ghost_btn_style(t, false, 999.0))
                                    .on_press(Message::CopyText(qr.clone())),
                            ]
                            .spacing(8)
                            .align_y(Alignment::Center),
                        )
                    } else {
                        Element::from(Space::new().height(0))
                    },
                ]
                .spacing(6)
                .width(Length::Fill),
            ]
            .spacing(14)
            .align_y(Alignment::Center),
        ]
        .spacing(12);

        if let Some(handle) = &self.latest_preview {
            loupe_col = loupe_col.push(
                container(
                    column![
                        row![
                            text(if self.is_vi {
                                "ẢNH CHỤP MỚI NHẤT"
                            } else {
                                "LATEST CAPTURE PREVIEW"
                            })
                            .font(MONO_BOLD)
                            .size(10.0)
                            .color(t.accent_text),
                            Space::new().width(Length::Fill),
                            button(
                                text(if self.is_vi { "Mở Studio" } else { "Studio" })
                                    .font(UI_SEMIBOLD)
                                    .size(10.5),
                            )
                            .padding(Padding::from([4, 10]))
                            .style(ghost_btn_style(t, true, 8.0))
                            .on_press(Message::OpenLatestInStudio),
                            button(text(if self.is_vi { "Ghim" } else { "Pin" }).size(10.5))
                                .padding(Padding::from([4, 10]))
                                .style(ghost_btn_style(t, false, 8.0))
                                .on_press(Message::PinLatestCapture),
                            button(text(if self.is_vi { "Chép" } else { "Copy" }).size(10.5))
                                .padding(Padding::from([4, 10]))
                                .style(ghost_btn_style(t, false, 8.0))
                                .on_press(Message::CopyLatestImage),
                            button(text("PP-OCRv5").font(MONO_BOLD).size(10.0))
                                .padding(Padding::from([4, 10]))
                                .style(primary_btn_style(t))
                                .on_press(Message::RunOcrOnLatest),
                        ]
                        .spacing(5)
                        .align_y(Alignment::Center),
                        iced_image(handle.clone())
                            .width(Length::Fill)
                            .height(Length::Fixed(185.0)),
                    ]
                    .spacing(8),
                )
                .width(Length::Fill)
                .padding(10)
                .style(inset_box_style(t)),
            );
        }

        let loupe_bento = container(loupe_col)
            .width(Length::FillPortion(6))
            .padding(16)
            .style(bento_card_style(t));

        // Right Middle Bento Tile: Live Capture & Broadcast Status Telemetry (Encoder / FPS / Resolution / Save Path + Audio DSP)
        let encoder_label = {
            let proj_enc = self.broadcast_project.output.encoder.as_str();
            if proj_enc != "auto" {
                proj_enc.to_uppercase()
            } else if let Some(ref rep) = self.sys_report {
                if !rep.recommended_encoder.trim().is_empty() {
                    format!("AUTO · {}", rep.recommended_encoder.to_uppercase())
                } else {
                    "AUTO · DX12".into()
                }
            } else {
                format!("AUTO · {}", self.settings.recorder.encoder.to_uppercase())
            }
        };

        let fps_label = if self.broadcast_status.preview_active || self.broadcast_status.recording {
            format!(
                "{:.1} / {} FPS",
                self.broadcast_status.fps_actual,
                self.broadcast_status
                    .fps_target
                    .max(self.broadcast_project.fps)
            )
        } else {
            format!("{} FPS · READY", self.broadcast_project.fps)
        };

        let res_label = if let Some(mon) = self.monitors.iter().find(|m| m.is_primary).or_else(|| self.monitors.first()) {
            format!(
                "{}×{} (Mon {}×{})",
                self.broadcast_project.canvas_width,
                self.broadcast_project.canvas_height,
                mon.width,
                mon.height
            )
        } else {
            format!(
                "{}×{}",
                self.broadcast_project.canvas_width, self.broadcast_project.canvas_height
            )
        };

        let full_save_dir = self.effective_save_dir();
        let save_dir_short = shorten_path_tail(&full_save_dir, 30);

        let vcam_ready = self
            .broadcast_ui
            .vcam_driver
            .as_ref()
            .map(|v| v.registered)
            .or_else(|| self.sys_report.as_ref().map(|r| r.vcam_registered))
            .unwrap_or(false);
        let dx12_ready = self
            .sys_report
            .as_ref()
            .map(|r| r.dx12_runtime_ready)
            .unwrap_or(true);
        let status_badge_txt = if self.broadcast_status.recording || rec_active {
            "● LIVE RECORDING"
        } else if self.broadcast_status.streaming {
            "◉ RTMP ON AIR"
        } else if dx12_ready && vcam_ready {
            "DX12 + VCam READY"
        } else if dx12_ready {
            "DX12 PIPELINE READY"
        } else {
            "CPU FALLBACK"
        };
        let badge_live = self.broadcast_status.recording || rec_active || self.broadcast_status.streaming;

        let telemetry_grid = column![
            row![
                bento_telemetry_cell(
                    t,
                    if self.is_vi { "BỘ MÃ HÓA" } else { "ENCODER" },
                    encoder_label,
                    t.accent_text,
                ),
                bento_telemetry_cell(
                    t,
                    "FPS",
                    fps_label,
                    if badge_live { t.danger_text } else { t.ok_text },
                ),
            ]
            .spacing(8),
            row![
                bento_telemetry_cell(
                    t,
                    if self.is_vi { "ĐỘ PHÂN GIẢI" } else { "RESOLUTION" },
                    res_label,
                    t.text_primary,
                ),
                container(
                    row![
                        column![
                            text(if self.is_vi { "THƯ MỤC LƯU" } else { "SAVE PATH" })
                                .font(MONO_BOLD)
                                .size(9.0)
                                .color(t.text_muted),
                            text(save_dir_short)
                                .font(MONO_MEDIUM)
                                .size(11.0)
                                .color(t.text_secondary),
                        ]
                        .spacing(2)
                        .width(Length::Fill),
                        button(text("📂").size(11.0))
                            .padding(Padding::from([4, 7]))
                            .style(ghost_btn_style(t, false, 8.0))
                            .on_press(Message::RevealInExplorer(full_save_dir)),
                    ]
                    .spacing(4)
                    .align_y(Alignment::Center),
                )
                .width(Length::FillPortion(1))
                .padding(Padding::from([8, 10]))
                .style(inset_box_style(t)),
            ]
            .spacing(8),
        ]
        .spacing(8);

        // Compact 4-Track Audio DSP Live Mixer inside Status Bento Tile (echoing reference image)
        let mut dsp_rows = column![
            row![
                text("BROADCAST DX12 · 4-TRACK AUDIO DSP")
                    .font(MONO_BOLD)
                    .size(9.5)
                    .color(t.text_muted),
                Space::new().width(Length::Fill),
                container(text("48 kHz").font(MONO_BOLD).size(9.5).color(t.accent_text))
                    .padding(Padding::from([2, 7]))
                    .style(badge_pill_style(t.accent_soft, t.accent_border, t.accent_text)),
            ]
            .align_y(Alignment::Center),
        ]
        .spacing(6);

        for ch in self.broadcast_project.audio_channels.iter().take(4) {
            let meter = self.meters.iter().find(|m| m.channel_id == ch.id);
            let peak_db = meter
                .map(|m| m.peak_left_db.max(m.peak_right_db))
                .unwrap_or(if ch.muted { -60.0 } else { -24.0 + ch.gain_db * 0.4 });
            let norm = if ch.muted {
                0.0
            } else {
                ((peak_db + 60.0) / 60.0).clamp(0.06, 1.0)
            };
            let ch_label = if ch.dsp.rnnoise_enabled {
                format!("{} · RNNoise", ch.name)
            } else {
                ch.name.clone()
            };
            let db_label = if ch.muted {
                "MUTED".to_string()
            } else {
                format!("{:.1} dB", peak_db)
            };
            dsp_rows = dsp_rows.push(
                column![
                    row![
                        text(ch_label)
                            .font(UI_MEDIUM)
                            .size(10.5)
                            .color(if ch.muted { t.text_muted } else { t.text_secondary }),
                        Space::new().width(Length::Fill),
                        text(db_label)
                            .font(MONO_MEDIUM)
                            .size(10.0)
                            .color(if ch.muted { t.danger_text } else { t.accent_text }),
                    ]
                    .align_y(Alignment::Center),
                    progress_bar(0.0..=1.0, norm)
                        .girth(5)
                        .style(glass_progress_style(t)),
                ]
                .spacing(3),
            );
        }

        let telemetry_bento = container(
            column![
                row![
                    column![
                        text(if self.is_vi {
                            "TRẠNG THÁI GHI HÌNH & PHÁT SÓNG"
                        } else {
                            "LIVE CAPTURE & BROADCAST STATUS"
                        })
                        .font(MONO_BOLD)
                        .size(9.5)
                        .color(t.accent_text),
                        text(if self.is_vi {
                            "Đo lường DX12 & Bộ trộn DSP"
                        } else {
                            "DX12 Telemetry & DSP Mixer"
                        })
                        .font(DISPLAY_SEMIBOLD)
                        .size(15.5)
                        .color(t.text_primary),
                    ]
                    .spacing(2),
                    Space::new().width(Length::Fill),
                    container(
                        text(status_badge_txt)
                            .font(MONO_BOLD)
                            .size(9.5)
                            .color(if badge_live { t.danger_text } else { t.ok_text }),
                    )
                    .padding(Padding::from([3, 9]))
                    .style(badge_pill_style(
                        if badge_live { t.danger_bg } else { t.ok_bg },
                        if badge_live { t.danger } else { t.ok },
                        if badge_live { t.danger_text } else { t.ok_text },
                    )),
                ]
                .align_y(Alignment::Center),
                telemetry_grid,
                container(dsp_rows)
                    .width(Length::Fill)
                    .padding(Padding::from([10, 12]))
                    .style(inset_box_style(t)),
                row![
                    button(
                        text(if self.is_vi {
                            "Mở Broadcast Studio →"
                        } else {
                            "Open Broadcast Studio →"
                        })
                        .font(UI_SEMIBOLD)
                        .size(11.0),
                    )
                    .padding(Padding::from([6, 12]))
                    .style(ghost_btn_style(t, true, 999.0))
                    .on_press(Message::SelectTab(StudioTab::Broadcast)),
                    Space::new().width(Length::Fill),
                    button(
                        text(if self.is_vi { "Cài đặt" } else { "Configure" })
                            .font(UI_MEDIUM)
                            .size(11.0),
                    )
                    .padding(Padding::from([6, 11]))
                    .style(ghost_btn_style(t, false, 999.0))
                    .on_press(Message::SelectTab(StudioTab::Settings)),
                ]
                .align_y(Alignment::Center),
            ]
            .spacing(10),
        )
        .width(Length::FillPortion(5))
        .padding(16)
        .style(bento_card_style(t));

        let middle_bento = row![loupe_bento, telemetry_bento]
            .spacing(12)
            .align_y(Alignment::Start);

        // 4. Lower Modular Bento Deck: Recent Captures Gallery Cards + Laser PP-OCRv5 & FTS5 Instant Index
        let mut recent_cards: Vec<Element<'_, Message>> = Vec::new();
        for item in self.library_items.iter().take(4) {
            let is_video = item.kind == "recording" || item.kind == "gif";
            let kind_badge = match item.kind.as_str() {
                "scroll" => "SCROLL",
                "recording" => "REC",
                "gif" => "GIF",
                "ocr_only" => "OCR",
                _ => "IMG",
            };
            let title_short = truncate_chars(&item.title, 28);
            let meta_line = format!(
                "{}×{} · {:.1} KB",
                item.width,
                item.height,
                item.file_size_bytes as f64 / 1024.0
            );
            let ocr_preview = if !item.ocr_text.trim().is_empty() {
                Some(truncate_chars(item.ocr_text.trim(), 44))
            } else {
                None
            };

            let action_row: Element<'_, Message> = if is_video {
                row![
                    button(
                        text(if self.is_vi { "Cắt / GIF" } else { "Trim / GIF" })
                            .font(UI_SEMIBOLD)
                            .size(10.5),
                    )
                    .padding(Padding::from([4, 9]))
                    .style(ghost_btn_style(t, true, 8.0))
                    .on_press(Message::OpenTrimmer(item.clone())),
                    button(text(if self.is_vi { "Phát" } else { "Play" }).size(10.5))
                        .padding(Padding::from([4, 9]))
                        .style(ghost_btn_style(t, false, 8.0))
                        .on_press(Message::OpenExternalFile(item.file_path.clone())),
                    button(text("📂").size(10.5))
                        .padding(Padding::from([4, 8]))
                        .style(ghost_btn_style(t, false, 8.0))
                        .on_press(Message::RevealInExplorer(item.file_path.clone())),
                ]
                .spacing(5)
                .into()
            } else {
                row![
                    button(
                        text(if self.is_vi { "Mở Studio" } else { "Studio" })
                            .font(UI_SEMIBOLD)
                            .size(10.5),
                    )
                    .padding(Padding::from([4, 9]))
                    .style(ghost_btn_style(t, true, 8.0))
                    .on_press(Message::OpenCaptureInStudio(item.clone())),
                    button(text(if self.is_vi { "Ghim" } else { "Pin" }).size(10.5))
                        .padding(Padding::from([4, 9]))
                        .style(ghost_btn_style(t, false, 8.0))
                        .on_press(Message::PinCaptureRecord(item.clone())),
                    button(text(if self.is_vi { "Chép" } else { "Copy" }).size(10.5))
                        .padding(Padding::from([4, 9]))
                        .style(ghost_btn_style(t, false, 8.0))
                        .on_press(Message::CopyCaptureImage(item.file_path.clone())),
                ]
                .spacing(5)
                .into()
            };

            let mut card_col = column![
                row![
                    container(
                        text(kind_badge)
                            .font(MONO_BOLD)
                            .size(9.0)
                            .color(if is_video { t.warn_text } else { t.accent_text }),
                    )
                    .padding(Padding::from([2, 6]))
                    .style(badge_pill_style(
                        if is_video { t.warn_bg } else { t.accent_soft },
                        if is_video { t.warn } else { t.accent_border },
                        if is_video { t.warn_text } else { t.accent_text },
                    )),
                    text(title_short)
                        .font(UI_SEMIBOLD)
                        .size(12.0)
                        .color(t.text_primary)
                        .width(Length::Fill),
                    if item.is_favorite {
                        Element::from(text("★").size(11.0).color(t.warn_text))
                    } else {
                        Element::from(Space::new().width(0))
                    },
                ]
                .spacing(6)
                .align_y(Alignment::Center),
                text(meta_line)
                    .font(MONO_MEDIUM)
                    .size(10.0)
                    .color(t.text_muted),
            ]
            .spacing(4);

            if let Some(snip) = ocr_preview {
                card_col = card_col.push(
                    text(format!("OCR: {snip}"))
                        .font(MONO_MEDIUM)
                        .size(9.8)
                        .color(t.text_secondary),
                );
            }

            card_col = card_col.push(Space::new().height(2)).push(action_row);

            recent_cards.push(
                container(card_col)
                    .width(Length::FillPortion(1))
                    .padding(11)
                    .style(inset_box_style(t))
                    .into(),
            );
        }

        let recent_gallery_body: Element<'_, Message> = if recent_cards.is_empty() {
            container(
                column![
                    text(if self.is_vi {
                        "Chưa có ảnh chụp hoặc bản ghi gần đây."
                    } else {
                        "No recent captures yet."
                    })
                    .font(UI_SEMIBOLD)
                    .size(13.0)
                    .color(t.text_primary),
                    text(if self.is_vi {
                        "Nhấn một trong 4 thẻ Bento ở trên để chụp vùng, bắt cửa sổ, quay 60 FPS hoặc chụp cuộn dài."
                    } else {
                        "Click any of the 4 Spatial Bento tiles above to capture a region, snap a window, record 60 FPS, or stitch a scrolling page."
                    })
                    .size(11.5)
                    .color(t.text_muted),
                    row![
                        button(
                            text(if self.is_vi { "◫ Chụp vùng đầu tiên" } else { "◫ First Region Capture" })
                                .font(UI_SEMIBOLD)
                                .size(11.5),
                        )
                        .padding(Padding::from([7, 13]))
                        .style(primary_btn_style(t))
                        .on_press(Message::StartOverlay("region".into())),
                        button(
                            text(if self.is_vi { "⊞ Toàn màn hình" } else { "⊞ Fullscreen" })
                                .font(UI_MEDIUM)
                                .size(11.5),
                        )
                        .padding(Padding::from([7, 12]))
                        .style(ghost_btn_style(t, false, 999.0))
                        .on_press(Message::CaptureFullscreen),
                    ]
                    .spacing(8),
                ]
                .spacing(8),
            )
            .width(Length::Fill)
            .padding(16)
            .style(inset_box_style(t))
            .into()
        } else {
            let mut grid = column![].spacing(8);
            let mut iter = recent_cards.into_iter();
            while let Some(first) = iter.next() {
                if let Some(second) = iter.next() {
                    grid = grid.push(row![first, second].spacing(8));
                } else {
                    grid = grid.push(
                        row![first, Space::new().width(Length::FillPortion(1))].spacing(8),
                    );
                }
            }
            grid.into()
        };

        let recent_gallery_bento = container(
            column![
                row![
                    column![
                        text(if self.is_vi {
                            "BỘ SƯU TẬP BENTO GẦN ĐÂY"
                        } else {
                            "RECENT CAPTURES BENTO GALLERY"
                        })
                        .font(MONO_BOLD)
                        .size(9.5)
                        .color(t.accent_text),
                        text(if self.is_vi {
                            "Mở Studio · Ghim nổi · Sao chép 1 chạm"
                        } else {
                            "Instant Open in Studio · Pin · Copy"
                        })
                        .font(DISPLAY_SEMIBOLD)
                        .size(15.0)
                        .color(t.text_primary),
                    ]
                    .spacing(2),
                    Space::new().width(Length::Fill),
                    button(
                        text(if self.is_vi {
                            format!("Thư viện ({}) →", self.library_stats.total_items)
                        } else {
                            format!("Library ({}) →", self.library_stats.total_items)
                        })
                        .font(MONO_MEDIUM)
                        .size(10.5),
                    )
                    .padding(Padding::from([5, 10]))
                    .style(ghost_btn_style(t, true, 999.0))
                    .on_press(Message::SelectTab(StudioTab::Library)),
                ]
                .align_y(Alignment::Center),
                recent_gallery_body,
            ]
            .spacing(10),
        )
        .width(Length::FillPortion(7))
        .padding(16)
        .style(bento_card_style(t));

        // Lower Right Bento Tile: Laser PP-OCRv5 & FTS5 Instant Library
        let (ocr_pill_txt, ocr_ready_ok) = match &self.ocr_status {
            Some(st) if st.onnx_ready => ("ONNX READY", true),
            Some(st) if st.winrt_available => ("WINRT", true),
            _ => ("INSTALL OCR", false),
        };

        let ocr_preview_box: Element<'_, Message> = if let Some(ref res) = self.last_ocr {
            let excerpt = truncate_chars(res.full_text.trim(), 170);
            column![
                row![
                    text(format!("{} · {} ms", res.engine, res.elapsed_ms))
                        .font(MONO_MEDIUM)
                        .size(10.0)
                        .color(t.accent_text),
                    Space::new().width(Length::Fill),
                    button(text(if self.is_vi { "Chép chữ" } else { "Copy Text" }).size(10.5))
                        .padding(Padding::from([3, 9]))
                        .style(ghost_btn_style(t, true, 999.0))
                        .on_press(Message::CopyText(res.full_text.clone())),
                ]
                .align_y(Alignment::Center),
                container(
                    text(if excerpt.is_empty() {
                        "(empty)".to_string()
                    } else {
                        excerpt
                    })
                        .font(MONO_MEDIUM)
                        .size(11.0)
                        .color(t.text_primary),
                )
                .width(Length::Fill)
                .padding(10)
                .style(inset_box_style(t)),
            ]
            .spacing(6)
            .into()
        } else {
            container(
                column![
                    text(if self.is_vi {
                        "Quét mã nguồn & văn bản tiếng Việt / Latin hoàn toàn ngoại tuyến bằng PP-OCRv5 ONNX."
                    } else {
                        "Extract code & Vietnamese / Latin text 100% offline with PP-OCRv5 ONNX."
                    })
                    .size(11.5)
                    .color(t.text_secondary),
                    row![
                        button(
                            text(if self.is_vi { "Aa Quét OCR ngay" } else { "Aa Scan OCR Now" })
                                .font(UI_SEMIBOLD)
                                .size(11.0),
                        )
                        .padding(Padding::from([6, 12]))
                        .style(primary_btn_style(t))
                        .on_press(Message::StartOverlay("ocr".into())),
                        button(
                            text(if self.is_vi { "Phòng Lab OCR" } else { "OCR Lab" })
                                .font(UI_MEDIUM)
                                .size(11.0),
                        )
                        .padding(Padding::from([6, 11]))
                        .style(ghost_btn_style(t, false, 999.0))
                        .on_press(Message::SelectTab(StudioTab::OcrLab)),
                    ]
                    .spacing(6),
                ]
                .spacing(8),
            )
            .width(Length::Fill)
            .padding(11)
            .style(inset_box_style(t))
            .into()
        };

        let fts5_footer = container(
            row![
                column![
                    text("FTS5 INSTANT LIBRARY")
                        .font(MONO_BOLD)
                        .size(9.5)
                        .color(t.text_muted),
                    text(format!(
                        "{} Indexed · {} Pins",
                        self.library_stats.total_items,
                        self.pin_windows.len()
                    ))
                    .font(UI_SEMIBOLD)
                    .size(12.5)
                    .color(t.text_primary),
                ]
                .spacing(2)
                .width(Length::Fill),
                button(
                    text("Ctrl+K Search")
                        .font(MONO_BOLD)
                        .size(10.5),
                )
                .padding(Padding::from([6, 11]))
                .style(ghost_btn_style(t, true, 999.0))
                .on_press(Message::ToggleCommandPalette),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding(Padding::from([10, 12]))
        .style(inset_box_style(t));

        let ocr_library_bento = container(
            column![
                row![
                    column![
                        text("LASER PP-OCRV5 OFFLINE ONNX")
                            .font(MONO_BOLD)
                            .size(9.5)
                            .color(t.accent_text),
                        text(if self.is_vi {
                            "Trích xuất chữ & Mã nguồn"
                        } else {
                            "Last Extracted Code & Text"
                        })
                        .font(DISPLAY_SEMIBOLD)
                        .size(14.5)
                        .color(t.text_primary),
                    ]
                    .spacing(2),
                    Space::new().width(Length::Fill),
                    container(
                        text(ocr_pill_txt)
                            .font(MONO_BOLD)
                            .size(9.5)
                            .color(if ocr_ready_ok { t.ok_text } else { t.warn_text }),
                    )
                    .padding(Padding::from([3, 8]))
                    .style(badge_pill_style(
                        if ocr_ready_ok { t.ok_bg } else { t.warn_bg },
                        if ocr_ready_ok { t.ok } else { t.warn },
                        if ocr_ready_ok { t.ok_text } else { t.warn_text },
                    )),
                ]
                .align_y(Alignment::Center),
                ocr_preview_box,
                fts5_footer,
            ]
            .spacing(10),
        )
        .width(Length::FillPortion(4))
        .padding(16)
        .style(bento_card_style(t));

        let lower_bento_deck = row![recent_gallery_bento, ocr_library_bento]
            .spacing(12)
            .align_y(Alignment::Start);

        column![top_bento_tiles, utility_strip, middle_bento, lower_bento_deck]
            .spacing(12)
            .into()
    }

    // ========================================================================
    // Tab 3: Offline OCR Lab + Automatic PP-OCRv5 Downloader
    // ========================================================================

    fn view_ocr_lab(&self, t: StudioTheme) -> Element<'_, Message> {
        let (model_badge, detail_str) = match &self.ocr_status {
            Some(st) if st.onnx_ready => (
                "✓ PP-OCRv5 ONNX READY (SHA-256 VERIFIED)",
                format!(
                    "Det: OK · Rec: OK · Dict: OK · {:.1} MB · WinRT: {}",
                    st.total_size_bytes as f64 / (1024.0 * 1024.0),
                    st.winrt_languages.join(", ")
                ),
            ),
            Some(st) if st.winrt_available => (
                "WINRT OCR READY (PP-OCRv5 NOT INSTALLED)",
                format!("WinRT languages: {}", st.winrt_languages.join(", ")),
            ),
            _ => (
                "OCR MODELS MISSING",
                "Click “Download PP-OCRv5” to fetch ~12.9 MB offline Vietnamese + Latin ONNX models."
                    .into(),
            ),
        };

        let header = container(
            column![
                row![
                    column![
                        text(if self.is_vi {
                            "Phòng Lab OCR Offline (PP-OCRv5 ONNX + WinRT)"
                        } else {
                            "Offline OCR Lab (PP-OCRv5 ONNX + WinRT)"
                        })
                        .font(DISPLAY_SEMIBOLD)
                        .size(18.0)
                        .color(t.text_primary),
                        text(model_badge)
                            .font(MONO_BOLD)
                            .size(11.5)
                            .color(t.accent_text),
                        text(detail_str)
                            .font(MONO_MEDIUM)
                            .size(10.5)
                            .color(t.text_muted),
                    ]
                    .spacing(4)
                    .width(Length::Fill),
                    button(
                        text(if self.ocr_downloading {
                            "Downloading..."
                        } else if self.is_vi {
                            "⬇ Tải model PP-OCRv5"
                        } else {
                            "⬇ Download PP-OCRv5"
                        })
                        .font(UI_SEMIBOLD)
                        .size(12.0),
                    )
                    .padding(Padding::from([9, 14]))
                    .style(primary_btn_style(t))
                    .on_press(Message::DownloadOcrModels),
                    button(
                        text(if self.is_vi { "Nhập ONNX..." } else { "Import ONNX" }).size(11.5),
                    )
                    .padding(Padding::from([9, 12]))
                    .style(ghost_btn_style(t, false, 9.0))
                    .on_press(Message::ImportOcrModels),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
                row![
                    button(
                        text(if self.ocr_busy {
                            "Scanning..."
                        } else if self.is_vi {
                            "Quét vùng màn hình (Overlay)"
                        } else {
                            "Scan Screen Region"
                        })
                        .font(UI_SEMIBOLD)
                        .size(12.0),
                    )
                    .padding(Padding::from([8, 14]))
                    .style(primary_btn_style(t))
                    .on_press(Message::StartOverlay("ocr".into())),
                    button(
                        text(if self.is_vi {
                            "Quét ảnh mới nhất"
                        } else {
                            "Scan Latest Capture"
                        })
                        .font(UI_SEMIBOLD)
                        .size(12.0),
                    )
                    .padding(Padding::from([8, 14]))
                    .style(ghost_btn_style(t, true, 9.0))
                    .on_press(Message::RunOcrOnLatest),
                    button(
                        text(format!("Engine: {}", self.settings.ocr.engine))
                            .font(MONO_MEDIUM)
                            .size(11.0),
                    )
                    .padding(Padding::from([8, 10]))
                    .style(ghost_btn_style(t, false, 9.0))
                    .on_press(Message::CycleOcrEngine),
                    button(
                        text(format!("Lang: {}", self.settings.ocr.language))
                            .font(MONO_MEDIUM)
                            .size(11.0),
                    )
                    .padding(Padding::from([8, 10]))
                    .style(ghost_btn_style(t, false, 9.0))
                    .on_press(Message::CycleOcrLanguage),
                    button(
                        text(if self.settings.ocr.auto_copy {
                            "Auto-Copy: ON"
                        } else {
                            "Auto-Copy: OFF"
                        })
                        .size(11.0),
                    )
                    .padding(Padding::from([8, 10]))
                    .style(ghost_btn_style(t, self.settings.ocr.auto_copy, 9.0))
                    .on_press(Message::ToggleOcrAutoCopy),
                    button(
                        text(if self.settings.ocr.preserve_code_indent {
                            "Code Indent: ON"
                        } else {
                            "Code Indent: OFF"
                        })
                        .size(11.0),
                    )
                    .padding(Padding::from([8, 10]))
                    .style(ghost_btn_style(t, self.settings.ocr.preserve_code_indent, 9.0))
                    .on_press(Message::ToggleOcrPreserveIndent),
                    button(text("↻").size(12.0))
                        .padding(Padding::from([8, 10]))
                        .style(ghost_btn_style(t, false, 9.0))
                        .on_press(Message::RefreshOcrStatus),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            ]
            .spacing(12),
        )
        .width(Length::Fill)
        .padding(18)
        .style(bento_card_style(t));

        let result_card = if let Some(res) = &self.last_ocr {
            container(
                column![
                    row![
                        text(format!(
                            "{} · {} ms · {} blocks",
                            res.engine,
                            res.elapsed_ms,
                            res.blocks.len()
                        ))
                        .font(MONO_MEDIUM)
                        .size(11.5)
                        .color(t.accent_text),
                        Space::new().width(Length::Fill),
                        button(
                            text(if self.is_vi { "Sao chép toàn bộ" } else { "Copy All" })
                                .font(UI_SEMIBOLD)
                                .size(11.5),
                        )
                        .padding(Padding::from([6, 12]))
                        .style(ghost_btn_style(t, true, 9.0))
                        .on_press(Message::CopyText(res.full_text.clone())),
                    ]
                    .align_y(Alignment::Center),
                    container(
                        text(&res.full_text)
                            .font(MONO_MEDIUM)
                            .size(12.5)
                            .color(t.text_primary),
                    )
                    .width(Length::Fill)
                    .padding(14)
                    .style(inset_box_style(t)),
                ]
                .spacing(12),
            )
            .width(Length::Fill)
            .padding(18)
            .style(bento_card_style(t))
        } else {
            container(
                text(if self.is_vi {
                    "Chưa có kết quả OCR. Nhấn “Quét vùng màn hình” (Ctrl+Shift+O) hoặc tải model PP-OCRv5 bên trên."
                } else {
                    "No OCR result yet. Trigger “Scan Screen Region” (Ctrl+Shift+O) or download PP-OCRv5 models above."
                })
                .font(UI_REGULAR)
                .size(12.5)
                .color(t.text_muted),
            )
            .width(Length::Fill)
            .padding(20)
            .style(bento_card_style(t))
        };

        column![header, result_card].spacing(12).into()
    }

    // ========================================================================
    // Tab 5: FTS5 Library & Video Trimmer
    // ========================================================================

    fn view_library(&self, t: StudioTheme) -> Element<'_, Message> {
        let stats_row = row![
            bento_stat_tile(t, self.library_stats.total_items.to_string(), "TOTAL ITEMS"),
            bento_stat_tile(t, self.library_stats.screenshots.to_string(), "SCREENSHOTS"),
            bento_stat_tile(t, self.library_stats.recordings.to_string(), "RECORDINGS / GIF"),
            bento_stat_tile(t, self.library_stats.ocr_indexed.to_string(), "FTS5 OCR INDEXED"),
            bento_stat_tile(
                t,
                format!("{:.1} MB", self.library_stats.total_bytes as f64 / (1024.0 * 1024.0)),
                "LIBRARY SIZE",
            ),
        ]
        .spacing(10);

        let search_bar = container(
            row![
                text_input(
                    if self.is_vi {
                        "Tìm trong ảnh chụp & văn bản OCR không dấu (SQLite FTS5)..."
                    } else {
                        "Search captures & indexed OCR text (SQLite FTS5)..."
                    },
                    &self.library_search,
                )
                .on_input(Message::SearchLibraryChanged)
                .padding(Padding::from([9, 12]))
                .style(glass_input_style(t)),
                button(text("All").size(11.0))
                    .padding(Padding::from([8, 10]))
                    .style(ghost_btn_style(t, self.library_kind_filter.is_none(), 8.0))
                    .on_press(Message::FilterKind(None)),
                button(text("Img").size(11.0))
                    .padding(Padding::from([8, 10]))
                    .style(ghost_btn_style(
                        t,
                        self.library_kind_filter.as_deref() == Some("screenshot"),
                        8.0,
                    ))
                    .on_press(Message::FilterKind(Some("screenshot".into()))),
                button(text("Scroll").size(11.0))
                    .padding(Padding::from([8, 10]))
                    .style(ghost_btn_style(
                        t,
                        self.library_kind_filter.as_deref() == Some("scroll"),
                        8.0,
                    ))
                    .on_press(Message::FilterKind(Some("scroll".into()))),
                button(text("Video").size(11.0))
                    .padding(Padding::from([8, 10]))
                    .style(ghost_btn_style(
                        t,
                        self.library_kind_filter.as_deref() == Some("recording"),
                        8.0,
                    ))
                    .on_press(Message::FilterKind(Some("recording".into()))),
                button(
                    text(if self.favorites_only { "★ Fav" } else { "☆ Fav" })
                        .font(UI_MEDIUM)
                        .size(11.5),
                )
                .padding(Padding::from([8, 11]))
                .style(ghost_btn_style(t, self.favorites_only, 8.0))
                .on_press(Message::ToggleFavoritesFilter),
                button(text("↻").size(12.0))
                    .padding(Padding::from([8, 10]))
                    .style(ghost_btn_style(t, false, 8.0))
                    .on_press(Message::RefreshLibrary),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding(14)
        .style(bento_card_style(t));

        let mut col = column![stats_row, search_bar].spacing(12);

        // Inline Video Trimmer Panel (when a video recording is selected for trimming/GIF export)
        if let Some(ref tr) = self.trimmer {
            let mut trim_col = column![
                row![
                    section_heading(
                        t,
                        if self.is_vi {
                            "TRÌNH CẮT VIDEO & XUẤT GIF 2-PASS / ANIMATED WEBP"
                        } else {
                            "VIDEO TRIMMER & 2-PASS GIF / ANIMATED WEBP EXPORTER"
                        },
                    ),
                    Space::new().width(Length::Fill),
                    button(text("✕").size(11.0))
                        .padding(Padding::from([4, 8]))
                        .style(ghost_btn_style(t, false, 7.0))
                        .on_press(Message::CloseTrimmer),
                ]
                .align_y(Alignment::Center),
                text(format!("{} ({}×{})", tr.record.title, tr.record.width, tr.record.height))
                    .font(MONO_MEDIUM)
                    .size(11.5)
                    .color(t.accent_text),
                row![
                    text("Start (s):").size(11.5).color(t.text_secondary),
                    text_input("0.0", &tr.start_sec)
                        .on_input(Message::TrimmerStartChanged)
                        .width(Length::Fixed(72.0))
                        .padding(Padding::from([5, 8]))
                        .style(glass_input_style(t)),
                    text("End (s):").size(11.5).color(t.text_secondary),
                    text_input("10.0", &tr.end_sec)
                        .on_input(Message::TrimmerEndChanged)
                        .width(Length::Fixed(72.0))
                        .padding(Padding::from([5, 8]))
                        .style(glass_input_style(t)),
                    button(
                        text(format!("Format: {}", tr.format.to_uppercase()))
                            .font(MONO_BOLD)
                            .size(11.0),
                    )
                    .padding(Padding::from([6, 10]))
                    .style(ghost_btn_style(t, true, 8.0))
                    .on_press(Message::TrimmerCycleFormat),
                    button(text(format!("{} FPS", tr.gif_fps)).font(MONO_MEDIUM).size(11.0))
                        .padding(Padding::from([6, 10]))
                        .style(ghost_btn_style(t, false, 8.0))
                        .on_press(Message::TrimmerCycleGifFps),
                    button(text(format!("Max {}px", tr.gif_width)).font(MONO_MEDIUM).size(11.0))
                        .padding(Padding::from([6, 10]))
                        .style(ghost_btn_style(t, false, 8.0))
                        .on_press(Message::TrimmerCycleGifWidth),
                    Space::new().width(Length::Fill),
                    if tr.exporting {
                        Element::from(
                            button(text("Cancel").size(11.5))
                                .padding(Padding::from([7, 12]))
                                .style(ghost_btn_style(t, true, 8.0))
                                .on_press(Message::CancelTrimExport),
                        )
                    } else {
                        Element::from(
                            button(
                                text(if self.is_vi { "Xuất video" } else { "Export Clip" })
                                    .font(UI_SEMIBOLD)
                                    .size(11.5),
                            )
                            .padding(Padding::from([7, 14]))
                            .style(primary_btn_style(t))
                            .on_press(Message::StartTrimExport),
                        )
                    },
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            ]
            .spacing(8);

            if tr.exporting || tr.progress_pct > 0.0 {
                trim_col = trim_col.push(
                    progress_bar(0.0..=100.0, tr.progress_pct)
                        .girth(7)
                        .style(glass_progress_style(t)),
                );
            }
            col = col.push(
                container(trim_col)
                    .width(Length::Fill)
                    .padding(14)
                    .style(bento_card_style(t)),
            );
        }

        let mut list = column![].spacing(8);
        if self.library_items.is_empty() {
            list = list.push(
                text(if self.is_vi {
                    "Thư viện chưa có mục nào phù hợp."
                } else {
                    "No captures matched the query."
                })
                .font(UI_REGULAR)
                .size(12.5)
                .color(t.text_muted),
            );
        } else {
            for item in &self.library_items {
                let is_video = item.kind == "recording" || item.kind == "gif";
                let ocr_snippet = if !item.ocr_text.trim().is_empty() {
                    let s: String = item.ocr_text.trim().chars().take(68).collect();
                    format!(" · OCR: {s}")
                } else {
                    String::new()
                };
                let mut actions = row![
                    button(text(if item.is_favorite { "★" } else { "☆" }).size(12.0))
                        .padding(Padding::from([5, 8]))
                        .style(ghost_btn_style(t, item.is_favorite, 7.0))
                        .on_press(Message::ToggleCaptureFavorite(item.id.clone(), item.is_favorite)),
                ]
                .spacing(4)
                .align_y(Alignment::Center);

                if is_video {
                    actions = actions
                        .push(
                            button(text(if self.is_vi { "Cắt / GIF" } else { "Trim/GIF" }).size(11.0))
                                .padding(Padding::from([5, 9]))
                                .style(ghost_btn_style(t, true, 7.0))
                                .on_press(Message::OpenTrimmer(item.clone())),
                        )
                        .push(
                            button(text(if self.is_vi { "Phát" } else { "Play" }).size(11.0))
                                .padding(Padding::from([5, 9]))
                                .style(ghost_btn_style(t, false, 7.0))
                                .on_press(Message::OpenExternalFile(item.file_path.clone())),
                        );
                } else {
                    actions = actions
                        .push(
                            button(text("Studio").size(11.0))
                                .padding(Padding::from([5, 9]))
                                .style(ghost_btn_style(t, true, 7.0))
                                .on_press(Message::OpenCaptureInStudio(item.clone())),
                        )
                        .push(
                            button(text(if self.is_vi { "Ghim" } else { "Pin" }).size(11.0))
                                .padding(Padding::from([5, 9]))
                                .style(ghost_btn_style(t, false, 7.0))
                                .on_press(Message::PinCaptureRecord(item.clone())),
                        )
                        .push(
                            button(text(if self.is_vi { "Chép" } else { "Copy" }).size(11.0))
                                .padding(Padding::from([5, 9]))
                                .style(ghost_btn_style(t, false, 7.0))
                                .on_press(Message::CopyCaptureImage(item.file_path.clone())),
                        )
                        .push(
                            button(text("OCR").font(MONO_BOLD).size(10.5))
                                .padding(Padding::from([5, 8]))
                                .style(ghost_btn_style(t, false, 7.0))
                                .on_press(Message::RunOcrOnRecord(item.clone())),
                        );
                }

                actions = actions
                    .push(
                        button(text("📂").size(11.0))
                            .padding(Padding::from([5, 8]))
                            .style(ghost_btn_style(t, false, 7.0))
                            .on_press(Message::RevealInExplorer(item.file_path.clone())),
                    )
                    .push(
                        button(text("✕").size(11.0))
                            .padding(Padding::from([5, 8]))
                            .style(ghost_btn_style(t, false, 7.0))
                            .on_press(Message::DeleteCapture(item.id.clone())),
                    );

                list = list.push(
                    container(
                        row![
                            column![
                                text(&item.title)
                                    .font(UI_SEMIBOLD)
                                    .size(13.0)
                                    .color(t.text_primary),
                                text(format!(
                                    "{} · {}×{} · {:.1} KB{}",
                                    item.kind.to_uppercase(),
                                    item.width,
                                    item.height,
                                    item.file_size_bytes as f64 / 1024.0,
                                    ocr_snippet
                                ))
                                .font(MONO_MEDIUM)
                                .size(10.5)
                                .color(t.text_muted),
                            ]
                            .spacing(2)
                            .width(Length::Fill),
                            actions,
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center),
                    )
                    .padding(11)
                    .style(inset_box_style(t)),
                );
            }
        }

        col.push(
            container(list)
                .width(Length::Fill)
                .padding(16)
                .style(bento_card_style(t)),
        )
        .into()
    }

    // ========================================================================
    // Tab 6: Settings, Global Hotkeys, Auto-Download PP-OCRv5 + FFmpeg & Updater
    // ========================================================================

    fn view_settings(&self, t: StudioTheme) -> Element<'_, Message> {
        // Card 1: General & Capture Settings
        let general_card = container(
            column![
                section_heading(
                    t,
                    if self.is_vi {
                        "CẤU HÌNH CHUNG & HỆ THỐNG KHAY (SYSTEM TRAY)"
                    } else {
                        "GENERAL & SYSTEM TRAY SETTINGS"
                    },
                ),
                row![
                    text(format!("Save Dir: {}", self.settings.save_dir))
                        .font(MONO_MEDIUM)
                        .size(11.5)
                        .color(t.text_secondary)
                        .width(Length::Fill),
                    button(text(if self.is_vi { "Chọn thư mục" } else { "Browse" }).size(11.5))
                        .padding(Padding::from([7, 12]))
                        .style(ghost_btn_style(t, false, 8.0))
                        .on_press(Message::PickSaveDir),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
                row![
                    button(
                        text(format!("Format: {}", self.settings.image_format.to_uppercase()))
                            .font(MONO_MEDIUM)
                            .size(11.5),
                    )
                    .padding(Padding::from([7, 12]))
                    .style(ghost_btn_style(t, true, 8.0))
                    .on_press(Message::CycleImageFormat),
                    button(
                        text(if self.settings.auto_copy_screenshot {
                            "Auto-Copy: ON"
                        } else {
                            "Auto-Copy: OFF"
                        })
                        .size(11.5),
                    )
                    .padding(Padding::from([7, 12]))
                    .style(ghost_btn_style(t, self.settings.auto_copy_screenshot, 8.0))
                    .on_press(Message::ToggleAutoCopy),
                    button(
                        text(if self.settings.open_studio_after_capture {
                            "Open Studio: ON"
                        } else {
                            "Open Studio: OFF"
                        })
                        .size(11.5),
                    )
                    .padding(Padding::from([7, 12]))
                    .style(ghost_btn_style(t, self.settings.open_studio_after_capture, 8.0))
                    .on_press(Message::ToggleOpenStudioAfterCapture),
                    button(
                        text(if self.settings.ocr.auto_index_captures {
                            "Auto OCR FTS5: ON"
                        } else {
                            "Auto OCR FTS5: OFF"
                        })
                        .size(11.5),
                    )
                    .padding(Padding::from([7, 12]))
                    .style(ghost_btn_style(t, self.settings.ocr.auto_index_captures, 8.0))
                    .on_press(Message::ToggleOcrAutoIndex),
                ]
                .spacing(8),
                row![
                    button(
                        text(if self.settings.minimize_to_tray {
                            "Minimize to Tray: ON"
                        } else {
                            "Minimize to Tray: OFF"
                        })
                        .size(11.5),
                    )
                    .padding(Padding::from([7, 12]))
                    .style(ghost_btn_style(t, self.settings.minimize_to_tray, 8.0))
                    .on_press(Message::ToggleMinimizeToTray),
                    button(
                        text(if self.settings.launch_at_startup {
                            "Start with Windows: ON"
                        } else {
                            "Start with Windows: OFF"
                        })
                        .size(11.5),
                    )
                    .padding(Padding::from([7, 12]))
                    .style(ghost_btn_style(t, self.settings.launch_at_startup, 8.0))
                    .on_press(Message::ToggleLaunchAtStartup),
                    button(
                        text(if self.settings.recorder.show_click_effects {
                            "Input Click Ripples: ON"
                        } else {
                            "Input Click Ripples: OFF"
                        })
                        .size(11.5),
                    )
                    .padding(Padding::from([7, 12]))
                    .style(ghost_btn_style(t, self.settings.recorder.show_click_effects, 8.0))
                    .on_press(Message::ToggleClickRipplesPref),
                    button(
                        text(if self.settings.recorder.show_keystrokes {
                            "Input Keystrokes: ON"
                        } else {
                            "Input Keystrokes: OFF"
                        })
                        .size(11.5),
                    )
                    .padding(Padding::from([7, 12]))
                    .style(ghost_btn_style(t, self.settings.recorder.show_keystrokes, 8.0))
                    .on_press(Message::ToggleKeystrokesPref),
                    button(
                        text(if self.settings.recorder.hide_hud_from_capture {
                            "Hide HUD in Rec: ON"
                        } else {
                            "Hide HUD in Rec: OFF"
                        })
                        .size(11.5),
                    )
                    .padding(Padding::from([7, 12]))
                    .style(ghost_btn_style(t, self.settings.recorder.hide_hud_from_capture, 8.0))
                    .on_press(Message::ToggleHideHudPref),
                ]
                .spacing(8),
                button(
                    text(if self.is_vi { "Lưu toàn bộ cấu hình" } else { "Save All Settings" })
                        .font(UI_SEMIBOLD)
                        .size(12.0),
                )
                .padding(Padding::from([9, 18]))
                .style(primary_btn_style(t))
                .on_press(Message::SaveSettings),
            ]
            .spacing(12),
        )
        .width(Length::Fill)
        .padding(18)
        .style(bento_card_style(t));

        // Card 2: Global Win32 Hotkeys Editor
        let hk = &self.settings.hotkeys;
        let hotkey_card = container(
            column![
                row![
                    section_heading(
                        t,
                        if self.is_vi {
                            "PHÍM TẮT TOÀN CỤC (WIN32 REGISTERHOTKEY)"
                        } else {
                            "GLOBAL HOTKEYS (WIN32 REGISTERHOTKEY)"
                        },
                    ),
                    Space::new().width(Length::Fill),
                    button(
                        text(if self.is_vi { "Áp dụng ngay" } else { "Apply Hotkeys" })
                            .font(UI_SEMIBOLD)
                            .size(11.5),
                    )
                    .padding(Padding::from([6, 12]))
                    .style(ghost_btn_style(t, true, 8.0))
                    .on_press(Message::ApplyHotkeysNow),
                ]
                .align_y(Alignment::Center),
                row![
                    hotkey_input(t, "Region", &hk.capture_region, "region"),
                    hotkey_input(t, "Fullscreen", &hk.capture_fullscreen, "fullscreen"),
                    hotkey_input(t, "OCR", &hk.capture_ocr, "ocr"),
                    hotkey_input(t, "Scroll", &hk.capture_scroll, "scroll"),
                ]
                .spacing(8),
                row![
                    hotkey_input(t, "Color 8x", &hk.capture_color, "color"),
                    hotkey_input(t, "Record", &hk.record_toggle, "record"),
                    hotkey_input(t, "Pin Last", &hk.pin_last, "pin"),
                    Space::new().width(Length::Fill),
                ]
                .spacing(8),
            ]
            .spacing(10),
        )
        .width(Length::Fill)
        .padding(18)
        .style(bento_card_style(t));

        // Card 3: Automatic Component Downloaders (PP-OCRv5 ONNX + FFmpeg 7.1.1 + Virtual Camera + Ed25519 Updater)
        let (ffmpeg_badge, gpu_line, vcam_line): (String, String, String) = match &self.sys_report {
            Some(rep) => (
                if rep.ffmpeg_available {
                    format!(
                        "✓ {} · Encoders: {}",
                        rep.ffmpeg_version,
                        rep.encoders.join(", ")
                    )
                } else {
                    "FFmpeg not installed — click Download FFmpeg 7.1.1 (SHA-256 verified)".into()
                },
                format!(
                    "GPU: {} ({}) · DX12 Ready: {} · Monitors: {} · Webcams: {}",
                    rep.gpu.adapter_name,
                    rep.gpu.backend,
                    if rep.dx12_runtime_ready { "YES" } else { "NO" },
                    rep.monitors_count,
                    rep.webcams_count
                ),
                if rep.vcam_registered {
                    "✓ Virtual Camera 64-bit DirectShow Registered".into()
                } else if rep.vcam_dll_available {
                    "Virtual Camera DLL found — not registered yet".into()
                } else {
                    "Virtual Camera DLL not found in resources/".into()
                },
            ),
            None => (
                "Probing hardware & FFmpeg...".into(),
                "Checking DX12 GPU...".into(),
                "Checking Virtual Camera...".into(),
            ),
        };

        let ocr_line = match &self.ocr_status {
            Some(st) if st.onnx_ready => format!(
                "✓ PP-OCRv5 ONNX Ready ({:.1} MB) · WinRT: {}",
                st.total_size_bytes as f64 / (1024.0 * 1024.0),
                if st.winrt_available { "YES" } else { "NO" }
            ),
            _ => "PP-OCRv5 ONNX Missing — click Download PP-OCRv5 (~12.9 MB, SHA-256)".into(),
        };

        let mut components_col = column![
            row![
                section_heading(
                    t,
                    if self.is_vi {
                        "TẢI TỰ ĐỘNG PP-OCRV5 · FFMPEG 7.1.1 · VIRTUAL CAM · CẬP NHẬT ED25519"
                    } else {
                        "AUTO-DOWNLOAD PP-OCRV5 · FFMPEG 7.1.1 · VIRTUAL CAM · ED25519 UPDATER"
                    },
                ),
                Space::new().width(Length::Fill),
                button(text("↻ Probe").size(11.0))
                    .padding(Padding::from([5, 10]))
                    .style(ghost_btn_style(t, false, 8.0))
                    .on_press(Message::RefreshSystemReport),
            ]
            .align_y(Alignment::Center),
            text(gpu_line)
                .font(MONO_MEDIUM)
                .size(11.0)
                .color(t.accent_text),
            // FFmpeg row
            container(
                column![
                    row![
                        column![
                            text("FFMPEG 7.1.1 (RECORDING · BROADCAST · TRIMMER/GIF)")
                                .font(MONO_BOLD)
                                .size(10.5)
                                .color(t.text_primary),
                            text(ffmpeg_badge).size(11.5).color(t.text_secondary),
                        ]
                        .spacing(2)
                        .width(Length::Fill),
                        button(
                            text(if self.ffmpeg_busy {
                                "Downloading..."
                            } else if self.is_vi {
                                "⬇ Tải FFmpeg 7.1.1 tự động"
                            } else {
                                "⬇ Download FFmpeg 7.1.1"
                            })
                            .font(UI_SEMIBOLD)
                            .size(11.5),
                        )
                        .padding(Padding::from([7, 12]))
                        .style(primary_btn_style(t))
                        .on_press(Message::DownloadFfmpeg),
                        button(text(if self.is_vi { "Chọn ffmpeg.exe" } else { "Import .exe" }).size(11.0))
                            .padding(Padding::from([7, 10]))
                            .style(ghost_btn_style(t, false, 8.0))
                            .on_press(Message::ImportFfmpegExe),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                    if let Some(ref prog) = self.ffmpeg_progress {
                        Element::from(
                            column![
                                text(&prog.message)
                                    .font(MONO_MEDIUM)
                                    .size(10.5)
                                    .color(t.accent_text),
                                progress_bar(0.0..=100.0, prog.percent)
                                    .girth(6)
                                    .style(glass_progress_style(t)),
                            ]
                            .spacing(4),
                        )
                    } else {
                        Element::from(Space::new().height(0))
                    },
                ]
                .spacing(6),
            )
            .padding(12)
            .style(inset_box_style(t)),
            // PP-OCRv5 row
            container(
                row![
                    column![
                        text("PP-OCRV5 OFFLINE ONNX (VIETNAMESE + LATIN)")
                            .font(MONO_BOLD)
                            .size(10.5)
                            .color(t.text_primary),
                        text(ocr_line).size(11.5).color(t.text_secondary),
                    ]
                    .spacing(2)
                    .width(Length::Fill),
                    button(
                        text(if self.ocr_downloading {
                            "Downloading..."
                        } else if self.is_vi {
                            "⬇ Tải PP-OCRv5 tự động"
                        } else {
                            "⬇ Download PP-OCRv5"
                        })
                        .font(UI_SEMIBOLD)
                        .size(11.5),
                    )
                    .padding(Padding::from([7, 12]))
                    .style(primary_btn_style(t))
                    .on_press(Message::DownloadOcrModels),
                    button(text(if self.is_vi { "Nhập ONNX" } else { "Import ONNX" }).size(11.0))
                        .padding(Padding::from([7, 10]))
                        .style(ghost_btn_style(t, false, 8.0))
                        .on_press(Message::ImportOcrModels),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .padding(12)
            .style(inset_box_style(t)),
            // Virtual Cam + Ed25519 Updater row
            container(
                row![
                    column![
                        text("DIRECTSHOW VIRTUAL CAMERA & ED25519 AUTO-UPDATER")
                            .font(MONO_BOLD)
                            .size(10.5)
                            .color(t.text_primary),
                        text(vcam_line).size(11.5).color(t.text_secondary),
                    ]
                    .spacing(2)
                    .width(Length::Fill),
                    button(
                        text(if self.is_vi { "Đăng ký VCam" } else { "Register VCam" })
                            .size(11.0),
                    )
                    .padding(Padding::from([7, 10]))
                    .style(ghost_btn_style(t, false, 8.0))
                    .on_press(Message::BroadcastEvent(BroadcastMsg::RegisterVcamDriver)),
                    button(
                        text(if self.update_busy {
                            "Checking..."
                        } else if self.is_vi {
                            "Kiểm tra cập nhật"
                        } else {
                            "Check Updates"
                        })
                        .size(11.0),
                    )
                    .padding(Padding::from([7, 10]))
                    .style(ghost_btn_style(t, true, 8.0))
                    .on_press(Message::CheckForUpdates),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .padding(12)
            .style(inset_box_style(t)),
        ]
        .spacing(10);

        if let Some(ref uc) = self.update_check {
            if uc.available {
                components_col = components_col.push(
                    container(
                        row![
                            text(format!(
                                "New release v{} available!",
                                uc.latest_version.as_deref().unwrap_or("?")
                            ))
                            .font(UI_SEMIBOLD)
                            .size(12.0)
                            .color(t.ok_text)
                            .width(Length::Fill),
                            button(
                                text(if self.is_vi {
                                    "Tải & Cài đặt (Ed25519)"
                                } else {
                                    "Download & Install"
                                })
                                .font(UI_SEMIBOLD)
                                .size(11.5),
                            )
                            .padding(Padding::from([7, 12]))
                            .style(primary_btn_style(t))
                            .on_press(Message::InstallNativeUpdate),
                        ]
                        .align_y(Alignment::Center),
                    )
                    .padding(10)
                    .style(inset_box_style(t)),
                );
            }
        }
        if let Some(ref up) = self.update_progress {
            components_col = components_col.push(
                column![
                    text(&up.message)
                        .font(MONO_MEDIUM)
                        .size(10.5)
                        .color(t.accent_text),
                    progress_bar(0.0..=100.0, up.percent)
                        .girth(6)
                        .style(glass_progress_style(t)),
                ]
                .spacing(4),
            );
        }

        let components_card = container(components_col)
            .width(Length::Fill)
            .padding(18)
            .style(bento_card_style(t));

        let is_clear = matches!(self.glass.blur_mode, BackdropBlurMode::ClearGlass);
        let preset_label = if self.is_vi {
            LayoutPreset::SpatialBento.label_vi()
        } else {
            LayoutPreset::SpatialBento.label_en()
        };
        let mut mode_row = row![].spacing(6).align_y(Alignment::Center);
        for mode in ThemeMode::ALL {
            mode_row = mode_row.push(
                button(text(mode.short_label()).font(MONO_MEDIUM).size(11.0))
                    .padding(Padding::from([6, 10]))
                    .style(ghost_btn_style(t, self.theme_mode == mode, 9.0))
                    .on_press(Message::SetThemeMode(mode)),
            );
        }
        let vision_glass_card = container(
            column![
                row![
                    section_heading(
                        t,
                        if self.is_vi {
                            "GIAO DIỆN VISIONOS & KÍNH MỜ XUYÊN THẤU (DASHBOARD)"
                        } else {
                            "VISIONOS FLOATING DOCK & SEE-THROUGH GLASS (DASHBOARD)"
                        },
                    ),
                    Space::new().width(Length::Fill),
                    container(
                        text(format!("v3.2 · {preset_label}"))
                            .font(MONO_BOLD)
                            .size(10.0)
                            .color(t.accent_text),
                    )
                    .padding(Padding::from([3, 9]))
                    .style(badge_pill_style(t.accent_soft, t.accent_border, t.accent_text)),
                ]
                .align_y(Alignment::Center),
                mode_row,
                row![
                    button(
                        text(if self.is_vi { "Siêu trong" } else { "Ultra Clear" })
                            .font(UI_MEDIUM)
                            .size(11.5),
                    )
                    .padding(Padding::from([6, 11]))
                    .style(ghost_btn_style(t, is_clear, 9.0))
                    .on_press(Message::ApplyGlassSettings(GlassSettings::clear())),
                    button(
                        text(if self.is_vi { "Cân bằng" } else { "Balanced" })
                            .font(UI_MEDIUM)
                            .size(11.5),
                    )
                    .padding(Padding::from([6, 11]))
                    .style(ghost_btn_style(
                        t,
                        !is_clear && (self.glass.backdrop_frost - 0.24).abs() < 0.05,
                        9.0,
                    ))
                    .on_press(Message::ApplyGlassSettings(GlassSettings::balanced())),
                    button(
                        text(if self.is_vi { "Mờ sâu" } else { "Deep Frosted" })
                            .font(UI_MEDIUM)
                            .size(11.5),
                    )
                    .padding(Padding::from([6, 11]))
                    .style(ghost_btn_style(
                        t,
                        !is_clear && self.glass.backdrop_frost > 0.55,
                        9.0,
                    ))
                    .on_press(Message::ApplyGlassSettings(GlassSettings::frosted())),
                    Space::new().width(Length::Fill),
                    button(
                        text(if is_clear {
                            "ClearGlass (0-Blur)"
                        } else {
                            "Win11 Acrylic"
                        })
                        .font(MONO_MEDIUM)
                        .size(11.0),
                    )
                    .padding(Padding::from([6, 11]))
                    .style(ghost_btn_style(t, true, 9.0))
                    .on_press(Message::SetBackdropBlurMode(self.glass.blur_mode.toggle())),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
                row![
                    text(if self.is_vi { "Độ mờ nền xuyên thấu:" } else { "Backdrop Frost:" })
                        .font(UI_MEDIUM)
                        .size(12.0)
                        .color(t.text_secondary)
                        .width(Length::Fixed(160.0)),
                    slider(
                        0.0_f32..=1.0_f32,
                        self.glass.backdrop_frost,
                        Message::SetBackdropFrost,
                    )
                    .step(0.01_f32)
                    .width(Length::Fill)
                    .style(glass_slider_style(t)),
                    text(format!("{}%", (self.glass.backdrop_frost * 100.0).round() as u32))
                        .font(MONO_BOLD)
                        .size(11.0)
                        .color(t.accent_text)
                        .width(Length::Fixed(42.0)),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
                row![
                    text(if self.is_vi { "Độ mờ menu mở rộng:" } else { "Expanded Menu Frost:" })
                        .font(UI_MEDIUM)
                        .size(12.0)
                        .color(t.text_secondary)
                        .width(Length::Fixed(160.0)),
                    slider(
                        0.65_f32..=0.98_f32,
                        self.glass.menu_expanded_frost,
                        Message::SetMenuExpandedFrost,
                    )
                    .step(0.01_f32)
                    .width(Length::Fill)
                    .style(glass_slider_style(t)),
                    text(format!(
                        "{}%",
                        (self.glass.menu_expanded_frost * 100.0).round() as u32
                    ))
                    .font(MONO_BOLD)
                    .size(11.0)
                    .color(t.ok_text)
                    .width(Length::Fixed(42.0)),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            ]
            .spacing(10),
        )
        .width(Length::Fill)
        .padding(18)
        .style(bento_card_style(t));

        column![
            vision_glass_card,
            general_card,
            hotkey_card,
            components_card,
            container(crafted_by_badge(t, self.is_vi))
                .width(Length::Fill)
                .align_x(iced::alignment::Horizontal::Center),
        ]
        .spacing(12)
        .into()
    }

    #[allow(dead_code)]
    fn view_glass_settings_popover(&self, t: StudioTheme) -> Element<'_, Message> {
        let is_clear = matches!(self.glass.blur_mode, BackdropBlurMode::ClearGlass);
        let presets = [
            (
                GlassSettings::clear(),
                if self.is_vi { "Siêu trong" } else { "Ultra Clear" },
            ),
            (
                GlassSettings::balanced(),
                if self.is_vi { "Cân bằng" } else { "Balanced" },
            ),
            (
                GlassSettings::frosted(),
                if self.is_vi { "Mờ sâu" } else { "Deep Frosted" },
            ),
        ];
        let mut preset_row = row![].spacing(6).align_y(Alignment::Center);
        for (preset, label) in presets {
            let active = self.glass.blur_mode == preset.blur_mode
                && (self.glass.backdrop_frost - preset.backdrop_frost).abs() < 0.03;
            preset_row = preset_row.push(
                button(text(label).font(UI_SEMIBOLD).size(11.0))
                    .width(Length::Fill)
                    .padding(Padding::from([6, 8]))
                    .style(ghost_btn_style(t, active, 10.0))
                    .on_press(Message::ApplyGlassSettings(preset)),
            );
        }

        let card = container(
            column![
                row![
                    text(if self.is_vi {
                        "Chỉnh kính VisionOS"
                    } else {
                        "VisionOS Glass Settings"
                    })
                    .font(UI_SEMIBOLD)
                    .size(13.0)
                    .color(t.text_primary),
                    Space::new().width(Length::Fill),
                    container(
                        text(self.backdrop_status.label())
                            .font(MONO_MEDIUM)
                            .size(9.5)
                            .color(t.ok_text),
                    )
                    .padding(Padding::from([2, 7]))
                    .style(badge_pill_style(t.ok_bg, t.ok, t.ok_text)),
                    button(text("✕").size(10.5))
                        .padding(Padding::from([3, 7]))
                        .style(ghost_btn_style(t, false, 8.0))
                        .on_press(Message::ToggleGlassPanel),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
                preset_row,
                row![
                    text(if self.is_vi {
                        "Độ mờ nền xuyên thấu"
                    } else {
                        "Backdrop Frost"
                    })
                    .font(UI_MEDIUM)
                    .size(11.5)
                    .color(t.text_secondary),
                    Space::new().width(Length::Fill),
                    text(format!("{}%", (self.glass.backdrop_frost * 100.0).round() as u32))
                        .font(MONO_BOLD)
                        .size(11.0)
                        .color(t.accent_text),
                ],
                slider(
                    0.0_f32..=1.0_f32,
                    self.glass.backdrop_frost,
                    Message::SetBackdropFrost,
                )
                .step(0.01_f32)
                .style(glass_slider_style(t)),
                row![
                    text(if self.is_vi {
                        "Độ mờ menu mở rộng"
                    } else {
                        "Expanded Menu Frost"
                    })
                    .font(UI_MEDIUM)
                    .size(11.5)
                    .color(t.text_secondary),
                    Space::new().width(Length::Fill),
                    text(format!(
                        "{}%",
                        (self.glass.menu_expanded_frost * 100.0).round() as u32
                    ))
                    .font(MONO_BOLD)
                    .size(11.0)
                    .color(t.ok_text),
                ],
                slider(
                    0.65_f32..=0.98_f32,
                    self.glass.menu_expanded_frost,
                    Message::SetMenuExpandedFrost,
                )
                .step(0.01_f32)
                .style(glass_slider_style(t)),
                row![
                    button(text("Win11 Acrylic").font(UI_SEMIBOLD).size(11.0))
                        .width(Length::Fill)
                        .padding(Padding::from([6, 8]))
                        .style(ghost_btn_style(t, !is_clear, 10.0))
                        .on_press(Message::SetBackdropBlurMode(BackdropBlurMode::Win11Acrylic)),
                    button(text("ClearGlass (0-Blur)").font(UI_SEMIBOLD).size(11.0))
                        .width(Length::Fill)
                        .padding(Padding::from([6, 8]))
                        .style(ghost_btn_style(t, is_clear, 10.0))
                        .on_press(Message::SetBackdropBlurMode(BackdropBlurMode::ClearGlass)),
                ]
                .spacing(8),
            ]
            .spacing(9),
        )
        .width(Length::Fixed(332.0))
        .padding(16)
        .style(bento_card_style(t));

        container(card)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::End)
            .padding(Padding {
                top: 0.0,
                right: 16.0,
                bottom: 72.0,
                left: 16.0,
            })
            .into()
    }
}

fn listen_capture_events_full(
    event: Event,
    _status: iced::event::Status,
    win_id: window::Id,
) -> Option<Message> {
    match event {
        Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => Some(Message::ModifiersChanged(m)),
        Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) => {
            Some(Message::KeyPressed(key, modifiers))
        }
        Event::Mouse(iced::mouse::Event::CursorMoved { position }) => {
            Some(Message::CursorMoved(win_id, [position.x, position.y]))
        }
        _ => None,
    }
}

fn listen_capture_events_lite(
    event: Event,
    _status: iced::event::Status,
    _win_id: window::Id,
) -> Option<Message> {
    match event {
        Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => Some(Message::ModifiersChanged(m)),
        Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) => {
            Some(Message::KeyPressed(key, modifiers))
        }
        _ => None,
    }
}

fn bento_quick_tile_style(
    t: StudioTheme,
    accent: Color,
    highlighted: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let hovered = matches!(status, button::Status::Hovered);
        let pressed = matches!(status, button::Status::Pressed);
        let border_color = if hovered || highlighted {
            Color { a: 0.75, ..accent }
        } else if t.is_lite {
            t.border_hairline
        } else {
            t.border_strong
        };
        button::Style {
            background: Some(t.cut_glass_bg(hovered || highlighted)),
            text_color: t.text_primary,
            border: Border {
                color: border_color,
                width: if hovered || highlighted { 1.25 } else { 1.0 },
                radius: 20.0.into(),
            },
            shadow: if t.is_lite || pressed {
                Shadow::default()
            } else if hovered || highlighted {
                Shadow {
                    color: Color {
                        a: if t.is_dark { 0.34 } else { 0.18 },
                        ..accent
                    },
                    offset: Vector::new(0.0, 12.0),
                    blur_radius: 28.0,
                }
            } else {
                Shadow {
                    color: Color::from_rgba(0.0, 0.0, 0.0, if t.is_dark { 0.42 } else { 0.11 }),
                    offset: Vector::new(0.0, 14.0),
                    blur_radius: 32.0,
                }
            },
            snap: true,
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn bento_capture_tile<'a>(
    t: StudioTheme,
    glyph: &'a str,
    title: String,
    subtitle: String,
    hotkey: &'a str,
    accent: Color,
    highlighted: bool,
    on_press: Message,
) -> Element<'a, Message> {
    let icon_badge = container(
        text(glyph)
            .font(MONO_BOLD)
            .size(15.0)
            .color(if highlighted {
                t.text_on_accent
            } else {
                accent
            }),
    )
    .width(Length::Fixed(34.0))
    .height(Length::Fixed(34.0))
    .align_x(iced::alignment::Horizontal::Center)
    .align_y(iced::alignment::Vertical::Center)
    .style(badge_pill_style(
        if highlighted {
            accent
        } else {
            Color {
                a: if t.is_dark { 0.22 } else { 0.15 },
                ..accent
            }
        },
        if highlighted {
            Color::from_rgba(1.0, 1.0, 1.0, 0.55)
        } else {
            Color { a: 0.48, ..accent }
        },
        if highlighted {
            t.text_on_accent
        } else {
            accent
        },
    ));

    let body = column![
        row![
            icon_badge,
            Space::new().width(Length::Fill),
            keycap(t, hotkey),
        ]
        .align_y(Alignment::Center),
        Space::new().height(4),
        text(title)
            .font(DISPLAY_SEMIBOLD)
            .size(14.5)
            .color(t.text_primary),
        text(subtitle)
            .font(UI_MEDIUM)
            .size(11.0)
            .color(t.text_secondary),
    ]
    .spacing(3)
    .width(Length::Fill);

    button(body)
        .width(Length::FillPortion(1))
        .padding(Padding::from([14, 15]))
        .style(bento_quick_tile_style(t, accent, highlighted))
        .on_press(on_press)
        .into()
}

fn bento_telemetry_cell<'a>(
    t: StudioTheme,
    label: &'a str,
    value: String,
    value_color: Color,
) -> Element<'a, Message> {
    container(
        column![
            text(label)
                .font(MONO_BOLD)
                .size(9.0)
                .color(t.text_muted),
            text(value)
                .font(MONO_MEDIUM)
                .size(11.5)
                .color(value_color),
        ]
        .spacing(2),
    )
    .width(Length::FillPortion(1))
    .padding(Padding::from([8, 10]))
    .style(inset_box_style(t))
    .into()
}

fn bento_stat_tile<'a>(
    t: StudioTheme,
    value: String,
    label: &'a str,
) -> Element<'a, Message> {
    container(
        column![
            text(label)
                .font(MONO_BOLD)
                .size(9.5)
                .color(t.text_muted),
            text(value)
                .font(MONO_BOLD)
                .size(17.5)
                .color(t.accent_text),
        ]
        .spacing(2),
    )
    .width(Length::FillPortion(1))
    .padding(Padding::from([11, 14]))
    .style(bento_card_style(t))
    .into()
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut out: String = s.chars().take(max_chars).collect();
    if s.chars().count() > max_chars {
        out.push('…');
    }
    out
}

fn shorten_path_tail(path: &str, max_chars: usize) -> String {
    let count = path.chars().count();
    if count <= max_chars {
        return path.to_string();
    }
    let tail: String = path
        .chars()
        .skip(count.saturating_sub(max_chars.saturating_sub(1)))
        .collect();
    format!("…{tail}")
}

fn hotkey_input<'a>(
    t: StudioTheme,
    label: &'a str,
    val: &'a str,
    field: &'static str,
) -> Element<'a, Message> {
    column![
        text(label)
            .font(MONO_MEDIUM)
            .size(10.5)
            .color(t.text_muted),
        text_input("Ctrl+Shift+...", val)
            .on_input(move |v| Message::UpdateHotkeyField(field.to_string(), v))
            .padding(Padding::from([6, 9]))
            .style(glass_input_style(t)),
    ]
    .spacing(3)
    .width(Length::Fill)
    .into()
}

fn empty_library_stats() -> LibraryStats {
    LibraryStats {
        total_items: 0,
        screenshots: 0,
        recordings: 0,
        ocr_indexed: 0,
        total_bytes: 0,
    }
}

fn load_library_snapshot(
    core: &CoreState,
    search: &str,
    kind: Option<&str>,
    favorites_only: bool,
) -> (Vec<CaptureRecord>, LibraryStats) {
    core.db
        .lock()
        .map(|db| {
            let q = if search.trim().is_empty() {
                None
            } else {
                Some(search.trim().to_string())
            };
            let items = db
                .list_captures(&LibraryQuery {
                    search: q,
                    kind: kind.map(|k| k.to_string()),
                    favorites_only: if favorites_only { Some(true) } else { None },
                    limit: Some(80),
                    offset: Some(0),
                })
                .unwrap_or_default();
            let stats = db.stats().unwrap_or_else(|_| empty_library_stats());
            (items, stats)
        })
        .unwrap_or_else(|_| (Vec::new(), empty_library_stats()))
}

#[allow(clippy::too_many_arguments)]
fn finalize_capture_snapshot(
    core: &CoreState,
    settings: &AppSettings,
    img: &image::RgbaImage,
    kind: &str,
    source_app: Option<String>,
    pending_studio_items: Vec<AnnotationItem>,
    open_studio: bool,
    open_pin: bool,
) -> Result<CaptureSnapshotOutput, String> {
    let record = save_rgba_as_capture(
        img,
        &core.current_save_dir(),
        &core.thumbs_dir,
        &settings.file_name_template,
        &settings.image_format,
        kind,
        source_app,
    )?;
    if let Ok(db) = core.db.lock() {
        let _ = db.insert_capture(&record);
    }
    if settings.auto_copy_screenshot {
        let _ = clipboard::copy_rgba_to_clipboard(
            img.width() as usize,
            img.height() as usize,
            img.as_raw(),
        );
    }

    let (w, h) = img.dimensions();
    let cx = w / 2;
    let cy = h / 2;
    let center_color = sample_pixel_rgba(img.as_raw(), w, h, cx, cy).ok();
    let loupe_patch = sample_loupe_patch(img.as_raw(), w, h, cx, cy, 9);
    let qr_decoded = decode_qr_from_rgba(img);

    let preview_img = if w > 960 {
        image::imageops::resize(
            img,
            960,
            ((h as f32 * 960.0 / w as f32).round() as u32).max(1),
            image::imageops::FilterType::Triangle,
        )
    } else {
        img.clone()
    };
    let (pw, ph) = preview_img.dimensions();

    Ok(CaptureSnapshotOutput {
        record,
        preview_rgba: preview_img.into_raw(),
        preview_w: pw,
        preview_h: ph,
        full_rgba: Arc::new(img.as_raw().clone()),
        full_w: w,
        full_h: h,
        center_color,
        loupe_patch,
        qr_decoded,
        pending_studio_items,
        open_studio,
        open_pin,
    })
}

fn core_event_stream() -> impl iced::futures::Stream<Item = Message> {
    iced::stream::channel(128, async |mut output| {
        let Some(mut rx) = take_core_event_rx() else {
            std::future::pending::<()>().await;
            return;
        };
        while let Some(ev) = rx.recv().await {
            if output.send(Message::CoreSignal(ev)).await.is_err() {
                break;
            }
        }
    })
}

fn platform_event_stream() -> impl iced::futures::Stream<Item = Message> {
    iced::stream::channel(64, async |mut output| {
        let Some(mut rx) = take_platform_receiver() else {
            std::future::pending::<()>().await;
            return;
        };
        while let Some(cmd) = rx.recv().await {
            if output.send(Message::PlatformSignal(cmd)).await.is_err() {
                break;
            }
        }
    })
}

pub fn next_theme_mode(mode: ThemeMode) -> ThemeMode {
    mode.next()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_9x9_loupe_patch_and_resolves_laser_cyan_indigo_modes() {
        let rgba = vec![34, 211, 238, 255].repeat(25);
        let patch = sample_loupe_patch(&rgba, 5, 5, 2, 2, 9);
        assert_eq!(patch.len(), 81);
        assert!((patch[40].r - (34.0 / 255.0)).abs() < 0.02);

        assert_eq!(
            LayoutPreset::default_for_app(AppId::MinCapture),
            LayoutPreset::SpatialBento
        );
        let dock = LayoutPreset::SpatialBento.initial_dock_state();
        assert!(!dock.pinned);

        for mode in ThemeMode::ALL {
            let st = StudioTheme::new(AppId::MinCapture, mode, None);
            assert_eq!(st.palette.app, AppId::MinCapture);
        }
    }
}
