use std::path::Path;

use tauri::{AppHandle, Emitter, Manager, State};

use crate::state::AppState;
use crate::storage::db::{CaptureRecord, LibraryQuery, LibraryStats};

#[tauri::command]
pub fn list_captures(
    state: State<'_, AppState>,
    query: LibraryQuery,
) -> Result<Vec<CaptureRecord>, String> {
    let db = state.db.lock().map_err(|e| e.to_string())?;
    db.list_captures(&query).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_capture(
    state: State<'_, AppState>,
    id: String,
) -> Result<Option<CaptureRecord>, String> {
    let db = state.db.lock().map_err(|e| e.to_string())?;
    db.get_capture(&id).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn update_capture_meta(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    title: Option<String>,
    tags: Option<String>,
    is_favorite: Option<bool>,
) -> Result<(), String> {
    {
        let db = state.db.lock().map_err(|e| e.to_string())?;
        db.update_meta(&id, title.as_deref(), tags.as_deref(), is_favorite)
            .map_err(|e| e.to_string())?;
    }
    let _ = app.emit("mincapture://library-updated", &id);
    Ok(())
}

#[tauri::command]
pub fn delete_capture(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    delete_file: bool,
) -> Result<(), String> {
    let existing = {
        let db = state.db.lock().map_err(|e| e.to_string())?;
        db.get_capture(&id).map_err(|e| e.to_string())?
    };

    // Close any open pin windows referencing this capture first so file handles are released
    let matching_pins: Vec<String> = state
        .pins
        .read()
        .map(|pins| {
            pins.values()
                .filter(|p| p.capture_id.as_deref() == Some(id.as_str()))
                .map(|p| p.id.clone())
                .collect()
        })
        .unwrap_or_default();

    for pin_id in matching_pins {
        if let Ok(mut pins) = state.pins.write() {
            pins.remove(&pin_id);
        }
        if let Some(win) = app.get_webview_window(&format!("pin-{pin_id}")) {
            let _ = win.close();
        }
    }

    if let Ok(mut cache) = state.instant_previews.write() {
        cache.remove(&id);
    }

    // Attempt physical deletion BEFORE dropping SQLite row so locked files aren't silently orphaned
    if delete_file {
        if let Some(ref rec) = existing {
            let main_path = Path::new(&rec.file_path);
            if main_path.exists() {
                if let Err(err) = std::fs::remove_file(main_path) {
                    if err.kind() != std::io::ErrorKind::NotFound {
                        return Err(format!(
                            "Cannot delete file (it may be open in another app): {err}"
                        ));
                    }
                }
            }
            if let Some(ref thumb) = rec.thumb_path {
                let thumb_path = Path::new(thumb);
                if thumb_path.exists() {
                    let _ = std::fs::remove_file(thumb_path);
                }
            }
        }
    }

    {
        let db = state.db.lock().map_err(|e| e.to_string())?;
        let _ = db.delete_capture(&id).map_err(|e| e.to_string())?;
    }

    let _ = app.emit("mincapture://library-updated", &id);
    Ok(())
}

#[tauri::command]
pub fn get_library_stats(state: State<'_, AppState>) -> Result<LibraryStats, String> {
    let db = state.db.lock().map_err(|e| e.to_string())?;
    db.stats().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn reveal_in_explorer(state: State<'_, AppState>, path: String) -> Result<(), String> {
    let target = Path::new(&path);
    if !target.exists() {
        return Err("File or folder does not exist on disk".to_string());
    }

    // Verify path is inside MinCapture roots or tracked in database
    let canon = std::fs::canonicalize(target).map_err(|e| format!("Invalid path: {e}"))?;
    let allowed_roots = [
        state.current_save_dir(),
        state.captures_dir.clone(),
        state.data_dir.clone(),
        state.models_dir.clone(),
    ];
    let in_allowed = allowed_roots.iter().any(|root| {
        std::fs::canonicalize(root)
            .map(|rc| canon.starts_with(&rc))
            .unwrap_or(false)
    });
    let tracked = state
        .db
        .lock()
        .ok()
        .map(|db| db.has_tracked_path(&path))
        .unwrap_or(false);

    if !in_allowed && !tracked {
        return Err("Path is outside MinCapture managed folders".to_string());
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        // Strip Windows verbatim `\\?\` prefix from canonicalized path so explorer.exe parses it reliably,
        // and use `raw_arg` so paths with commas, spaces, or Vietnamese diacritics select the exact file.
        let canon_str = canon.to_string_lossy();
        let clean = canon_str
            .strip_prefix(r"\\?\UNC\")
            .map(|rest| format!(r"\\{rest}"))
            .or_else(|| canon_str.strip_prefix(r"\\?\").map(|s| s.to_string()))
            .unwrap_or_else(|| canon_str.into_owned());
        let escaped = clean.replace('"', "");

        if canon.is_dir() {
            std::process::Command::new("explorer.exe")
                .arg(&escaped)
                .spawn()
                .map_err(|e| e.to_string())?;
        } else {
            std::process::Command::new("explorer.exe")
                .raw_arg(format!("/select,\"{escaped}\""))
                .spawn()
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}
