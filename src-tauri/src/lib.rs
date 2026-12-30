pub use mincapture_core::{broadcast, capture, events, ocr, recorder, storage};
pub mod commands;
pub mod platform;
pub mod state;

use std::sync::Arc;

struct TauriEventSink(AppHandle);

impl events::CoreEventSink for TauriEventSink {
    fn emit_json(&self, event: &str, payload_json: String) {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&payload_json) {
            let _ = self.0.emit(event, val);
        }
        if event == "mincapture://broadcast-error" || event == "mincapture://recorder-state" {
            sync_tray_recording_indicator(&self.0);
        }
    }
}

pub fn tauri_event_sink(app: &AppHandle) -> events::EventSink {
    Arc::new(TauriEventSink(app.clone()))
}

use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;

use tauri::http::{header, Response, StatusCode};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, WindowEvent};
use tauri_plugin_autostart::ManagerExt as _;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use tauri_plugin_notification::NotificationExt;

use crate::platform::vibrancy;
use crate::state::AppState;
use crate::storage::settings::{AppSettings, HotkeyConfig};

const MAX_RANGE_CHUNK_BYTES: u64 = 4 * 1024 * 1024; // 4 MiB cap per range response

pub fn register_hotkeys(app: &AppHandle, config: &HotkeyConfig) -> Vec<String> {
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();
    let mut failed = Vec::new();

    let bindings = [
        (&config.capture_region, "region"),
        (&config.capture_fullscreen, "fullscreen"),
        (&config.capture_ocr, "ocr"),
        (&config.capture_scroll, "scroll"),
        (&config.capture_color, "color"),
        (&config.record_toggle, "record"),
        (&config.pin_last, "pin-last"),
    ];

    for (combo, action) in bindings {
        let trimmed = combo.trim();
        if trimmed.is_empty() {
            continue;
        }
        let action_owned = action.to_string();
        if let Err(err) = gs.on_shortcut(trimmed, move |app_handle, _shortcut, event| {
            if event.state == ShortcutState::Pressed {
                let _ = app_handle.emit("mincapture://hotkey", &action_owned);
            }
        }) {
            tracing::warn!("Failed registering global hotkey {trimmed} ({action}): {err}");
            failed.push(format!("{trimmed} ({action})"));
        }
    }

    // Register OBS-style Broadcast per-scene hotkeys and Instant Replay Buffer Save hotkey
    if let Some(state) = app.try_state::<AppState>() {
        if let Ok(proj) = state.broadcast.get_project() {
            for scene in proj.scenes {
                if let Some(hk) = scene.hotkey {
                    let trimmed = hk.trim();
                    if !trimmed.is_empty() {
                        let sid = scene.id.clone();
                        let sname = scene.name.clone();
                        if let Err(err) = gs.on_shortcut(trimmed, move |app_handle, _sc, event| {
                            if event.state == ShortcutState::Pressed {
                                let st = app_handle.state::<AppState>();
                                if let Some(updated) =
                                    st.broadcast.trigger_transition(Some(sid.clone()), false)
                                {
                                    commands::broadcast_cmd::emit_broadcast_project_sanitized(
                                        app_handle, &updated,
                                    );
                                }
                            }
                        }) {
                            tracing::warn!(
                                "Failed registering scene hotkey {trimmed} ({sname}): {err}"
                            );
                            failed.push(format!("{trimmed} ({sname})"));
                        }
                    }
                }
            }
            let replay_hk = proj.output.replay_hotkey.trim().to_string();
            if !replay_hk.is_empty() {
                if let Err(err) =
                    gs.on_shortcut(replay_hk.as_str(), move |app_handle, _sc, event| {
                        if event.state == ShortcutState::Pressed {
                            let _ = app_handle.emit("mincapture://hotkey", "save-replay");
                        }
                    })
                {
                    tracing::warn!("Failed registering replay hotkey {replay_hk}: {err}");
                    failed.push(format!("{replay_hk} (replay)"));
                }
            }
        }
    }

    failed
}

fn mime_for_path(path: &std::path::Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("bmp") => "image/bmp",
        Some("gif") => "image/gif",
        Some("mp4") => "video/mp4",
        Some("webm") => "video/webm",
        Some("mkv") => "video/x-matroska",
        Some("mov") => "video/quicktime",
        _ => "application/octet-stream",
    }
}

fn empty_response(status: StatusCode) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .header(header::CACHE_CONTROL, "no-store")
        .body(Vec::new())
        .unwrap_or_else(|_| Response::new(Vec::new()))
}

fn percent_decode_path(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex_str) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex_str, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

/// Parses a single RFC 7233 HTTP byte range (`bytes=start-end`, `bytes=start-`, or `bytes=-suffix`).
fn parse_byte_range(range_header: &str, file_len: u64) -> Option<Result<(u64, u64), ()>> {
    let spec = range_header.trim().strip_prefix("bytes=")?;
    let first_spec = spec.split(',').next()?.trim();
    let (start_str, end_str) = first_spec.split_once('-')?;

    if file_len == 0 {
        return Some(Err(()));
    }

    if start_str.is_empty() {
        // Suffix range: bytes=-N (last N bytes)
        let suffix = end_str.trim().parse::<u64>().ok()?;
        if suffix == 0 {
            return Some(Err(()));
        }
        let take = suffix.min(file_len).min(MAX_RANGE_CHUNK_BYTES);
        let start = file_len - take;
        let end = file_len - 1;
        return Some(Ok((start, end)));
    }

    let start = start_str.trim().parse::<u64>().ok()?;
    if start >= file_len {
        return Some(Err(()));
    }

    let max_end = (start + MAX_RANGE_CHUNK_BYTES - 1).min(file_len - 1);
    let end = if end_str.trim().is_empty() {
        max_end
    } else {
        let req_end = end_str.trim().parse::<u64>().ok()?;
        if req_end < start {
            return Some(Err(()));
        }
        req_end.min(max_end)
    };

    Some(Ok((start, end)))
}

fn serve_file_with_range(path: &PathBuf, range_header: Option<&str>) -> Response<Vec<u8>> {
    let Ok(mut file) = std::fs::File::open(path) else {
        return empty_response(StatusCode::NOT_FOUND);
    };
    let Ok(meta) = file.metadata() else {
        return empty_response(StatusCode::INTERNAL_SERVER_ERROR);
    };
    let file_len = meta.len();
    let mime = mime_for_path(path);

    if let Some(range_str) = range_header {
        if let Some(parsed) = parse_byte_range(range_str, file_len) {
            match parsed {
                Ok((start, end)) => {
                    let chunk_len = (end - start + 1) as usize;
                    let mut buf = vec![0u8; chunk_len];
                    if file.seek(SeekFrom::Start(start)).is_ok()
                        && file.read_exact(&mut buf).is_ok()
                    {
                        return Response::builder()
                            .status(StatusCode::PARTIAL_CONTENT)
                            .header(header::CONTENT_TYPE, mime)
                            .header(header::ACCEPT_RANGES, "bytes")
                            .header(
                                header::CONTENT_RANGE,
                                format!("bytes {start}-{end}/{file_len}"),
                            )
                            .header(header::CONTENT_LENGTH, chunk_len.to_string())
                            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
                            .header(header::CACHE_CONTROL, "no-store")
                            .body(buf)
                            .unwrap_or_else(|_| empty_response(StatusCode::INTERNAL_SERVER_ERROR));
                    }
                    return empty_response(StatusCode::INTERNAL_SERVER_ERROR);
                }
                Err(()) => {
                    return Response::builder()
                        .status(StatusCode::RANGE_NOT_SATISFIABLE)
                        .header(header::CONTENT_RANGE, format!("bytes */{file_len}"))
                        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
                        .header(header::CACHE_CONTROL, "no-store")
                        .body(Vec::new())
                        .unwrap_or_else(|_| empty_response(StatusCode::RANGE_NOT_SATISFIABLE));
                }
            }
        }
    }

    // For non-Range requests on very large video files (> 64 MiB), avoid unbounded RAM allocation
    if file_len > 64 * 1024 * 1024 {
        let chunk_len = MAX_RANGE_CHUNK_BYTES as usize;
        let mut buf = vec![0u8; chunk_len];
        if file.read_exact(&mut buf).is_ok() {
            return Response::builder()
                .status(StatusCode::PARTIAL_CONTENT)
                .header(header::CONTENT_TYPE, mime)
                .header(header::ACCEPT_RANGES, "bytes")
                .header(
                    header::CONTENT_RANGE,
                    format!("bytes 0-{}/{file_len}", chunk_len - 1),
                )
                .header(header::CONTENT_LENGTH, chunk_len.to_string())
                .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
                .header(header::CACHE_CONTROL, "no-store")
                .body(buf)
                .unwrap_or_else(|_| empty_response(StatusCode::INTERNAL_SERVER_ERROR));
        }
    }

    let mut data = Vec::with_capacity(file_len.min(16 * 1024 * 1024) as usize);
    let _ = file.read_to_end(&mut data);
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, mime)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_LENGTH, data.len().to_string())
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .header(header::CACHE_CONTROL, "no-store")
        .body(data)
        .unwrap_or_else(|_| empty_response(StatusCode::INTERNAL_SERVER_ERROR))
}

fn build_tray_menu(
    app: &AppHandle,
    settings: &AppSettings,
    is_recording: bool,
) -> tauri::Result<Menu<tauri::Wry>> {
    let is_vi = settings.language.starts_with("vi");
    let hk = &settings.hotkeys;

    let open_lbl = if is_vi {
        "Mở MinCapture Studio"
    } else {
        "Open MinCapture Studio"
    };
    let bc_lbl = if is_vi {
        "Mở Broadcast Studio (OBS)"
    } else {
        "Open Broadcast Studio (OBS)"
    };
    let region_lbl = if is_vi {
        format!("Chụp vùng chọn ({})", hk.capture_region)
    } else {
        format!("Region Capture ({})", hk.capture_region)
    };
    let ocr_lbl = if is_vi {
        format!("Quét chữ OCR ({})", hk.capture_ocr)
    } else {
        format!("Capture OCR Text ({})", hk.capture_ocr)
    };
    let scroll_lbl = if is_vi {
        format!("Chụp cuộn trang dài ({})", hk.capture_scroll)
    } else {
        format!("Scrolling Capture ({})", hk.capture_scroll)
    };
    let color_lbl = if is_vi {
        format!("Lấy mã màu Eyedropper ({})", hk.capture_color)
    } else {
        format!("Color Eyedropper ({})", hk.capture_color)
    };
    let record_lbl = if is_recording {
        if is_vi {
            format!("⏹ Dừng ghi hình ({})", hk.record_toggle)
        } else {
            format!("⏹ Stop Recording ({})", hk.record_toggle)
        }
    } else if is_vi {
        format!("Quay màn hình 60fps ({})", hk.record_toggle)
    } else {
        format!("Screen Record 60fps ({})", hk.record_toggle)
    };
    let update_lbl = if is_vi {
        "Kiểm tra cập nhật..."
    } else {
        "Check for Updates..."
    };
    let quit_lbl = if is_vi {
        "Thoát MinCapture"
    } else {
        "Quit MinCapture"
    };

    let open_item = MenuItem::with_id(app, "tray_open", open_lbl, true, None::<&str>)?;
    let broadcast_item = MenuItem::with_id(app, "tray_broadcast", bc_lbl, true, None::<&str>)?;
    let sep1 = PredefinedMenuItem::separator(app)?;
    let region_item = MenuItem::with_id(app, "tray_region", region_lbl, true, None::<&str>)?;
    let ocr_item = MenuItem::with_id(app, "tray_ocr", ocr_lbl, true, None::<&str>)?;
    let scroll_item = MenuItem::with_id(app, "tray_scroll", scroll_lbl, true, None::<&str>)?;
    let color_item = MenuItem::with_id(app, "tray_color", color_lbl, true, None::<&str>)?;
    let record_item = MenuItem::with_id(app, "tray_record", record_lbl, true, None::<&str>)?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    let update_item = MenuItem::with_id(app, "tray_check_updates", update_lbl, true, None::<&str>)?;
    let quit_item = MenuItem::with_id(app, "tray_quit", quit_lbl, true, None::<&str>)?;

    Menu::with_items(
        app,
        &[
            &open_item,
            &broadcast_item,
            &sep1,
            &region_item,
            &ocr_item,
            &scroll_item,
            &color_item,
            &record_item,
            &sep2,
            &update_item,
            &quit_item,
        ],
    )
}

pub fn rebuild_tray_menu(app: &AppHandle, settings: &AppSettings) {
    let Some(tray) = app.tray_by_id("mincapture-tray") else {
        return;
    };
    let state = app.state::<AppState>();
    let quick_rec_active = state
        .recorder
        .lock()
        .map(|r| {
            let st = r.snapshot_state();
            st.status == "recording" || st.status == "paused"
        })
        .unwrap_or(false);
    if let Ok(menu) = build_tray_menu(app, settings, quick_rec_active) {
        let _ = tray.set_menu(Some(menu));
    }
}

/// Updates the Windows 11 System Tray icon, tooltip, and dynamic recording menu label
/// whenever Quick Recorder, Broadcast Recording, or RTMP Livestreaming changes state.
pub fn sync_tray_recording_indicator(app: &AppHandle) {
    let Some(tray) = app.tray_by_id("mincapture-tray") else {
        return;
    };
    let state = app.state::<AppState>();
    let settings = state
        .settings
        .read()
        .map(|s| s.clone())
        .unwrap_or_default();
    let is_vi = settings.language.starts_with("vi");

    let quick_rec_active = state
        .recorder
        .lock()
        .map(|r| {
            let st = r.snapshot_state();
            st.status == "recording" || st.status == "paused"
        })
        .unwrap_or(false);
    let b_status = state.broadcast.snapshot_status(&state.current_save_dir());
    let any_active =
        quick_rec_active || b_status.recording || b_status.streaming || b_status.virtual_cam_active;

    if let Ok(menu) = build_tray_menu(app, &settings, quick_rec_active) {
        let _ = tray.set_menu(Some(menu));
    }

    if any_active {
        if let Ok(rec_icon) =
            tauri::image::Image::from_bytes(include_bytes!("../icons/tray-rec.png"))
        {
            let _ = tray.set_icon(Some(rec_icon));
        }
        let label = if b_status.streaming {
            if is_vi {
                "MinCapture — ĐANG PHÁT SÓNG (LIVE)"
            } else {
                "MinCapture — STREAMING LIVE"
            }
        } else if quick_rec_active || b_status.recording {
            if is_vi {
                "MinCapture — ĐANG GHI HÌNH (REC)"
            } else {
                "MinCapture — RECORDING (REC)"
            }
        } else if is_vi {
            "MinCapture — VIRTUAL CAMERA ĐANG BẬT"
        } else {
            "MinCapture — VIRTUAL CAMERA ACTIVE"
        };
        let _ = tray.set_tooltip(Some(label));
    } else {
        if let Some(def_icon) = app.default_window_icon().cloned() {
            let _ = tray.set_icon(Some(def_icon));
        }
        let _ = tray.set_tooltip(Some("MinCapture — Capture & Broadcast Studio"));
    }
}

/// Formats localized Windows native notification title & body for saved recordings and replay clips.
pub fn format_background_media_notification(
    is_vi: bool,
    is_replay: bool,
    title: &str,
    duration_ms: Option<u64>,
) -> (String, String) {
    let dur_suffix = duration_ms
        .filter(|&ms| ms > 0)
        .map(|ms| format!(" ({:.1}s)", ms as f64 / 1000.0))
        .unwrap_or_default();

    if is_replay {
        if is_vi {
            (
                "MinCapture — Đã lưu clip Replay".to_string(),
                format!("{title}{dur_suffix}"),
            )
        } else {
            (
                "MinCapture — Replay Clip Saved".to_string(),
                format!("{title}{dur_suffix}"),
            )
        }
    } else if is_vi {
        (
            "MinCapture — Đã lưu bản ghi màn hình".to_string(),
            format!("{title}{dur_suffix}"),
        )
    } else {
        (
            "MinCapture — Recording Saved".to_string(),
            format!("{title}{dur_suffix}"),
        )
    }
}

fn is_window_active_on_screen(win: &tauri::WebviewWindow) -> bool {
    let visible = win.is_visible().unwrap_or(false);
    let minimized = win.is_minimized().unwrap_or(false);
    visible && !minimized
}

/// Dispatches a native OS notification via `tauri-plugin-notification` when both studio
/// windows (`main` and `broadcast`) are hidden in the system tray or minimized.
pub fn notify_media_saved_if_in_tray(
    app: &AppHandle,
    is_replay: bool,
    title: &str,
    duration_ms: Option<u64>,
) {
    let main_active = app
        .get_webview_window("main")
        .map(|w| is_window_active_on_screen(&w))
        .unwrap_or(false);
    let broadcast_active = app
        .get_webview_window("broadcast")
        .map(|w| is_window_active_on_screen(&w))
        .unwrap_or(false);

    if main_active || broadcast_active {
        return;
    }

    let state = app.state::<AppState>();
    let is_vi = state
        .settings
        .read()
        .map(|s| s.language.starts_with("vi"))
        .unwrap_or(true);
    let (notif_title, notif_body) =
        format_background_media_notification(is_vi, is_replay, title, duration_ms);

    if let Err(err) = app
        .notification()
        .builder()
        .title(&notif_title)
        .body(&notif_body)
        .show()
    {
        tracing::warn!("Failed dispatching native OS notification: {err}");
    }
}

fn setup_system_tray(app: &AppHandle, settings: &AppSettings) -> tauri::Result<()> {
    let menu = build_tray_menu(app, settings, false)?;

    let icon = app
        .default_window_icon()
        .cloned()
        .ok_or_else(|| tauri::Error::AssetNotFound("default app icon".to_string()))?;

    TrayIconBuilder::with_id("mincapture-tray")
        .icon(icon)
        .tooltip("MinCapture — Capture & Broadcast Studio")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app_handle, event| match event.id.as_ref() {
            "tray_open" => {
                app_handle
                    .state::<AppState>()
                    .broadcast
                    .set_preview_visible(true);
                if let Some(w) = app_handle.get_webview_window("main") {
                    vibrancy::restore_window_after_capture(&w);
                }
            }
            "tray_region" => {
                let _ = app_handle.emit("mincapture://hotkey", "region");
            }
            "tray_ocr" => {
                let _ = app_handle.emit("mincapture://hotkey", "ocr");
            }
            "tray_scroll" => {
                let _ = app_handle.emit("mincapture://hotkey", "scroll");
            }
            "tray_color" => {
                let _ = app_handle.emit("mincapture://hotkey", "color");
            }
            "tray_record" => {
                let _ = app_handle.emit("mincapture://hotkey", "record");
            }
            "tray_broadcast" => {
                app_handle
                    .state::<AppState>()
                    .broadcast
                    .set_window_preview_visible("broadcast", true);
                if let Some(w) = app_handle.get_webview_window("broadcast") {
                    vibrancy::restore_window_after_capture(&w);
                    let _ = app_handle.emit_to(
                        "broadcast",
                        "mincapture://broadcast-popout-visible",
                        true,
                    );
                }
            }
            "tray_check_updates" => {
                if let Some(w) = app_handle.get_webview_window("main") {
                    vibrancy::restore_window_after_capture(&w);
                }
                let _ = app_handle.emit_to("main", "mincapture://trigger-update-check", ());
            }
            "tray_quit" => {
                request_safe_quit(app_handle);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let app_handle = tray.app_handle();
                app_handle
                    .state::<AppState>()
                    .broadcast
                    .set_preview_visible(true);
                if let Some(w) = app_handle.get_webview_window("main") {
                    vibrancy::restore_window_after_capture(&w);
                }
            }
        })
        .build(app)?;

    Ok(())
}

fn request_safe_quit(app: &AppHandle) {
    let state = app.state::<AppState>();
    if state.is_capture_or_broadcast_active() {
        if let Some(w) = app.get_webview_window("main") {
            vibrancy::restore_window_after_capture(&w);
        }
        let _ = app.emit_to("main", "mincapture://confirm-exit-while-recording", ());
        return;
    }
    state.shutdown_all();
    app.exit(0);
}

fn show_fatal_error_dialog(title: &str, message: &str) {
    tracing::error!("{title}: {message}");
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows::core::PCWSTR;
        use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
        let title_w: Vec<u16> = std::ffi::OsStr::new(title)
            .encode_wide()
            .chain(Some(0))
            .collect();
        let msg_w: Vec<u16> = std::ffi::OsStr::new(message)
            .encode_wide()
            .chain(Some(0))
            .collect();
        unsafe {
            let _ = MessageBoxW(
                None,
                PCWSTR(msg_w.as_ptr()),
                PCWSTR(title_w.as_ptr()),
                MB_OK | MB_ICONERROR,
            );
        }
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let app_state = match AppState::init() {
        Ok(s) => s,
        Err(err) => {
            show_fatal_error_dialog(
                "MinCapture — Startup Error",
                &format!(
                    "MinCapture could not initialize its local data or database:\n\n{err}\n\nPlease check disk permissions or close conflicting processes and try again."
                ),
            );
            std::process::exit(1);
        }
    };

    if let Err(err) = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            app.state::<AppState>()
                .broadcast
                .set_preview_visible(true);
            if let Some(w) = app.get_webview_window("main") {
                vibrancy::restore_window_after_capture(&w);
            }
        }))
        .manage(app_state)
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .register_uri_scheme_protocol("mincapture", |ctx, request| {
            if request.method() == tauri::http::Method::OPTIONS {
                return Response::builder()
                    .status(StatusCode::NO_CONTENT)
                    .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
                    .header(header::ACCESS_CONTROL_ALLOW_METHODS, "GET, OPTIONS")
                    .header(header::ACCESS_CONTROL_ALLOW_HEADERS, "*")
                    .body(Vec::new())
                    .unwrap_or_else(|_| empty_response(StatusCode::NO_CONTENT));
            }

            let app = ctx.app_handle();
            let state = app.state::<AppState>();
            let uri = request.uri();
            let decoded_path = percent_decode_path(uri.path());
            let path = decoded_path.as_str();
            let range_header = request
                .headers()
                .get(header::RANGE)
                .and_then(|v| v.to_str().ok());

            // 1. In-memory frozen desktop frame for ultra-fast capture overlay
            if let Some(rest) = path.strip_prefix("/session/") {
                if let Some(session_id) = rest.strip_suffix("/frame.bmp") {
                    if let Ok(guard) = state.sessions.read() {
                        if let Some(session) = guard.get(session_id) {
                            return Response::builder()
                                .status(StatusCode::OK)
                                .header(header::CONTENT_TYPE, "image/bmp")
                                .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
                                .header(header::CACHE_CONTROL, "no-store")
                                .body(session.bmp_bytes.as_ref().clone())
                                .unwrap_or_else(|_| {
                                    empty_response(StatusCode::INTERNAL_SERVER_ERROR)
                                });
                        }
                    }
                }
            }

            // 2. Saved capture media by ID (check instant RAM preview cache first for < 1ms Studio display)
            if let Some(cap_id) = path.strip_prefix("/media/") {
                if let Ok(cache) = state.instant_previews.read() {
                    if let Some(bmp) = cache.get(cap_id) {
                        return Response::builder()
                            .status(StatusCode::OK)
                            .header(header::CONTENT_TYPE, "image/bmp")
                            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
                            .header(header::CACHE_CONTROL, "no-store")
                            .body(bmp.as_ref().clone())
                            .unwrap_or_else(|_| empty_response(StatusCode::INTERNAL_SERVER_ERROR));
                    }
                }
                if let Ok(db) = state.db.lock() {
                    if let Ok(Some(rec)) = db.get_capture(cap_id) {
                        return serve_file_with_range(&PathBuf::from(rec.file_path), range_header);
                    }
                }
            }

            // 3. Saved thumbnail by ID (fallback to instant preview if thumbnail is still encoding)
            if let Some(cap_id) = path.strip_prefix("/thumb/") {
                if let Ok(cache) = state.instant_previews.read() {
                    if let Some(bmp) = cache.get(cap_id) {
                        return Response::builder()
                            .status(StatusCode::OK)
                            .header(header::CONTENT_TYPE, "image/bmp")
                            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
                            .header(header::CACHE_CONTROL, "no-store")
                            .body(bmp.as_ref().clone())
                            .unwrap_or_else(|_| empty_response(StatusCode::INTERNAL_SERVER_ERROR));
                    }
                }
                if let Ok(db) = state.db.lock() {
                    if let Ok(Some(rec)) = db.get_capture(cap_id) {
                        let target = rec.thumb_path.unwrap_or(rec.file_path);
                        return serve_file_with_range(&PathBuf::from(target), range_header);
                    }
                }
            }

            // 4. Pin window image by pin ID
            if let Some(pin_id) = path.strip_prefix("/pin/") {
                if let Ok(pins) = state.pins.read() {
                    if let Some(pin) = pins.get(pin_id) {
                        return serve_file_with_range(&PathBuf::from(&pin.file_path), range_header);
                    }
                }
            }

            // 5. Legacy Broadcast JPEG endpoint (encoded on-demand from cached RGBA; primary UI uses binary IPC)
            if path == "/broadcast/program.jpg" || path == "/broadcast/preview.jpg" {
                let is_prev = path.ends_with("preview.jpg");
                let frame = state.broadcast.preview_cache.read().ok().and_then(|cache| {
                    let rgba = if is_prev {
                        cache.preview_rgba.as_ref().or(cache.program_rgba.as_ref())
                    } else {
                        cache.program_rgba.as_ref()
                    }?;
                    Some((rgba.clone(), cache.raw_width, cache.raw_height))
                });
                if let Some((rgba, w, h)) = frame {
                    let mut scratch = Vec::new();
                    if let Some(jpg) = mincapture_core::broadcast::compositor::encode_preview_jpeg_fast(
                        &rgba,
                        w,
                        h,
                        &mut scratch,
                    ) {
                        return Response::builder()
                            .status(StatusCode::OK)
                            .header(header::CONTENT_TYPE, "image/jpeg")
                            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
                            .header(header::CACHE_CONTROL, "no-store")
                            .body(jpg)
                            .unwrap_or_else(|_| empty_response(StatusCode::INTERNAL_SERVER_ERROR));
                    }
                }
            }

            empty_response(StatusCode::NOT_FOUND)
        })
        .setup(|app| {
            let state = app.state::<AppState>();
            // Synchronize `launch_at_startup` with actual Windows Run registry state on boot
            if let Ok(os_enabled) = app.autolaunch().is_enabled() {
                if let Ok(mut s) = state.settings.write() {
                    if s.launch_at_startup != os_enabled {
                        s.launch_at_startup = os_enabled;
                    }
                }
            }
            let settings = state
                .settings
                .read()
                .map(|s| s.clone())
                .unwrap_or_default();

            if let Some(main_win) = app.get_webview_window("main") {
                let _ = vibrancy::apply_obsidian_glass(
                    &main_win,
                    settings.glass_alpha,
                    &settings.theme_mode,
                );
            }
            if let Some(bc_win) = app.get_webview_window("broadcast") {
                let _ = vibrancy::apply_obsidian_glass(
                    &bc_win,
                    settings.glass_alpha,
                    &settings.theme_mode,
                );
            }
            if let Some(hud_win) = app.get_webview_window("recorder-hud") {
                let _ = vibrancy::apply_obsidian_glass(
                    &hud_win,
                    settings.glass_alpha.saturating_add(10),
                    &settings.theme_mode,
                );
                let _ = vibrancy::set_exclude_from_capture(
                    &hud_win,
                    settings.recorder.hide_hud_from_capture,
                );
            }
            if let Some(input_hud) = app.get_webview_window("input-hud") {
                let _ = input_hud.set_ignore_cursor_events(true);
            }

            let _ = setup_system_tray(app.handle(), &settings);
            let failed_hotkeys = register_hotkeys(app.handle(), &settings.hotkeys);
            if !failed_hotkeys.is_empty() {
                if let Ok(mut w) = state.startup_hotkey_warnings.write() {
                    *w = failed_hotkeys.clone();
                }
                let _ = app.emit("mincapture://hotkey-warning", &failed_hotkeys);
            }

            // Silent background auto-update check (8s after startup, release builds only)
            #[cfg(not(debug_assertions))]
            if settings.auto_check_updates {
                let bg_handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_secs(8)).await;
                    let app_state = bg_handle.state::<AppState>();
                    if let Ok(res) =
                        commands::updater_cmd::check_for_updates_internal(&bg_handle, &app_state, false)
                            .await
                    {
                        if res.available {
                            let _ = bg_handle.emit_to("main", "mincapture://update-available", res);
                        }
                    }
                });
            }

            Ok(())
        })
        .on_window_event(|window, event| match event {
            WindowEvent::CloseRequested { api, .. } => {
                let label = window.label();
                if label == "main" {
                    let state = window.app_handle().state::<AppState>();
                    let minimize = state
                        .settings
                        .read()
                        .map(|s| s.minimize_to_tray)
                        .unwrap_or(true);
                    if minimize {
                        api.prevent_close();
                        let _ = window.hide();
                        state.broadcast.set_window_preview_visible("main", false);
                    } else if state.is_capture_or_broadcast_active() {
                        api.prevent_close();
                        let _ = window.app_handle().emit_to(
                            "main",
                            "mincapture://confirm-exit-while-recording",
                            (),
                        );
                    } else {
                        state.shutdown_all();
                        window.app_handle().exit(0);
                    }
                } else if label == "broadcast" {
                    api.prevent_close();
                    let _ = window.hide();
                    let _ = window.app_handle().emit_to(
                        "broadcast",
                        "mincapture://broadcast-popout-visible",
                        false,
                    );
                    window
                        .app_handle()
                        .state::<AppState>()
                        .broadcast
                        .set_window_preview_visible("broadcast", false);
                } else if label == "overlay" {
                    api.prevent_close();
                    let app_handle = window.app_handle().clone();
                    let state = app_handle.state::<AppState>();
                    let _ = commands::window_cmd::hide_overlay_window(
                        app_handle.clone(),
                        state,
                        Some(true),
                    );
                } else if label == "recorder-hud" || label == "webcam" || label == "input-hud" {
                    // Never destroy singleton helper WebViews on Alt+F4 — hide instead
                    api.prevent_close();
                    let _ = window.hide();
                    if label == "webcam" {
                        let _ = window
                            .app_handle()
                            .emit_to("webcam", "mincapture://webcam-active", false);
                    }
                } else if let Some(pin_id) = label.strip_prefix("pin-") {
                    let state = window.app_handle().state::<AppState>();
                    if let Ok(mut pins) = state.pins.write() {
                        pins.remove(pin_id);
                    };
                }
            }
            WindowEvent::ThemeChanged(_) => {
                let state = window.app_handle().state::<AppState>();
                let (alpha, theme_mode) = state
                    .settings
                    .read()
                    .map(|s| (s.glass_alpha, s.theme_mode.clone()))
                    .unwrap_or_else(|_| (214, "dark".to_string()));
                if theme_mode == "system" {
                    let app = window.app_handle();
                    for lbl in ["main", "broadcast", "recorder-hud"] {
                        if let Some(w) = app.get_webview_window(lbl) {
                            let a = if lbl == "recorder-hud" {
                                alpha.saturating_add(10)
                            } else {
                                alpha
                            };
                            let _ = vibrancy::apply_obsidian_glass(&w, a, &theme_mode);
                        }
                    }
                    if let Ok(pins) = state.pins.read() {
                        for pin_id in pins.keys() {
                            if let Some(pwin) = app.get_webview_window(&format!("pin-{pin_id}")) {
                                let _ = vibrancy::apply_obsidian_glass(&pwin, alpha, &theme_mode);
                            }
                        }
                    }
                }
            }
            WindowEvent::Destroyed => {
                if let Some(pin_id) = window.label().strip_prefix("pin-") {
                    let state = window.app_handle().state::<AppState>();
                    if let Ok(mut pins) = state.pins.write() {
                        pins.remove(pin_id);
                    };
                }
            }
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            commands::window_cmd::get_settings,
            commands::window_cmd::save_settings,
            commands::window_cmd::copy_text,
            commands::window_cmd::copy_image_file,
            commands::window_cmd::open_pin_window,
            commands::window_cmd::set_pin_opacity,
            commands::window_cmd::get_pin_data,
            commands::window_cmd::close_pin_window,
            commands::window_cmd::show_main_window,
            commands::window_cmd::hide_overlay_window,
            commands::window_cmd::set_window_click_through,
            commands::window_cmd::force_exit_app,
            commands::window_cmd::get_startup_hotkey_warnings,
            commands::library_cmd::list_captures,
            commands::library_cmd::get_capture,
            commands::library_cmd::update_capture_meta,
            commands::library_cmd::delete_capture,
            commands::library_cmd::get_library_stats,
            commands::library_cmd::reveal_in_explorer,
            commands::capture_cmd::start_capture_session,
            commands::capture_cmd::cancel_capture_countdown,
            commands::capture_cmd::get_active_session,
            commands::capture_cmd::list_monitors,
            commands::capture_cmd::capture_fullscreen_now,
            commands::capture_cmd::commit_region_capture,
            commands::capture_cmd::save_annotated_image,
            commands::capture_cmd::scan_qr_in_session,
            commands::capture_cmd::sample_session_pixel,
            commands::capture_cmd::run_scrolling_capture,
            commands::capture_cmd::repeat_last_region_capture,
            commands::capture_cmd::save_image_to_path,
            commands::capture_cmd::import_clipboard_image,
            commands::capture_cmd::import_image_file,
            commands::ocr_cmd::get_ocr_model_status,
            commands::ocr_cmd::download_ocr_models,
            commands::ocr_cmd::import_local_ocr_models,
            commands::ocr_cmd::ocr_session_region,
            commands::ocr_cmd::ocr_capture_file,
            commands::ocr_cmd::ocr_image_path,
            commands::recorder_cmd::probe_hardware,
            commands::recorder_cmd::inspect_system_components,
            commands::recorder_cmd::download_ffmpeg_component,
            commands::recorder_cmd::import_local_ffmpeg,
            commands::recorder_cmd::get_recording_state,
            commands::recorder_cmd::start_recording,
            commands::recorder_cmd::pause_recording,
            commands::recorder_cmd::resume_recording,
            commands::recorder_cmd::stop_recording,
            commands::recorder_cmd::set_recorder_mute,
            commands::recorder_cmd::toggle_webcam_window,
            commands::recorder_cmd::toggle_input_hud,
            commands::recorder_cmd::export_trimmed_video,
            commands::recorder_cmd::cancel_video_export,
            commands::broadcast_cmd::broadcast_get_project,
            commands::broadcast_cmd::broadcast_get_rtmp_stream_key,
            commands::broadcast_cmd::broadcast_set_rtmp_stream_key,
            commands::broadcast_cmd::broadcast_update_project,
            commands::broadcast_cmd::broadcast_list_devices,
            commands::broadcast_cmd::broadcast_get_status,
            commands::broadcast_cmd::broadcast_start_preview,
            commands::broadcast_cmd::broadcast_stop_preview,
            commands::broadcast_cmd::broadcast_trigger_transition,
            commands::broadcast_cmd::broadcast_set_tbar,
            commands::broadcast_cmd::broadcast_start_record,
            commands::broadcast_cmd::broadcast_pause_record,
            commands::broadcast_cmd::broadcast_resume_record,
            commands::broadcast_cmd::broadcast_stop_record,
            commands::broadcast_cmd::broadcast_start_replay,
            commands::broadcast_cmd::broadcast_save_replay,
            commands::broadcast_cmd::broadcast_stop_replay,
            commands::broadcast_cmd::broadcast_start_stream,
            commands::broadcast_cmd::broadcast_stop_stream,
            commands::broadcast_cmd::broadcast_vcam_driver_status,
            commands::broadcast_cmd::broadcast_register_vcam,
            commands::broadcast_cmd::broadcast_unregister_vcam,
            commands::broadcast_cmd::broadcast_start_virtual_cam,
            commands::broadcast_cmd::broadcast_stop_virtual_cam,
            commands::broadcast_cmd::broadcast_fetch_preview_frame,
            commands::broadcast_cmd::broadcast_set_preview_visible,
            commands::broadcast_cmd::open_broadcast_popout,
            commands::broadcast_cmd::close_broadcast_popout,
            commands::updater_cmd::get_app_version,
            commands::updater_cmd::check_for_updates,
            commands::updater_cmd::download_and_install_update,
            commands::updater_cmd::skip_update_version,
        ])
        .run(tauri::generate_context!())
    {
        show_fatal_error_dialog("MinCapture — Runtime Error", &err.to_string());
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rfc7233_byte_ranges() {
        assert_eq!(parse_byte_range("bytes=0-99", 1000), Some(Ok((0, 99))));
        assert_eq!(parse_byte_range("bytes=500-", 1000), Some(Ok((500, 999))));
        assert_eq!(parse_byte_range("bytes=-200", 1000), Some(Ok((800, 999))));
        assert_eq!(parse_byte_range("bytes=1000-", 1000), Some(Err(())));
        assert_eq!(parse_byte_range("bytes=500-100", 1000), Some(Err(())));
        assert_eq!(parse_byte_range("bytes=-0", 1000), Some(Err(())));
    }

    #[test]
    fn formats_bilingual_tray_notifications_for_recording_and_replay() {
        let (t_vi, b_vi) =
            format_background_media_notification(true, false, "Demo_01", Some(12_500));
        assert!(t_vi.contains("MinCapture"));
        assert!(t_vi.contains("bản ghi"));
        assert_eq!(b_vi, "Demo_01 (12.5s)");

        let (t_en, b_en) =
            format_background_media_notification(false, true, "Highlight_02", Some(30_000));
        assert_eq!(t_en, "MinCapture — Replay Clip Saved");
        assert_eq!(b_en, "Highlight_02 (30.0s)");

        let (_, b_no_dur) = format_background_media_notification(false, false, "Clip", None);
        assert_eq!(b_no_dur, "Clip");
    }
}
