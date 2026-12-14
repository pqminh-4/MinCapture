use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::capture::qr_color::{decode_qr_from_rgba, sample_pixel_rgba, PixelColor};
use crate::capture::screen::{
    capture_monitor_target, capture_virtual_desktop, crop_rgba_buffer, encode_fast_bmp_rgba,
    list_monitors_info, persist_capture_files_atomic, prepare_capture_record, save_rgba_as_capture,
};
use crate::platform::{clipboard, vibrancy};
use crate::state::{AppState, MonitorInfo, WindowRectInfo};
use crate::storage::db::CaptureRecord;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureSessionPayload {
    pub session_id: String,
    pub mode: String,
    pub virtual_x: i32,
    pub virtual_y: i32,
    pub width: u32,
    pub height: u32,
    pub monitors: Vec<MonitorInfo>,
    pub windows: Vec<WindowRectInfo>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct CaptureCommittedEvent {
    capture: CaptureRecord,
    open_studio: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct CaptureCountdownEvent {
    remaining_sec: u32,
    active: bool,
}

struct InFlightGuard(Arc<AtomicBool>);
impl Drop for InFlightGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

async fn run_cancellable_countdown(
    app: &AppHandle,
    cancel_flag: &Arc<AtomicBool>,
    delay_seconds: u32,
) -> Result<(), String> {
    if delay_seconds == 0 {
        return Ok(());
    }
    cancel_flag.store(false, Ordering::SeqCst);
    let total_ms = (delay_seconds as u64) * 1000;
    let start = std::time::Instant::now();
    let mut last_emitted: Option<u32> = None;

    loop {
        if cancel_flag.load(Ordering::SeqCst) {
            let _ = app.emit(
                "mincapture://capture-countdown",
                CaptureCountdownEvent {
                    remaining_sec: 0,
                    active: false,
                },
            );
            return Err("Capture countdown cancelled".to_string());
        }
        let elapsed_ms = start.elapsed().as_millis() as u64;
        if elapsed_ms >= total_ms {
            break;
        }
        let rem_sec = (total_ms - elapsed_ms).div_ceil(1000) as u32;
        if last_emitted != Some(rem_sec) {
            last_emitted = Some(rem_sec);
            let _ = app.emit(
                "mincapture://capture-countdown",
                CaptureCountdownEvent {
                    remaining_sec: rem_sec,
                    active: true,
                },
            );
        }
        tokio::time::sleep(std::time::Duration::from_millis(80)).await;
    }

    let _ = app.emit(
        "mincapture://capture-countdown",
        CaptureCountdownEvent {
            remaining_sec: 0,
            active: false,
        },
    );
    Ok(())
}

#[tauri::command]
pub fn cancel_capture_countdown(state: State<'_, AppState>) {
    state
        .capture_countdown_cancel
        .store(true, Ordering::SeqCst);
}

#[tauri::command]
pub async fn start_capture_session(
    app: AppHandle,
    state: State<'_, AppState>,
    mode: String,
    delay_seconds: Option<u32>,
) -> Result<CaptureSessionPayload, String> {
    if state
        .capture_in_flight
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err("Another capture session is currently starting".to_string());
    }
    let _in_flight = InFlightGuard(state.capture_in_flight.clone());

    let delay = delay_seconds.unwrap_or(0).min(15);

    // Hide main window cleanly before freezing desktop so user captures what's behind MinCapture
    let main_was_visible = app
        .get_webview_window("main")
        .map(|w| w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false))
        .unwrap_or(false);

    state
        .restore_main_after_overlay
        .store(main_was_visible, Ordering::SeqCst);

    if main_was_visible {
        if let Some(main_win) = app.get_webview_window("main") {
            vibrancy::hide_window_instant_for_capture(&main_win);
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }

    if let Err(err) = run_cancellable_countdown(&app, &state.capture_countdown_cancel, delay).await
    {
        if state
            .restore_main_after_overlay
            .swap(false, Ordering::SeqCst)
        {
            let _ = crate::commands::window_cmd::show_main_window(app.clone());
        }
        return Err(err);
    }

    let mode_clone = mode.clone();
    let capture_res = tokio::task::spawn_blocking(move || capture_virtual_desktop(&mode_clone))
        .await
        .map_err(|e| format!("Capture task panicked: {e}"))
        .and_then(|r| r);

    let session = match capture_res {
        Ok(s) => s,
        Err(err) => {
            if state
                .restore_main_after_overlay
                .swap(false, Ordering::SeqCst)
            {
                let _ = crate::commands::window_cmd::show_main_window(app.clone());
            }
            return Err(err);
        }
    };

    let payload = CaptureSessionPayload {
        session_id: session.id.clone(),
        mode: session.mode.clone(),
        virtual_x: session.virtual_x,
        virtual_y: session.virtual_y,
        width: session.width,
        height: session.height,
        monitors: session.monitors.clone(),
        windows: session.windows.clone(),
    };

    {
        let mut sessions = state.sessions.write().map_err(|e| e.to_string())?;
        // Keep only the most recent session in RAM to guarantee ultra-low memory footprint
        sessions.clear();
        sessions.insert(session.id.clone(), session);
    }
    {
        let mut active = state.active_session_id.write().map_err(|e| e.to_string())?;
        *active = Some(payload.session_id.clone());
    }

    if let Some(overlay) = app.get_webview_window("overlay") {
        // Position and size spanning the exact virtual desktop BEFORE showing to prevent visual flash
        let _ = vibrancy::set_window_rect_physical(
            &overlay,
            payload.virtual_x,
            payload.virtual_y,
            payload.width as i32,
            payload.height as i32,
        );
        let _ = overlay.show();
        let _ = overlay.set_focus();
        let _ = overlay.emit("mincapture://session-ready", &payload);
    }

    Ok(payload)
}

#[tauri::command]
pub fn get_active_session(state: State<'_, AppState>) -> Result<Option<CaptureSessionPayload>, String> {
    let active_id = state
        .active_session_id
        .read()
        .map_err(|e| e.to_string())?
        .clone();
    let Some(id) = active_id else {
        return Ok(None);
    };
    let sessions = state.sessions.read().map_err(|e| e.to_string())?;
    Ok(sessions.get(&id).map(|s| CaptureSessionPayload {
        session_id: s.id.clone(),
        mode: s.mode.clone(),
        virtual_x: s.virtual_x,
        virtual_y: s.virtual_y,
        width: s.width,
        height: s.height,
        monitors: s.monitors.clone(),
        windows: s.windows.clone(),
    }))
}

#[tauri::command]
pub fn list_monitors() -> Result<Vec<MonitorInfo>, String> {
    list_monitors_info()
}

#[tauri::command]
pub async fn capture_fullscreen_now(
    app: AppHandle,
    state: State<'_, AppState>,
    delay_seconds: Option<u32>,
    monitor_id: Option<u32>,
    capture_all: Option<bool>,
) -> Result<CaptureRecord, String> {
    if state
        .capture_in_flight
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err("Another capture is already in progress".to_string());
    }
    let _in_flight = InFlightGuard(state.capture_in_flight.clone());

    let main_was_visible = app
        .get_webview_window("main")
        .map(|w| w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false))
        .unwrap_or(false);

    if main_was_visible {
        if let Some(main_win) = app.get_webview_window("main") {
            vibrancy::hide_window_instant_for_capture(&main_win);
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }

    let delay = delay_seconds.unwrap_or(0).min(15);
    if let Err(err) = run_cancellable_countdown(&app, &state.capture_countdown_cancel, delay).await
    {
        if main_was_visible {
            let _ = crate::commands::window_cmd::show_main_window(app);
        }
        return Err(err);
    }

    let all_flag = capture_all.unwrap_or(false);
    let img_res =
        tokio::task::spawn_blocking(move || capture_monitor_target(monitor_id, all_flag))
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r);

    let (img, source_label) = match img_res {
        Ok(res) => res,
        Err(err) => {
            if main_was_visible {
                let _ = crate::commands::window_cmd::show_main_window(app);
            }
            return Err(err);
        }
    };

    let settings = state.settings.read().map_err(|e| e.to_string())?.clone();
    let save_dir = state.current_save_dir();
    let (record, ext) = prepare_capture_record(
        &img,
        &save_dir,
        &state.thumbs_dir,
        &settings.file_name_template,
        &settings.image_format,
        "screenshot",
        Some(source_label),
    )?;

    // Cache uncompressed BMP in RAM (< 5ms) so Studio renders the screenshot instantaneously
    let fast_bmp = Arc::new(encode_fast_bmp_rgba(img.width(), img.height(), img.as_raw()));
    if let Ok(mut cache) = state.instant_previews.write() {
        if cache.len() >= 4 {
            cache.clear();
        }
        cache.insert(record.id.clone(), fast_bmp);
    }

    {
        let db = state.db.lock().map_err(|e| e.to_string())?;
        db.insert_capture(&record).map_err(|e| e.to_string())?;
    }

    // Respect `open_studio_after_capture`: restore Main window if it was open OR user wants Studio
    if main_was_visible || settings.open_studio_after_capture {
        if let Some(main_win) = app.get_webview_window("main") {
            vibrancy::restore_window_after_capture(&main_win);
        }
    }

    let _ = app.emit("mincapture://library-updated", &record.id);

    // Offload disk persistence, thumbnail, clipboard, and queued FTS5 OCR indexing
    let app_clone = app.clone();
    let db_arc = state.db.clone();
    let previews_arc = state.instant_previews.clone();
    let rec_id = record.id.clone();
    let file_path_str = record.file_path.clone();
    let file_path = PathBuf::from(&record.file_path);
    let thumb_path = record.thumb_path.clone().map(PathBuf::from);
    let auto_copy = settings.auto_copy_screenshot;
    let auto_index = settings.ocr.auto_index_captures;

    std::thread::spawn(move || {
        if auto_copy {
            if let Err(err) = clipboard::copy_rgba_to_clipboard(
                img.width() as usize,
                img.height() as usize,
                img.as_raw(),
            ) {
                tracing::warn!("Fullscreen auto-copy failed: {err}");
            }
        }

        match persist_capture_files_atomic(&img, &file_path, thumb_path.as_deref(), &ext) {
            Ok(size) => {
                if let Ok(db) = db_arc.lock() {
                    let _ = db.update_file_size(&rec_id, size);
                }
                if let Ok(mut cache) = previews_arc.write() {
                    cache.remove(&rec_id);
                }
                if auto_index {
                    let st = app_clone.state::<AppState>();
                    crate::commands::ocr_cmd::spawn_background_ocr_index(
                        &app_clone,
                        &st,
                        rec_id.clone(),
                        file_path_str,
                    );
                }
            }
            Err(err) => {
                tracing::error!("Failed persisting fullscreen capture to disk: {err}");
                let _ = app_clone.emit("mincapture://capture-error", err);
            }
        }
    });

    Ok(record)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn commit_region_capture(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    action: String,
    source_app: Option<String>,
) -> Result<CaptureRecord, String> {
    if let Some(overlay) = app.get_webview_window("overlay") {
        vibrancy::hide_window_instant_for_capture(&overlay);
    }

    let (rgba_arc, session_w, session_h) = {
        let sessions = state.sessions.read().map_err(|e| e.to_string())?;
        let session = sessions
            .get(&session_id)
            .ok_or_else(|| "Capture session expired".to_string())?;
        (session.rgba.clone(), session.width, session.height)
    };

    let settings = state.settings.read().map_err(|e| e.to_string())?.clone();
    let save_dir = state.current_save_dir();
    let thumbs_dir = state.thumbs_dir.clone();
    let template = settings.file_name_template.clone();
    let format = settings.image_format.clone();
    let should_copy = action == "copy" || settings.auto_copy_screenshot;

    let (record, copy_err) = tokio::task::spawn_blocking(move || -> Result<(CaptureRecord, Option<String>), String> {
        let cropped = crop_rgba_buffer(&rgba_arc, session_w, session_h, x, y, width, height)?;
        let mut copy_err = None;
        if should_copy {
            if let Err(err) = clipboard::copy_rgba_to_clipboard(
                cropped.width() as usize,
                cropped.height() as usize,
                cropped.as_raw(),
            ) {
                copy_err = Some(err);
            }
        }
        let rec = save_rgba_as_capture(
            &cropped,
            &save_dir,
            &thumbs_dir,
            &template,
            &format,
            "screenshot",
            source_app,
        )?;
        Ok((rec, copy_err))
    })
    .await
    .map_err(|e| format!("Commit task error: {e}"))??;

    if let Some(err) = copy_err {
        tracing::warn!("Clipboard copy warning during region commit: {err}");
    }

    {
        let db = state.db.lock().map_err(|e| e.to_string())?;
        db.insert_capture(&record).map_err(|e| e.to_string())?;
    }

    crate::commands::ocr_cmd::spawn_background_ocr_index(
        &app,
        &state,
        record.id.clone(),
        record.file_path.clone(),
    );

    if action == "pin" {
        if let Err(err) = crate::commands::window_cmd::create_pin_window_inner(
            &app,
            &state,
            record.file_path.clone(),
            Some(record.id.clone()),
            record.width,
            record.height,
        ) {
            tracing::warn!("Failed opening pin window: {err}");
        }
    }

    // Free large desktop frame buffer immediately
    if let Ok(mut sessions) = state.sessions.write() {
        sessions.remove(&session_id);
    }
    if let Ok(mut active) = state.active_session_id.write() {
        *active = None;
    }

    let was_from_main = state
        .restore_main_after_overlay
        .swap(false, Ordering::SeqCst);

    let open_studio =
        action == "studio" || (action == "save" && settings.open_studio_after_capture);
    let _ = app.emit(
        "mincapture://capture-committed",
        CaptureCommittedEvent {
            capture: record.clone(),
            open_studio,
        },
    );
    let _ = app.emit("mincapture://library-updated", &record.id);

    // If user triggered capture from Main Window and chose Copy/Save without Studio, restore Main Window cleanly
    if !open_studio && action != "pin" && was_from_main {
        let _ = crate::commands::window_cmd::show_main_window(app);
    }

    Ok(record)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn save_annotated_image(
    app: AppHandle,
    state: State<'_, AppState>,
    base64_png: String,
    capture_id: Option<String>,
    title: Option<String>,
    copy_to_clipboard: bool,
    save_as_new: bool,
    clipboard_only: Option<bool>,
) -> Result<Option<CaptureRecord>, String> {
    let only_clipboard = clipboard_only.unwrap_or(false);

    let rgba = tokio::task::spawn_blocking(move || -> Result<image::RgbaImage, String> {
        let raw_b64 = base64_png
            .strip_prefix("data:image/png;base64,")
            .or_else(|| base64_png.split_once(",").map(|(_, rest)| rest))
            .unwrap_or(&base64_png);
        let bytes = BASE64
            .decode(raw_b64)
            .map_err(|e| format!("Invalid image base64: {e}"))?;
        let dyn_img = image::load_from_memory(&bytes).map_err(|e| e.to_string())?;
        Ok(dyn_img.to_rgba8())
    })
    .await
    .map_err(|e| format!("Image decode task failed: {e}"))??;

    if copy_to_clipboard || only_clipboard {
        let rgba_w = rgba.width() as usize;
        let rgba_h = rgba.height() as usize;
        let raw_clone = rgba.as_raw().to_vec();
        tokio::task::spawn_blocking(move || {
            clipboard::copy_rgba_to_clipboard(rgba_w, rgba_h, &raw_clone)
        })
        .await
        .map_err(|e| e.to_string())??;
    }

    if only_clipboard {
        return Ok(None);
    }

    let settings = state.settings.read().map_err(|e| e.to_string())?.clone();
    let save_dir = state.current_save_dir();

    if !save_as_new {
        if let Some(cid) = capture_id {
            let existing = {
                let db = state.db.lock().map_err(|e| e.to_string())?;
                db.get_capture(&cid).map_err(|e| e.to_string())?
            };
            if let Some(mut rec) = existing {
                let target_path = PathBuf::from(&rec.file_path);
                let target_thumb = rec.thumb_path.clone().map(PathBuf::from);
                let target_ext = target_path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|s| s.to_ascii_lowercase())
                    .filter(|s| matches!(s.as_str(), "png" | "jpg" | "jpeg" | "webp"))
                    .unwrap_or_else(|| "png".to_string());
                let w = rgba.width();
                let h = rgba.height();

                let new_size = tokio::task::spawn_blocking(move || {
                    persist_capture_files_atomic(
                        &rgba,
                        &target_path,
                        target_thumb.as_deref(),
                        &target_ext,
                    )
                })
                .await
                .map_err(|e| format!("Overwrite save task failed: {e}"))??;

                rec.width = w;
                rec.height = h;
                rec.file_size_bytes = new_size;
                {
                    let db = state.db.lock().map_err(|e| e.to_string())?;
                    db.update_dimensions_and_size(&cid, w, h, new_size)
                        .map_err(|e| e.to_string())?;
                }
                if let Ok(mut cache) = state.instant_previews.write() {
                    cache.remove(&cid);
                }
                crate::commands::ocr_cmd::spawn_background_ocr_index(
                    &app,
                    &state,
                    rec.id.clone(),
                    rec.file_path.clone(),
                );
                let _ = app.emit("mincapture://library-updated", &rec.id);
                return Ok(Some(rec));
            }
        }
    }

    let thumbs_dir = state.thumbs_dir.clone();
    let template = settings.file_name_template.clone();
    let format = settings.image_format.clone();
    let mut record = tokio::task::spawn_blocking(move || {
        save_rgba_as_capture(
            &rgba,
            &save_dir,
            &thumbs_dir,
            &template,
            &format,
            "screenshot",
            Some("MinCapture Studio".to_string()),
        )
    })
    .await
    .map_err(|e| format!("Save-as-new task failed: {e}"))??;

    if let Some(custom_title) = title.filter(|t| !t.trim().is_empty()) {
        record.title = custom_title;
    }

    {
        let db = state.db.lock().map_err(|e| e.to_string())?;
        db.insert_capture(&record).map_err(|e| e.to_string())?;
    }

    crate::commands::ocr_cmd::spawn_background_ocr_index(
        &app,
        &state,
        record.id.clone(),
        record.file_path.clone(),
    );
    let _ = app.emit("mincapture://library-updated", &record.id);

    Ok(Some(record))
}

#[tauri::command]
pub async fn scan_qr_in_session(
    state: State<'_, AppState>,
    session_id: String,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
) -> Result<Option<String>, String> {
    let (rgba_arc, session_w, session_h) = {
        let sessions = state.sessions.read().map_err(|e| e.to_string())?;
        let session = sessions
            .get(&session_id)
            .ok_or_else(|| "Capture session expired".to_string())?;
        (session.rgba.clone(), session.width, session.height)
    };

    tokio::task::spawn_blocking(move || {
        let cropped = crop_rgba_buffer(&rgba_arc, session_w, session_h, x, y, width, height)?;
        Ok(decode_qr_from_rgba(&cropped))
    })
    .await
    .map_err(|e| format!("QR scan task failed: {e}"))?
}

#[tauri::command]
pub fn sample_session_pixel(
    state: State<'_, AppState>,
    session_id: String,
    x: u32,
    y: u32,
) -> Result<PixelColor, String> {
    let sessions = state.sessions.read().map_err(|e| e.to_string())?;
    let session = sessions
        .get(&session_id)
        .ok_or_else(|| "Capture session expired".to_string())?;
    sample_pixel_rgba(&session.rgba, session.width, session.height, x, y)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn run_scrolling_capture(
    app: AppHandle,
    state: State<'_, AppState>,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    max_frames: Option<usize>,
    step_delay_ms: Option<u64>,
) -> Result<CaptureRecord, String> {
    if let Some(overlay) = app.get_webview_window("overlay") {
        vibrancy::hide_window_instant_for_capture(&overlay);
    }
    // Free cached frozen screenshot session immediately
    if let Ok(mut sessions) = state.sessions.write() {
        sessions.clear();
    }
    if let Ok(mut active) = state.active_session_id.write() {
        *active = None;
    }

    tokio::time::sleep(std::time::Duration::from_millis(160)).await;

    let was_from_main = state
        .restore_main_after_overlay
        .swap(false, Ordering::SeqCst);

    let max_f = max_frames.unwrap_or(18).clamp(2, 60);
    let delay = step_delay_ms.unwrap_or(260).clamp(120, 1500);
    let sink_for_scroll = crate::tauri_event_sink(&app);
    let stitched_res = tokio::task::spawn_blocking(move || {
        crate::capture::scroll::capture_scrolling_region(
            Some(&sink_for_scroll),
            x,
            y,
            width,
            height,
            max_f,
            delay,
        )
    })
    .await
    .map_err(|e| format!("Scroll task error: {e}"))
    .and_then(|r| r);

    let stitched = match stitched_res {
        Ok(img) => img,
        Err(err) => {
            if was_from_main {
                let _ = crate::commands::window_cmd::show_main_window(app);
            }
            return Err(err);
        }
    };

    let settings = state.settings.read().map_err(|e| e.to_string())?.clone();
    let save_dir = state.current_save_dir();
    let thumbs_dir = state.thumbs_dir.clone();
    let template = settings.file_name_template.clone();
    let format = settings.image_format.clone();
    let auto_copy = settings.auto_copy_screenshot;

    let record = tokio::task::spawn_blocking(move || -> Result<CaptureRecord, String> {
        if auto_copy {
            let _ = clipboard::copy_rgba_to_clipboard(
                stitched.width() as usize,
                stitched.height() as usize,
                stitched.as_raw(),
            );
        }
        save_rgba_as_capture(
            &stitched,
            &save_dir,
            &thumbs_dir,
            &template,
            &format,
            "scroll",
            Some("Scrolling Capture".to_string()),
        )
    })
    .await
    .map_err(|e| format!("Scroll save task failed: {e}"))??;

    {
        let db = state.db.lock().map_err(|e| e.to_string())?;
        db.insert_capture(&record).map_err(|e| e.to_string())?;
    }

    crate::commands::ocr_cmd::spawn_background_ocr_index(
        &app,
        &state,
        record.id.clone(),
        record.file_path.clone(),
    );

    let _ = app.emit(
        "mincapture://capture-committed",
        CaptureCommittedEvent {
            capture: record.clone(),
            open_studio: true,
        },
    );
    let _ = app.emit("mincapture://library-updated", &record.id);

    // Ensure Path import isn't unused
    let _ = Path::new(&record.file_path);

    Ok(record)
}
