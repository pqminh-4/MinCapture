use tauri::{AppHandle, Emitter, Manager, State};

use crate::broadcast::model::{
    BroadcastDeviceInventory, BroadcastProject, BroadcastRuntimeStatus,
};
use crate::broadcast::sources::webcam::list_webcams;
use crate::broadcast::virtual_cam::{
    inspect_driver_status, register_driver, unregister_driver, VirtualCamDriverStatus,
};
use crate::capture::screen::list_monitors_info;
use crate::platform::{vibrancy, windows_info::enumerate_visible_windows};
use crate::recorder::probe::probe_hardware;
use crate::state::AppState;
use crate::storage::db::CaptureRecord;

fn extract_hotkey_signature(proj: &BroadcastProject) -> (String, Vec<(String, Option<String>)>) {
    (
        proj.output.replay_hotkey.clone(),
        proj.scenes
            .iter()
            .map(|s| (s.id.clone(), s.hotkey.clone()))
            .collect(),
    )
}

pub fn emit_broadcast_project_sanitized(app: &AppHandle, project: &BroadcastProject) {
    let sanitized = project.sanitized_for_ui();
    let _ = app.emit_to("main", "mincapture://broadcast-project-updated", &sanitized);
    let _ = app.emit_to(
        "broadcast",
        "mincapture://broadcast-project-updated",
        &sanitized,
    );
}

#[tauri::command]
pub fn broadcast_get_project(state: State<'_, AppState>) -> Result<BroadcastProject, String> {
    state.broadcast.get_project_sanitized()
}

#[tauri::command]
pub fn broadcast_get_rtmp_stream_key(state: State<'_, AppState>) -> Result<String, String> {
    state.broadcast.get_rtmp_stream_key()
}

#[tauri::command]
pub fn broadcast_set_rtmp_stream_key(
    app: AppHandle,
    state: State<'_, AppState>,
    stream_key: String,
) -> Result<BroadcastProject, String> {
    let updated = state.broadcast.set_rtmp_stream_key(stream_key)?;
    emit_broadcast_project_sanitized(&app, &updated);
    Ok(updated)
}

#[tauri::command]
pub fn broadcast_update_project(
    app: AppHandle,
    state: State<'_, AppState>,
    project: BroadcastProject,
) -> Result<BroadcastProject, String> {
    let prev_sig = state
        .broadcast
        .get_project()
        .ok()
        .map(|p| extract_hotkey_signature(&p));

    let saved = state.broadcast.update_project(project)?;
    let next_sig = extract_hotkey_signature(&saved);

    // Only re-register Win32 global hotkeys when scene or replay hotkeys actually changed
    // (avoids unregister_all()/register thrashing at 25 Hz during canvas drags & fader moves!)
    if prev_sig.as_ref() != Some(&next_sig) {
        if let Ok(settings) = state.settings.read() {
            let failed = crate::register_hotkeys(&app, &settings.hotkeys);
            if !failed.is_empty() {
                let _ = app.emit("mincapture://hotkey-warning", &failed);
            }
        }
    }

    // Keep Main Window and Broadcast Popout 100% synchronized without leaking stream keys
    emit_broadcast_project_sanitized(&app, &saved);
    Ok(saved)
}

#[tauri::command]
pub async fn broadcast_list_devices() -> Result<BroadcastDeviceInventory, String> {
    tokio::task::spawn_blocking(|| {
        let monitors = list_monitors_info().unwrap_or_default();
        let windows = enumerate_visible_windows();
        let webcams = list_webcams();
        let probe = probe_hardware();

        BroadcastDeviceInventory {
            monitors,
            windows,
            webcams,
            audio_outputs: probe.audio_output_devices,
            audio_inputs: probe.audio_input_devices,
            encoders: probe.encoders,
            recommended_encoder: probe.recommended_encoder,
        }
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn broadcast_get_status(state: State<'_, AppState>) -> BroadcastRuntimeStatus {
    state.broadcast.snapshot_status(&state.current_save_dir())
}

#[tauri::command]
pub fn broadcast_start_preview(
    app: AppHandle,
    state: State<'_, AppState>,
) -> BroadcastRuntimeStatus {
    state
        .broadcast
        .start_preview(crate::tauri_event_sink(&app), state.current_save_dir())
}

#[tauri::command]
pub fn broadcast_stop_preview(state: State<'_, AppState>) -> BroadcastRuntimeStatus {
    state
        .broadcast
        .stop_preview_if_idle(&state.current_save_dir())
}

#[tauri::command]
pub fn broadcast_trigger_transition(
    app: AppHandle,
    state: State<'_, AppState>,
    target_scene_id: Option<String>,
    instant: Option<bool>,
) {
    if let Some(updated) = state
        .broadcast
        .trigger_transition(target_scene_id, instant.unwrap_or(false))
    {
        emit_broadcast_project_sanitized(&app, &updated);
    }
}

#[tauri::command]
pub fn broadcast_set_tbar(state: State<'_, AppState>, progress: f32) {
    state.broadcast.set_tbar(progress);
}

#[tauri::command]
pub async fn broadcast_start_record(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<BroadcastRuntimeStatus, String> {
    let broadcast = state.broadcast.clone();
    let save_dir = state.current_save_dir();
    let sink = crate::tauri_event_sink(&app);
    let res = tokio::task::spawn_blocking(move || broadcast.start_record(sink, save_dir))
        .await
        .map_err(|e| e.to_string())?;
    crate::sync_tray_recording_indicator(&app);
    res
}

#[tauri::command]
pub async fn broadcast_pause_record(
    state: State<'_, AppState>,
) -> Result<BroadcastRuntimeStatus, String> {
    let broadcast = state.broadcast.clone();
    let save_dir = state.current_save_dir();
    tokio::task::spawn_blocking(move || broadcast.pause_record(&save_dir))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn broadcast_resume_record(
    state: State<'_, AppState>,
) -> Result<BroadcastRuntimeStatus, String> {
    let broadcast = state.broadcast.clone();
    let save_dir = state.current_save_dir();
    tokio::task::spawn_blocking(move || broadcast.resume_record(&save_dir))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn broadcast_stop_record(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<CaptureRecord, String> {
    let broadcast = state.broadcast.clone();
    let save_dir = state.current_save_dir();
    let thumbs_dir = state.thumbs_dir.clone();
    let template = state
        .settings
        .read()
        .map(|s| s.file_name_template.clone())
        .unwrap_or_else(|_| "MinCapture_{YYYY}-{MM}-{DD}_{HH}-{mm}-{ss}".to_string());

    let record = tokio::task::spawn_blocking(move || {
        broadcast.stop_record(&save_dir, &thumbs_dir, &template)
    })
    .await
    .map_err(|e| e.to_string())??;

    {
        let db = state.db.lock().map_err(|e| e.to_string())?;
        db.insert_capture(&record).map_err(|e| e.to_string())?;
    }

    let _ = app.emit("mincapture://library-updated", &record.id);
    crate::sync_tray_recording_indicator(&app);
    crate::notify_media_saved_if_in_tray(&app, false, &record.title, record.duration_ms);
    Ok(record)
}

#[tauri::command]
pub async fn broadcast_start_replay(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<BroadcastRuntimeStatus, String> {
    let broadcast = state.broadcast.clone();
    let save_dir = state.current_save_dir();
    let sink = crate::tauri_event_sink(&app);
    tokio::task::spawn_blocking(move || broadcast.start_replay(sink, save_dir))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn broadcast_save_replay(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<CaptureRecord, String> {
    let broadcast = state.broadcast.clone();
    let save_dir = state.current_save_dir();
    let thumbs_dir = state.thumbs_dir.clone();
    let template = state
        .settings
        .read()
        .map(|s| s.file_name_template.clone())
        .unwrap_or_else(|_| "MinCapture_Replay_{YYYY}-{MM}-{DD}_{HH}-{mm}-{ss}".to_string());

    let record = tokio::task::spawn_blocking(move || {
        broadcast.save_replay(&save_dir, &thumbs_dir, &template)
    })
    .await
    .map_err(|e| e.to_string())??;

    {
        let db = state.db.lock().map_err(|e| e.to_string())?;
        db.insert_capture(&record).map_err(|e| e.to_string())?;
    }

    let _ = app.emit("mincapture://library-updated", &record.id);
    crate::notify_media_saved_if_in_tray(&app, true, &record.title, record.duration_ms);
    Ok(record)
}

#[tauri::command]
pub async fn broadcast_stop_replay(state: State<'_, AppState>) -> Result<BroadcastRuntimeStatus, String> {
    let broadcast = state.broadcast.clone();
    let save_dir = state.current_save_dir();
    tokio::task::spawn_blocking(move || broadcast.stop_replay(&save_dir))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn broadcast_start_stream(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<BroadcastRuntimeStatus, String> {
    let broadcast = state.broadcast.clone();
    let save_dir = state.current_save_dir();
    let sink = crate::tauri_event_sink(&app);
    let res = tokio::task::spawn_blocking(move || broadcast.start_stream(sink, save_dir))
        .await
        .map_err(|e| e.to_string())?;
    crate::sync_tray_recording_indicator(&app);
    res
}

#[tauri::command]
pub async fn broadcast_stop_stream(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<BroadcastRuntimeStatus, String> {
    let broadcast = state.broadcast.clone();
    let save_dir = state.current_save_dir();
    let st = tokio::task::spawn_blocking(move || broadcast.stop_stream(&save_dir))
        .await
        .map_err(|e| e.to_string())?;
    crate::sync_tray_recording_indicator(&app);
    Ok(st)
}

#[tauri::command]
pub fn broadcast_vcam_driver_status(state: State<'_, AppState>) -> VirtualCamDriverStatus {
    inspect_driver_status(&state.data_dir)
}

#[tauri::command]
pub async fn broadcast_register_vcam(
    state: State<'_, AppState>,
) -> Result<VirtualCamDriverStatus, String> {
    let data_dir = state.data_dir.clone();
    tokio::task::spawn_blocking(move || register_driver(&data_dir))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn broadcast_unregister_vcam(
    state: State<'_, AppState>,
) -> Result<VirtualCamDriverStatus, String> {
    let data_dir = state.data_dir.clone();
    tokio::task::spawn_blocking(move || unregister_driver(&data_dir))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn broadcast_start_virtual_cam(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<BroadcastRuntimeStatus, String> {
    let driver = inspect_driver_status(&state.data_dir);
    if !driver.registered {
        return Err(
            "MinCapture Virtual Camera is not registered with Windows yet. Please click Install / Register Virtual Camera (1-click) first."
                .to_string(),
        );
    }
    let broadcast = state.broadcast.clone();
    let save_dir = state.current_save_dir();
    let sink = crate::tauri_event_sink(&app);
    let res = tokio::task::spawn_blocking(move || broadcast.start_virtual_cam(sink, save_dir))
        .await
        .map_err(|e| e.to_string())?;
    crate::sync_tray_recording_indicator(&app);
    res
}

#[tauri::command]
pub async fn broadcast_stop_virtual_cam(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<BroadcastRuntimeStatus, String> {
    let broadcast = state.broadcast.clone();
    let save_dir = state.current_save_dir();
    let st = tokio::task::spawn_blocking(move || broadcast.stop_virtual_cam(&save_dir))
        .await
        .map_err(|e| e.to_string())?;
    crate::sync_tray_recording_indicator(&app);
    Ok(st)
}

#[tauri::command]
pub fn broadcast_fetch_preview_frame(
    state: State<'_, AppState>,
    target: String,
    since_seq: u64,
) -> tauri::ipc::Response {
    let is_preview = target == "preview";
    match state.broadcast.latest_preview_packet(is_preview, since_seq) {
        Some(pkt) => tauri::ipc::Response::new(pkt.as_ref().clone()),
        None => tauri::ipc::Response::new(Vec::new()),
    }
}

#[tauri::command]
pub fn broadcast_set_preview_visible(
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
    visible: bool,
) {
    state
        .broadcast
        .set_window_preview_visible(window.label(), visible);
}

#[tauri::command]
pub fn open_broadcast_popout(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    state
        .broadcast
        .set_window_preview_visible("broadcast", true);
    let (alpha, theme_mode) = state
        .settings
        .read()
        .map(|s| (s.glass_alpha, s.theme_mode.clone()))
        .unwrap_or_else(|_| (205, "dark".to_string()));
    if let Some(win) = app.get_webview_window("broadcast") {
        let _ = vibrancy::apply_obsidian_glass(&win, alpha, &theme_mode);
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
        let _ = app.emit_to("broadcast", "mincapture://broadcast-popout-visible", true);
    }
    Ok(())
}

#[tauri::command]
pub fn close_broadcast_popout(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    state
        .broadcast
        .set_window_preview_visible("broadcast", false);
    if let Some(win) = app.get_webview_window("broadcast") {
        let _ = win.hide();
        let _ = app.emit_to("broadcast", "mincapture://broadcast-popout-visible", false);
    }
    Ok(())
}
