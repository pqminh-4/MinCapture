use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};

use tauri::{AppHandle, Emitter, State};

use crate::capture::screen::crop_rgba_buffer;
use crate::ocr::engine::LocalOcrManager;
use crate::ocr::models::{
    download_default_models_with_progress, import_local_models, inspect_model_status,
};
use crate::ocr::{OcrModelStatus, OcrResult};
use crate::platform::clipboard;
use crate::state::AppState;
use crate::storage::db::Database;

#[derive(serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct OcrToastPayload {
    text: String,
    elapsed_ms: u64,
}

#[derive(serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct CaptureOcrUpdatedEvent {
    pub capture_id: String,
    pub ocr_text: String,
    pub ocr_blocks_json: Option<String>,
}

struct BusyFlagGuard(Arc<AtomicBool>);
impl Drop for BusyFlagGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

struct OcrIndexJob {
    app: AppHandle,
    db: Arc<Mutex<Database>>,
    ocr: Arc<Mutex<LocalOcrManager>>,
    models_dir: PathBuf,
    capture_id: String,
    file_path: String,
    engine_pref: String,
    language: String,
    keep_indent: bool,
}

static OCR_INDEX_QUEUE: OnceLock<mpsc::SyncSender<OcrIndexJob>> = OnceLock::new();

fn ocr_index_sender() -> &'static mpsc::SyncSender<OcrIndexJob> {
    OCR_INDEX_QUEUE.get_or_init(|| {
        let (tx, rx) = mpsc::sync_channel::<OcrIndexJob>(32);
        let _ = std::thread::Builder::new()
            .name("mincapture-ocr-indexer".into())
            .spawn(move || {
                while let Ok(job) = rx.recv() {
                    let Ok(img) = image::open(&job.file_path) else {
                        continue;
                    };
                    let rgba = img.to_rgba8();
                    let res = {
                        let Ok(mut mgr) = job.ocr.lock() else {
                            continue;
                        };
                        mgr.recognize_with_language(
                            &job.models_dir,
                            &rgba,
                            &job.engine_pref,
                            &job.language,
                            job.keep_indent,
                        )
                    };
                    if let Ok(ocr) = res {
                        if !ocr.full_text.trim().is_empty() {
                            let blocks_json = serde_json::to_string(&ocr.blocks).ok();
                            if let Ok(db) = job.db.lock() {
                                let _ = db.update_ocr(
                                    &job.capture_id,
                                    &ocr.full_text,
                                    blocks_json.as_deref(),
                                );
                            }
                            let _ = job.app.emit(
                                "mincapture://capture-ocr-updated",
                                CaptureOcrUpdatedEvent {
                                    capture_id: job.capture_id,
                                    ocr_text: ocr.full_text,
                                    ocr_blocks_json: blocks_json,
                                },
                            );
                        }
                    }
                }
            });
        tx
    })
}

pub fn validate_allowed_image_path(state: &AppState, raw_path: &str) -> Result<PathBuf, String> {
    let path = PathBuf::from(raw_path);
    if !path.is_file() {
        return Err("Image file does not exist".to_string());
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "bmp" | "gif") {
        return Err("Unsupported image file extension".to_string());
    }

    let canon = std::fs::canonicalize(&path).map_err(|e| format!("Invalid image path: {e}"))?;
    let allowed_roots = [
        state.current_save_dir(),
        state.captures_dir.clone(),
        state.thumbs_dir.clone(),
        state.data_dir.clone(),
    ];
    let in_allowed_root = allowed_roots.iter().any(|root| {
        std::fs::canonicalize(root)
            .map(|rc| canon.starts_with(&rc))
            .unwrap_or(false)
    });
    if in_allowed_root {
        return Ok(canon);
    }

    // Also allow paths explicitly tracked in SQLite or currently pinned
    if let Ok(db) = state.db.lock() {
        if db.has_tracked_path(raw_path) {
            return Ok(canon);
        }
    }
    if let Ok(pins) = state.pins.read() {
        if pins.values().any(|p| Path::new(&p.file_path) == path) {
            return Ok(canon);
        }
    }

    Err("Access denied: image path is outside MinCapture library".to_string())
}

#[tauri::command]
pub fn get_ocr_model_status(state: State<'_, AppState>) -> OcrModelStatus {
    inspect_model_status(&state.models_dir)
}

#[tauri::command]
pub async fn download_ocr_models(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<OcrModelStatus, String> {
    if state
        .ocr_download_busy
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err("OCR model download or import is already in progress".to_string());
    }
    let _guard = BusyFlagGuard(state.ocr_download_busy.clone());

    let models_dir = state.models_dir.clone();
    let sink = crate::tauri_event_sink(&app);
    let status = download_default_models_with_progress(&models_dir, Some(&sink)).await?;
    if let Ok(mut guard) = state.ocr.lock() {
        guard.invalidate();
    }
    Ok(status)
}

#[tauri::command]
pub async fn import_local_ocr_models(
    state: State<'_, AppState>,
    det_path: String,
    rec_path: String,
    dict_path: String,
) -> Result<OcrModelStatus, String> {
    if state
        .ocr_download_busy
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err("OCR model download or import is already in progress".to_string());
    }
    let _guard = BusyFlagGuard(state.ocr_download_busy.clone());

    let models_dir = state.models_dir.clone();
    let status = tokio::task::spawn_blocking(move || {
        import_local_models(
            &models_dir,
            &PathBuf::from(det_path),
            &PathBuf::from(rec_path),
            &PathBuf::from(dict_path),
        )
    })
    .await
    .map_err(|e| e.to_string())??;

    if let Ok(mut guard) = state.ocr.lock() {
        guard.invalidate();
    }
    Ok(status)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn ocr_session_region(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    preserve_code_indent: Option<bool>,
) -> Result<OcrResult, String> {
    let cropped = {
        let sessions = state.sessions.read().map_err(|e| e.to_string())?;
        let session = sessions
            .get(&session_id)
            .ok_or_else(|| "Capture session expired".to_string())?;
        crop_rgba_buffer(&session.rgba, session.width, session.height, x, y, width, height)?
    };

    let settings = state.settings.read().map_err(|e| e.to_string())?.clone();
    let ocr_arc = state.ocr.clone();
    let models_dir = state.models_dir.clone();
    let engine_pref = settings.ocr.engine.clone();
    let language = settings.ocr.language.clone();
    let keep_indent = preserve_code_indent.unwrap_or(settings.ocr.preserve_code_indent);

    let result = tokio::task::spawn_blocking(move || {
        let mut mgr = ocr_arc.lock().map_err(|e| e.to_string())?;
        mgr.recognize_with_language(&models_dir, &cropped, &engine_pref, &language, keep_indent)
    })
    .await
    .map_err(|e| e.to_string())??;

    if settings.ocr.auto_copy && !result.full_text.trim().is_empty() {
        let _ = clipboard::copy_text_to_clipboard(&result.full_text);
        let _ = app.emit(
            "mincapture://ocr-toast",
            OcrToastPayload {
                text: result.full_text.clone(),
                elapsed_ms: result.elapsed_ms,
            },
        );
    }

    Ok(result)
}

#[tauri::command]
pub async fn ocr_capture_file(
    app: AppHandle,
    state: State<'_, AppState>,
    capture_id: String,
    preserve_code_indent: Option<bool>,
) -> Result<OcrResult, String> {
    let record = {
        let db = state.db.lock().map_err(|e| e.to_string())?;
        db.get_capture(&capture_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "Capture not found".to_string())?
    };

    let settings = state.settings.read().map_err(|e| e.to_string())?.clone();
    let ocr_arc = state.ocr.clone();
    let models_dir = state.models_dir.clone();
    let engine_pref = settings.ocr.engine.clone();
    let language = settings.ocr.language.clone();
    let keep_indent = preserve_code_indent.unwrap_or(settings.ocr.preserve_code_indent);
    let file_path = record.file_path.clone();

    let result = tokio::task::spawn_blocking(move || {
        let rgba = image::open(&file_path)
            .map_err(|e| format!("Cannot open image for OCR: {e}"))?
            .to_rgba8();
        let mut mgr = ocr_arc.lock().map_err(|e| e.to_string())?;
        mgr.recognize_with_language(&models_dir, &rgba, &engine_pref, &language, keep_indent)
    })
    .await
    .map_err(|e| e.to_string())??;

    // Persist OCR text & bounding boxes into SQLite + FTS5 index!
    let blocks_json = serde_json::to_string(&result.blocks).ok();
    {
        let db = state.db.lock().map_err(|e| e.to_string())?;
        db.update_ocr(&capture_id, &result.full_text, blocks_json.as_deref())
            .map_err(|e| e.to_string())?;
    }
    let _ = app.emit(
        "mincapture://capture-ocr-updated",
        CaptureOcrUpdatedEvent {
            capture_id,
            ocr_text: result.full_text.clone(),
            ocr_blocks_json: blocks_json,
        },
    );

    Ok(result)
}

#[tauri::command]
pub async fn ocr_image_path(
    state: State<'_, AppState>,
    file_path: String,
    preserve_code_indent: Option<bool>,
) -> Result<OcrResult, String> {
    let safe_path = validate_allowed_image_path(&state, &file_path)?;

    let settings = state.settings.read().map_err(|e| e.to_string())?.clone();
    let ocr_arc = state.ocr.clone();
    let models_dir = state.models_dir.clone();
    let engine_pref = settings.ocr.engine.clone();
    let language = settings.ocr.language.clone();
    let keep_indent = preserve_code_indent.unwrap_or(settings.ocr.preserve_code_indent);

    tokio::task::spawn_blocking(move || {
        let rgba = image::open(&safe_path)
            .map_err(|e| format!("Cannot open image: {e}"))?
            .to_rgba8();
        let mut mgr = ocr_arc.lock().map_err(|e| e.to_string())?;
        mgr.recognize_with_language(&models_dir, &rgba, &engine_pref, &language, keep_indent)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Low-priority sequential background auto-OCR FTS5 indexer invoked after new screenshots are saved.
pub fn spawn_background_ocr_index(
    app: &AppHandle,
    state: &AppState,
    capture_id: String,
    file_path: String,
) {
    let settings = match state.settings.read() {
        Ok(s) => s.clone(),
        Err(_) => return,
    };
    if !settings.ocr.auto_index_captures {
        return;
    }

    let job = OcrIndexJob {
        app: app.clone(),
        db: state.db.clone(),
        ocr: state.ocr.clone(),
        models_dir: state.models_dir.clone(),
        capture_id,
        file_path,
        engine_pref: settings.ocr.engine.clone(),
        language: settings.ocr.language.clone(),
        keep_indent: settings.ocr.preserve_code_indent,
    };

    if let Err(err) = ocr_index_sender().try_send(job) {
        tracing::warn!("Background OCR index queue full, skipping capture: {err}");
    }
}
