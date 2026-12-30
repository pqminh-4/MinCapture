use std::sync::atomic::Ordering;

use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_autostart::ManagerExt;
use uuid::Uuid;

use crate::commands::ocr_cmd::validate_allowed_image_path;
use crate::platform::{clipboard, vibrancy};
use crate::state::{AppState, PinWindowData};
use crate::storage::settings::AppSettings;

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> Result<AppSettings, String> {
    state
        .settings
        .read()
        .map(|s| s.clone())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn save_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    mut new_settings: AppSettings,
) -> Result<AppSettings, String> {
    new_settings.validate_and_clamp(&state.captures_dir)?;
    let alpha = new_settings.glass_alpha;
    let theme_mode = new_settings.theme_mode.clone();
    let hide_hud = new_settings.recorder.hide_hud_from_capture;
    let launch_at_startup = new_settings.launch_at_startup;

    let prev_launch_at_startup = state
        .settings
        .read()
        .map(|s| s.launch_at_startup)
        .unwrap_or(false);

    // Apply OS Autostart registry toggle BEFORE committing settings so failures never silently lie
    if launch_at_startup != prev_launch_at_startup {
        let autolaunch = app.autolaunch();
        let res = if launch_at_startup {
            autolaunch.enable()
        } else {
            autolaunch.disable()
        };
        if let Err(err) = res {
            tracing::warn!("Failed updating launch_at_startup: {err}");
            return Err(format!("Failed updating Windows startup setting: {err}"));
        }
    }

    {
        let mut guard = state.settings.write().map_err(|e| e.to_string())?;
        *guard = new_settings.clone();
        guard.save(&state.settings_path())?;
    }

    // Re-apply glass opacity & theme tint to main, broadcast, recorder-hud, and all open pin windows
    if let Some(win) = app.get_webview_window("main") {
        let _ = vibrancy::apply_obsidian_glass(&win, alpha, &theme_mode);
    }
    if let Some(bc) = app.get_webview_window("broadcast") {
        let _ = vibrancy::apply_obsidian_glass(&bc, alpha, &theme_mode);
    }
    if let Some(hud) = app.get_webview_window("recorder-hud") {
        let _ = vibrancy::apply_obsidian_glass(&hud, alpha.saturating_add(10), &theme_mode);
        let _ = vibrancy::set_exclude_from_capture(&hud, hide_hud);
    }
    if let Ok(pins) = state.pins.read() {
        for pin_id in pins.keys() {
            if let Some(pwin) = app.get_webview_window(&format!("pin-{pin_id}")) {
                let _ = vibrancy::apply_obsidian_glass(&pwin, alpha, &theme_mode);
            }
        }
    }

    // Sync system tray language & hotkey labels
    crate::rebuild_tray_menu(&app, &new_settings);
    crate::sync_tray_recording_indicator(&app);

    // Re-register global shortcuts and report any conflicts/invalid combos to frontend
    let failed_hotkeys = crate::register_hotkeys(&app, &new_settings.hotkeys);
    if !failed_hotkeys.is_empty() {
        let _ = app.emit("mincapture://hotkey-warning", &failed_hotkeys);
    }

    // Broadcast updated settings to ALL open windows (overlay, broadcast, pins, recorder-hud, webcam, input-hud)
    let _ = app.emit("mincapture://settings-updated", &new_settings);

    Ok(new_settings)
}

#[tauri::command]
pub fn copy_text(text: String) -> Result<(), String> {
    clipboard::copy_text_to_clipboard(&text)
}

#[tauri::command]
pub fn copy_image_file(state: State<'_, AppState>, path: String) -> Result<(), String> {
    let safe_path = validate_allowed_image_path(&state, &path)?;
    clipboard::copy_image_file_to_clipboard(&safe_path.to_string_lossy())
}

pub fn create_pin_window_inner(
    app: &AppHandle,
    state: &AppState,
    file_path: String,
    capture_id: Option<String>,
    width: u32,
    height: u32,
) -> Result<PinWindowData, String> {
    let _ = validate_allowed_image_path(state, &file_path)?;

    let pin_id = Uuid::new_v4().to_string();
    let label = format!("pin-{pin_id}");

    // Convert physical pixel dimensions to logical pixels for primary monitor DPI
    let primary = app.primary_monitor().ok().flatten();
    let scale_factor = primary.as_ref().map(|m| m.scale_factor()).unwrap_or(1.0).max(1.0);
    let max_dim = 560.0_f64;
    let mut disp_w = ((width.max(120) as f64) / scale_factor).max(140.0);
    let mut disp_h = ((height.max(90) as f64) / scale_factor).max(100.0);
    if disp_w > max_dim || disp_h > max_dim {
        let scale = (max_dim / disp_w).min(max_dim / disp_h);
        disp_w = (disp_w * scale).round();
        disp_h = (disp_h * scale).round();
    }

    let data = PinWindowData {
        id: pin_id.clone(),
        capture_id,
        file_path,
        width,
        height,
    };

    let existing_count = {
        let mut pins = state.pins.write().map_err(|e| e.to_string())?;
        let count = pins.len();
        pins.insert(pin_id.clone(), data.clone());
        count
    };

    // Cascade multi-pin placement instead of stacking every pin dead-center
    let cascade_offset = ((existing_count % 7) as f64) * 32.0;
    let (pos_x, pos_y) = if let Some(mon) = primary {
        let mon_pos = mon.position();
        let mon_sz = mon.size();
        let logical_x = mon_pos.x as f64 / scale_factor;
        let logical_y = mon_pos.y as f64 / scale_factor;
        let logical_w = mon_sz.width as f64 / scale_factor;
        let logical_h = mon_sz.height as f64 / scale_factor;
        let cx = logical_x + ((logical_w - disp_w) * 0.5).max(32.0) + cascade_offset - 64.0;
        let cy = logical_y + ((logical_h - disp_h) * 0.5).max(32.0) + cascade_offset - 64.0;
        (cx.max(logical_x + 16.0), cy.max(logical_y + 16.0))
    } else {
        (140.0 + cascade_offset, 120.0 + cascade_offset)
    };

    let url = WebviewUrl::App(format!("index.html?window=pin&pinId={pin_id}").into());
    let win = WebviewWindowBuilder::new(app, &label, url)
        .title("MinCapture Pin")
        .inner_size(disp_w, disp_h)
        .position(pos_x, pos_y)
        .decorations(false)
        .transparent(true)
        .shadow(true)
        .always_on_top(true)
        .skip_taskbar(true)
        .build()
        .map_err(|e| {
            if let Ok(mut pins) = state.pins.write() {
                pins.remove(&pin_id);
            }
            format!("Failed to create pin window: {e}")
        })?;

    let (alpha, theme_mode) = state
        .settings
        .read()
        .map(|s| (s.glass_alpha, s.theme_mode.clone()))
        .unwrap_or_else(|_| (190, "dark".to_string()));
    let _ = vibrancy::apply_obsidian_glass(&win, alpha, &theme_mode);
    Ok(data)
}

#[tauri::command]
pub async fn open_pin_window(
    app: AppHandle,
    state: State<'_, AppState>,
    file_path: String,
    capture_id: Option<String>,
    width: u32,
    height: u32,
) -> Result<PinWindowData, String> {
    // Runs on Tokio worker pool (never blocking the main UI thread / WebView2 builder)
    create_pin_window_inner(&app, &state, file_path, capture_id, width, height)
}

#[tauri::command]
pub fn set_pin_opacity(
    app: AppHandle,
    state: State<'_, AppState>,
    pin_id: String,
    opacity: f32,
) -> Result<(), String> {
    let theme_mode = state
        .settings
        .read()
        .map(|s| s.theme_mode.clone())
        .unwrap_or_else(|_| "dark".to_string());
    let label = format!("pin-{pin_id}");
    if let Some(win) = app.get_webview_window(&label) {
        vibrancy::set_window_opacity_native(&win, opacity, &theme_mode)?;
    }
    Ok(())
}

#[tauri::command]
pub fn get_pin_data(state: State<'_, AppState>, pin_id: String) -> Result<PinWindowData, String> {
    let pins = state.pins.read().map_err(|e| e.to_string())?;
    pins.get(&pin_id)
        .cloned()
        .ok_or_else(|| format!("Pin {pin_id} not found"))
}

#[tauri::command]
pub fn close_pin_window(
    app: AppHandle,
    state: State<'_, AppState>,
    pin_id: String,
) -> Result<(), String> {
    {
        let mut pins = state.pins.write().map_err(|e| e.to_string())?;
        pins.remove(&pin_id);
    }
    let label = format!("pin-{pin_id}");
    if let Some(win) = app.get_webview_window(&label) {
        let _ = win.close();
    }
    Ok(())
}

#[tauri::command]
pub fn show_main_window(app: AppHandle) -> Result<(), String> {
    if let Some(win) = app.get_webview_window("main") {
        vibrancy::restore_window_after_capture(&win);
    }
    Ok(())
}

#[tauri::command]
pub fn hide_overlay_window(
    app: AppHandle,
    state: State<'_, AppState>,
    restore_main: Option<bool>,
) -> Result<(), String> {
    if let Some(win) = app.get_webview_window("overlay") {
        vibrancy::hide_window_instant_for_capture(&win);
    }

    // Free cached desktop screenshot memory immediately on cancel/close
    if let Ok(mut sessions) = state.sessions.write() {
        sessions.clear();
    }
    if let Ok(mut active) = state.active_session_id.write() {
        *active = None;
    }

    if restore_main.unwrap_or(true)
        && state
            .restore_main_after_overlay
            .swap(false, Ordering::SeqCst)
    {
        let _ = show_main_window(app);
    }
    Ok(())
}

#[tauri::command]
pub fn set_window_click_through(
    app: AppHandle,
    label: String,
    ignore: bool,
) -> Result<(), String> {
    if let Some(win) = app.get_webview_window(&label) {
        win.set_ignore_cursor_events(ignore)
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub fn force_exit_app(app: AppHandle, state: State<'_, AppState>) {
    state.shutdown_all();
    app.exit(0);
}

#[tauri::command]
pub fn get_startup_hotkey_warnings(state: State<'_, AppState>) -> Vec<String> {
    state
        .startup_hotkey_warnings
        .write()
        .map(|mut g| std::mem::take(&mut *g))
        .unwrap_or_default()
}
