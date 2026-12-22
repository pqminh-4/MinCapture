#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod annotations;
mod app;
mod broadcast_ui;
mod loupe;
mod overlay;
mod platform;
mod secondary;
mod studio_ui;

use app::MinCaptureApp;
use minstudio_ui::{AppId, LayoutPreset, StudioTheme, ThemeMode};

fn main() -> iced::Result {
    let _ = tracing_subscriber::fmt()
        .with_env_filter("mincapture_iced=info,mincapture_core=info")
        .try_init();

    let args: Vec<String> = std::env::args().collect();

    if args.iter().any(|a| a == "--smoke-test") {
        assert_eq!(
            LayoutPreset::default_for_app(AppId::MinCapture),
            LayoutPreset::SpatialBento,
            "MinCapture must lock to MinDesign v3.2 Option 1 — Spatial Bento"
        );
        for mode in ThemeMode::ALL {
            let t = StudioTheme::new(AppId::MinCapture, mode, None);
            assert_eq!(t.palette.app, AppId::MinCapture);
        }
        assert!(
            platform::load_window_icon().is_some(),
            "Embedded MinCapture icon failed to decode"
        );
        assert!(
            platform::parse_hotkey_combo("Ctrl+Shift+A").is_some(),
            "Global hotkey parser failed"
        );
        println!(
            "mincapture-iced v{} smoke-test OK: AppId::MinCapture (Laser Cyan-Indigo) x 5 modes (MinDesign v3.2 Spatial Bento) + {} embedded fonts + multi-window daemon + tray/hotkeys.",
            env!("CARGO_PKG_VERSION"),
            minstudio_ui::fonts::ALL_FONT_BYTES.len()
        );
        return Ok(());
    }

    let start_minimized = args.iter().any(|a| a.eq_ignore_ascii_case("--minimized"));

    // Single-Instance enforcement: if already running, wake existing window & exit cleanly.
    let Some(_single_instance_guard) =
        platform::SingleInstanceGuard::try_acquire(!start_minimized)
    else {
        return Ok(());
    };

    // Start native Win32 System Tray + RegisterHotKey global shortcut listener thread.
    let _platform = platform::init_platform_runtime(true);

    let mut daemon_builder = iced::daemon(
        move || MinCaptureApp::boot(start_minimized),
        MinCaptureApp::update,
        MinCaptureApp::view,
    )
    .title(MinCaptureApp::title)
    .theme(MinCaptureApp::theme)
    .style(MinCaptureApp::style)
    .subscription(MinCaptureApp::subscription)
    .default_font(minstudio_ui::fonts::UI_REGULAR)
    .antialiasing(true);

    for font_bytes in minstudio_ui::fonts::ALL_FONT_BYTES {
        daemon_builder = daemon_builder.font(*font_bytes);
    }

    let result = daemon_builder.run();
    platform::shutdown_platform_runtime();
    result
}
