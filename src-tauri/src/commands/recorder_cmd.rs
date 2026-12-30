use std::path::PathBuf;
use std::sync::atomic::Ordering;

use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, State};

use crate::capture::screen::list_monitors_info;
use crate::platform::diagnostics::{
    collect_system_report, download_and_install_ffmpeg, import_ffmpeg_from_file,
    SystemComponentsReport,
};
use crate::platform::vibrancy;
use crate::platform::windows_info::get_virtual_desktop_bounds;
use crate::recorder::export::export_trimmed_media_with_id;
use crate::recorder::pipeline::RecordingStatePayload;
use crate::recorder::probe::{
    invalidate_probe_cache, probe_hardware as run_probe, HardwareProbe,
};
use crate::state::AppState;
use crate::storage::db::CaptureRecord;

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct RecorderHelpersState {
    webcam_visible: bool,
    input_hud_visible: bool,
}

fn emit_helpers_state(app: &AppHandle, state: &AppState) {
    let webcam_visible = app
        .get_webview_window("webcam")
        .and_then(|w| w.is_visible().ok())
        .unwrap_or(false);
    let input_hud_visible = state
        .input_hook
        .lock()
        .map(|h| h.is_active())
        .unwrap_or(false);
    let _ = app.emit(
        "mincapture://recorder-helpers",
        RecorderHelpersState {
            webcam_visible,
            input_hud_visible,
        },
    );
}

/// Places floating recorder HUD (bottom-center), webcam (bottom-right), and click-ripple/keystroke
/// full-desktop click-through overlay intelligently on the monitor containing the recording region.
fn position_recorder_helper_windows(app: &AppHandle, rx: i32, ry: i32, rw: u32, rh: u32) {
    let cx = rx + (rw as i32) / 2;
    let cy = ry + (rh as i32) / 2;

    let monitors = list_monitors_info().unwrap_or_default();
    let target = monitors
        .iter()
        .find(|m| {
            cx >= m.x && cx < m.x + m.width as i32 && cy >= m.y && cy < m.y + m.height as i32
        })
        .or_else(|| monitors.iter().find(|m| m.is_primary))
        .or_else(|| monitors.first());

    if let Some(m) = target {
        let scale = m.scale_factor.max(1.0);
        if let Some(hud) = app.get_webview_window("recorder-hud") {
            let hud_w = (520.0 * scale) as i32;
            let hud_h = (64.0 * scale) as i32;
            let hx = m.x + ((m.width as i32 - hud_w) / 2).max(16);
            let hy = m.y + (m.height as i32 - hud_h - (68.0 * scale) as i32).max(16);
            let _ = hud.set_position(PhysicalPosition::new(hx, hy));
        }
        if let Some(cam) = app.get_webview_window("webcam") {
            let cam_sz = (240.0 * scale) as i32;
            let wx = m.x + (m.width as i32 - cam_sz - (32.0 * scale) as i32).max(16);
            let wy = m.y + (m.height as i32 - cam_sz - (132.0 * scale) as i32).max(16);
            let _ = cam.set_position(PhysicalPosition::new(wx, wy));
        }
    }

    // Pre-size transparent click-through input-hud across virtual desktop WITHOUT showing or stealing focus
    if let Some(ihud) = app.get_webview_window("input-hud") {
        let (vx, vy, vw, vh) = get_virtual_desktop_bounds();
        let _ = vibrancy::set_window_rect_physical_opts(
            &ihud,
            vx,
            vy,
            vw.max(800),
            vh.max(600),
            false,
            false,
        );
        let _ = ihud.set_ignore_cursor_events(true);
    }
}

struct FfmpegBusyGuard(std::sync::Arc<std::sync::atomic::AtomicBool>);
impl Drop for FfmpegBusyGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

#[tauri::command]
pub async fn probe_hardware() -> Result<HardwareProbe, String> {
    tokio::task::spawn_blocking(run_probe)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn inspect_system_components(
    state: State<'_, AppState>,
) -> Result<SystemComponentsReport, String> {
    let data_dir = state.data_dir.clone();
    let models_dir = state.models_dir.clone();
    tokio::task::spawn_blocking(move || collect_system_report(&data_dir, &models_dir))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn download_ffmpeg_component(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<SystemComponentsReport, String> {
    if state
        .ffmpeg_download_busy
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err("FFmpeg download is already in progress".to_string());
    }
    let _busy = FfmpegBusyGuard(state.ffmpeg_download_busy.clone());

    let data_dir = state.data_dir.clone();
    let models_dir = state.models_dir.clone();
    let sink = crate::tauri_event_sink(&app);
    download_and_install_ffmpeg(&sink, &data_dir).await?;
    invalidate_probe_cache();
    tokio::task::spawn_blocking(move || collect_system_report(&data_dir, &models_dir))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn import_local_ffmpeg(
    state: State<'_, AppState>,
    source_path: String,
) -> Result<SystemComponentsReport, String> {
    let data_dir = state.data_dir.clone();
    let models_dir = state.models_dir.clone();
    tokio::task::spawn_blocking(move || {
        import_ffmpeg_from_file(&data_dir, &PathBuf::from(source_path))?;
        invalidate_probe_cache();
        Ok::<_, String>(collect_system_report(&data_dir, &models_dir))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn get_recording_state(state: State<'_, AppState>) -> Result<RecordingStatePayload, String> {
    let rec = state.recorder.lock().map_err(|e| e.to_string())?;
    Ok(rec.snapshot_state())
}

#[tauri::command]
pub async fn start_recording(
    app: AppHandle,
    state: State<'_, AppState>,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
) -> Result<RecordingStatePayload, String> {
    // Guard BEFORE touching any window visibility so double-triggering NEVER hides an active HUD!
    {
        let rec = state.recorder.lock().map_err(|e| e.to_string())?;
        if rec.is_active() {
            return Err("A recording is already active".to_string());
        }
    }

    let settings = state.settings.read().map_err(|e| e.to_string())?.clone();
    let save_dir = state.current_save_dir();
    let data_dir = state.data_dir.clone();
    let thumbs_dir = state.thumbs_dir.clone();

    // Instant DWM-flushed hide of overlay & main window so frame 0 never captures a fading overlay
    if let Some(overlay) = app.get_webview_window("overlay") {
        vibrancy::hide_window_instant_for_capture(&overlay);
    }
    if let Some(main_win) = app.get_webview_window("main") {
        vibrancy::hide_window_instant_for_capture(&main_win);
    }

    let rec_arc = state.recorder.clone();
    let sink_for_rec = crate::tauri_event_sink(&app);
    let settings_for_rec = settings.clone();
    let start_res = tokio::task::spawn_blocking(move || {
        let mut rec = rec_arc.lock().map_err(|e| e.to_string())?;
        rec.start(
            &sink_for_rec,
            x,
            y,
            width,
            height,
            &settings_for_rec,
            &data_dir,
            save_dir,
            thumbs_dir,
        )
    })
    .await
    .map_err(|e| e.to_string())?;

    let payload = match start_res {
        Ok(p) => p,
        Err(err) => {
            if let Ok(mut hook) = state.input_hook.lock() {
                hook.stop();
            }
            let _ = crate::commands::window_cmd::show_main_window(app.clone());
            let _ = app.emit("mincapture://capture-error", &err);
            crate::sync_tray_recording_indicator(&app);
            return Err(err);
        }
    };

    position_recorder_helper_windows(&app, x, y, width, height);

    if let Some(hud) = app.get_webview_window("recorder-hud") {
        let _ = vibrancy::set_exclude_from_capture(&hud, settings.recorder.hide_hud_from_capture);
        let _ = hud.show();
    }

    if settings.recorder.show_webcam {
        if let Some(cam) = app.get_webview_window("webcam") {
            let _ = cam.show();
            let _ = app.emit_to("webcam", "mincapture://webcam-active", true);
        }
    }

    let want_clicks = settings.recorder.show_click_effects;
    let want_keys = settings.recorder.show_keystrokes;
    if want_clicks || want_keys {
        if let Ok(mut hook) = state.input_hook.lock() {
            let sink = crate::tauri_event_sink(&app);
            hook.set_enabled_with_filters(&sink, true, want_clicks, want_keys);
        }
        if let Some(ihud) = app.get_webview_window("input-hud") {
            let (vx, vy, vw, vh) = get_virtual_desktop_bounds();
            let _ = vibrancy::set_window_rect_physical_opts(
                &ihud,
                vx,
                vy,
                vw.max(800),
                vh.max(600),
                true,
                false,
            );
            let _ = ihud.set_ignore_cursor_events(true);
        }
    }

    emit_helpers_state(&app, &state);
    crate::sync_tray_recording_indicator(&app);
    Ok(payload)
}

#[tauri::command]
pub async fn pause_recording(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<RecordingStatePayload, String> {
    let rec_arc = state.recorder.clone();
    let sink = crate::tauri_event_sink(&app);
    tokio::task::spawn_blocking(move || {
        let mut rec = rec_arc.lock().map_err(|e| e.to_string())?;
        rec.pause(&sink)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn resume_recording(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<RecordingStatePayload, String> {
    let rec_arc = state.recorder.clone();
    let sink = crate::tauri_event_sink(&app);
    tokio::task::spawn_blocking(move || {
        let mut rec = rec_arc.lock().map_err(|e| e.to_string())?;
        rec.resume(&sink)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn stop_recording(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<CaptureRecord, String> {
    // Immediately turn off floating recording helpers & input hook
    if let Ok(mut hook) = state.input_hook.lock() {
        hook.stop();
    }
    let _ = app.emit_to("webcam", "mincapture://webcam-active", false);
    for label in ["recorder-hud", "webcam", "input-hud"] {
        if let Some(w) = app.get_webview_window(label) {
            let _ = w.hide();
        }
    }
    emit_helpers_state(&app, &state);

    let rec_arc = state.recorder.clone();
    let sink = crate::tauri_event_sink(&app);
    let stop_res = tokio::task::spawn_blocking(move || {
        let mut rec = rec_arc.lock().map_err(|e| e.to_string())?;
        rec.stop(&sink)
    })
    .await
    .map_err(|e| format!("Stop recording task failed: {e}"))?;

    crate::sync_tray_recording_indicator(&app);

    let record = match stop_res {
        Ok(r) => r,
        Err(err) => {
            // Always restore the main window on error and report error to user
            let _ = crate::commands::window_cmd::show_main_window(app.clone());
            let _ = app.emit("mincapture://capture-error", &err);
            return Err(err);
        }
    };

    {
        let db = state.db.lock().map_err(|e| e.to_string())?;
        db.insert_capture(&record).map_err(|e| e.to_string())?;
    }

    let open_studio = state
        .settings
        .read()
        .map(|s| s.open_studio_after_capture)
        .unwrap_or(true);
    if !open_studio {
        crate::notify_media_saved_if_in_tray(&app, false, &record.title, record.duration_ms);
    }

    let _ = app.emit("mincapture://recording-saved", &record);
    Ok(record)
}

#[tauri::command]
pub fn set_recorder_mute(
    app: AppHandle,
    state: State<'_, AppState>,
    mic_muted: Option<bool>,
    system_muted: Option<bool>,
) -> Result<RecordingStatePayload, String> {
    let mut rec = state.recorder.lock().map_err(|e| e.to_string())?;
    let sink = crate::tauri_event_sink(&app);
    rec.set_mute(&sink, mic_muted, system_muted)
}

#[tauri::command]
pub fn toggle_webcam_window(
    app: AppHandle,
    state: State<'_, AppState>,
    visible: Option<bool>,
) -> Result<bool, String> {
    let Some(cam) = app.get_webview_window("webcam") else {
        return Ok(false);
    };
    let next = visible.unwrap_or_else(|| !cam.is_visible().unwrap_or(false));
    if next {
        let _ = cam.show();
    } else {
        let _ = cam.hide();
    }
    let _ = app.emit_to("webcam", "mincapture://webcam-active", next);
    emit_helpers_state(&app, &state);
    Ok(next)
}

#[tauri::command]
pub fn toggle_input_hud(
    app: AppHandle,
    state: State<'_, AppState>,
    enabled: Option<bool>,
) -> Result<bool, String> {
    let settings = state.settings.read().map_err(|e| e.to_string())?.clone();
    let mut hook = state.input_hook.lock().map_err(|e| e.to_string())?;
    let next = enabled.unwrap_or(!hook.is_active());
    // Respect user privacy setting `show_keystrokes`: NEVER force WH_KEYBOARD_LL when user turned it off.
    let mut clicks = settings.recorder.show_click_effects;
    let keys = settings.recorder.show_keystrokes;
    if next && !clicks && !keys {
        clicks = true;
    }
    let sink = crate::tauri_event_sink(&app);
    let active = hook.set_enabled_with_filters(&sink, next, clicks, keys);
    if let Some(win) = app.get_webview_window("input-hud") {
        if active {
            let (vx, vy, vw, vh) = get_virtual_desktop_bounds();
            let _ = vibrancy::set_window_rect_physical_opts(
                &win,
                vx,
                vy,
                vw.max(800),
                vh.max(600),
                true,
                false,
            );
            let _ = win.set_ignore_cursor_events(true);
        } else {
            let _ = win.hide();
        }
    }
    drop(hook);
    emit_helpers_state(&app, &state);
    Ok(active)
}

#[tauri::command]
pub fn cancel_video_export(state: State<'_, AppState>) -> bool {
    state.export_cancel.store(true, Ordering::SeqCst);
    true
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn export_trimmed_video(
    app: AppHandle,
    state: State<'_, AppState>,
    capture_id: String,
    start_sec: f64,
    end_sec: f64,
    format: String,
    gif_fps: Option<u32>,
    gif_width: Option<u32>,
) -> Result<CaptureRecord, String> {
    let source = {
        let db = state.db.lock().map_err(|e| e.to_string())?;
        db.get_capture(&capture_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "Source video not found".to_string())?
    };

    let settings = state.settings.read().map_err(|e| e.to_string())?.clone();
    let save_dir = state.current_save_dir();
    let thumbs_dir = state.thumbs_dir.clone();
    let input_path = PathBuf::from(source.file_path);
    let source_w = source.width;
    let source_h = source.height;
    let template = settings.file_name_template.clone();
    let fps = gif_fps.unwrap_or(15);
    let width = gif_width.unwrap_or(720);
    let cancel = state.export_cancel.clone();
    let sink = crate::tauri_event_sink(&app);

    let cid_for_export = capture_id.clone();
    let record = tokio::task::spawn_blocking(move || {
        export_trimmed_media_with_id(
            &sink,
            &cancel,
            &cid_for_export,
            &input_path,
            source_w,
            source_h,
            &save_dir,
            &thumbs_dir,
            &template,
            start_sec,
            end_sec,
            &format,
            fps,
            width,
        )
    })
    .await
    .map_err(|e| e.to_string())??;

    {
        let db = state.db.lock().map_err(|e| e.to_string())?;
        db.insert_capture(&record).map_err(|e| e.to_string())?;
    }
    let _ = app.emit("mincapture://library-updated", &record.id);

    Ok(record)
}
