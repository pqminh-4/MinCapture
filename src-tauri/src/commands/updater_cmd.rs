use std::sync::atomic::Ordering;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_updater::UpdaterExt;

use crate::state::AppState;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheckResult {
    pub available: bool,
    pub current_version: String,
    pub version: Option<String>,
    pub date: Option<String>,
    pub body: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProgressEvent {
    pub stage: String, // "downloading" | "verifying" | "installing" | "error"
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub percent: f32,
    pub message: String,
}

pub fn should_skip_version(
    manual: bool,
    skipped_version: Option<&str>,
    candidate_version: &str,
) -> bool {
    if manual {
        return false;
    }
    skipped_version
        .map(|s| s.trim().trim_start_matches('v').eq_ignore_ascii_case(candidate_version.trim().trim_start_matches('v')))
        .unwrap_or(false)
}

#[tauri::command]
pub fn get_app_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

/// Checks GitHub Releases `latest.json` via `tauri-plugin-updater` and caches the pending `Update`.
pub async fn check_for_updates_internal(
    app: &AppHandle,
    state: &AppState,
    manual: bool,
) -> Result<UpdateCheckResult, String> {
    let current_version = env!("CARGO_PKG_VERSION").to_string();
    let updater = app
        .updater()
        .map_err(|e| format!("Updater unavailable: {e}"))?;

    let maybe_update = updater
        .check()
        .await
        .map_err(|e| format!("Failed to check for updates: {e}"))?;

    let Some(update) = maybe_update else {
        let mut slot = state.pending_update.lock().await;
        *slot = None;
        return Ok(UpdateCheckResult {
            available: false,
            current_version,
            version: None,
            date: None,
            body: None,
        });
    };

    let skipped = state
        .settings
        .read()
        .ok()
        .and_then(|s| s.skipped_update_version.clone());

    if should_skip_version(manual, skipped.as_deref(), &update.version) {
        return Ok(UpdateCheckResult {
            available: false,
            current_version,
            version: Some(update.version),
            date: None,
            body: None,
        });
    }

    let version = update.version.clone();
    let date = update.date.as_ref().map(|d| {
        let raw = d.to_string();
        raw.split(' ').next().unwrap_or(&raw).to_string()
    });
    let body = update.body.clone();

    {
        let mut slot = state.pending_update.lock().await;
        *slot = Some(update);
    }

    Ok(UpdateCheckResult {
        available: true,
        current_version,
        version: Some(version),
        date,
        body,
    })
}

#[tauri::command]
pub async fn check_for_updates(
    app: AppHandle,
    state: State<'_, AppState>,
    manual: Option<bool>,
) -> Result<UpdateCheckResult, String> {
    check_for_updates_internal(&app, &state, manual.unwrap_or(true)).await
}

struct BusyFlagGuard(std::sync::Arc<std::sync::atomic::AtomicBool>);
impl Drop for BusyFlagGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

#[tauri::command]
pub async fn download_and_install_update(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    if state.is_capture_or_broadcast_active() {
        return Err(
            "ERR_ACTIVE_CAPTURE_SESSION: Stop active recording or livestream before installing update."
                .to_string(),
        );
    }

    if state
        .update_in_progress
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err("An update download is already in progress.".to_string());
    }
    let _guard = BusyFlagGuard(state.update_in_progress.clone());

    let mut update_opt = {
        let mut slot = state.pending_update.lock().await;
        slot.take()
    };

    if update_opt.is_none() {
        let updater = app
            .updater()
            .map_err(|e| format!("Updater unavailable: {e}"))?;
        update_opt = updater
            .check()
            .await
            .map_err(|e| format!("Failed to fetch update metadata: {e}"))?;
    }

    let Some(update) = update_opt else {
        return Err("No update is currently available.".to_string());
    };

    let target_version = update.version.clone();
    let target_version_for_chunk = target_version.clone();
    let app_for_chunk = app.clone();
    let app_for_finish = app.clone();
    let mut downloaded: u64 = 0;

    let _ = app.emit(
        "mincapture://update-progress",
        UpdateProgressEvent {
            stage: "downloading".to_string(),
            downloaded_bytes: 0,
            total_bytes: None,
            percent: 0.0,
            message: format!("Downloading MinCapture v{target_version}..."),
        },
    );

    let bytes = match update
        .download(
            move |chunk_len, content_len| {
                downloaded = downloaded.saturating_add(chunk_len as u64);
                let pct = match content_len {
                    Some(total) if total > 0 => {
                        ((downloaded as f64 / total as f64) * 95.0).clamp(1.0, 95.0) as f32
                    }
                    _ => 25.0,
                };
                let _ = app_for_chunk.emit(
                    "mincapture://update-progress",
                    UpdateProgressEvent {
                        stage: "downloading".to_string(),
                        downloaded_bytes: downloaded,
                        total_bytes: content_len,
                        percent: pct,
                        message: format!("Downloading MinCapture v{target_version_for_chunk}..."),
                    },
                );
            },
            move || {
                let _ = app_for_finish.emit(
                    "mincapture://update-progress",
                    UpdateProgressEvent {
                        stage: "verifying".to_string(),
                        downloaded_bytes: 0,
                        total_bytes: None,
                        percent: 97.0,
                        message: "Signature verified. Preparing installer...".to_string(),
                    },
                );
            },
        )
        .await
    {
        Ok(b) => b,
        Err(err) => {
            let msg = format!("Update download or signature verification failed: {err}");
            let _ = app.emit(
                "mincapture://update-progress",
                UpdateProgressEvent {
                    stage: "error".to_string(),
                    downloaded_bytes: 0,
                    total_bytes: None,
                    percent: 0.0,
                    message: msg.clone(),
                },
            );
            return Err(msg);
        }
    };

    // Re-check before tearing down active subsystems
    if state.is_capture_or_broadcast_active() {
        let msg = "ERR_ACTIVE_CAPTURE_SESSION: Recording or livestream started during download. Please stop it and retry."
            .to_string();
        let _ = app.emit(
            "mincapture://update-progress",
            UpdateProgressEvent {
                stage: "error".to_string(),
                downloaded_bytes: bytes.len() as u64,
                total_bytes: Some(bytes.len() as u64),
                percent: 0.0,
                message: msg.clone(),
            },
        );
        return Err(msg);
    }

    let _ = app.emit(
        "mincapture://update-progress",
        UpdateProgressEvent {
            stage: "installing".to_string(),
            downloaded_bytes: bytes.len() as u64,
            total_bytes: Some(bytes.len() as u64),
            percent: 100.0,
            message: format!("Installing MinCapture v{target_version}..."),
        },
    );

    // Release all Named Pipes, WGC, WASAPI, Input Hook & Virtual Camera shared memory
    // before Windows NSIS replaces binaries and re-registers mincapture-vcam64.dll.
    state.shutdown_all();

    if let Err(err) = update.install(bytes) {
        let msg = format!("Failed to launch update installer: {err}");
        let _ = app.emit(
            "mincapture://update-progress",
            UpdateProgressEvent {
                stage: "error".to_string(),
                downloaded_bytes: 0,
                total_bytes: None,
                percent: 0.0,
                message: msg.clone(),
            },
        );
        // Notify Broadcast Studio views so preview can recover cleanly if user cancelled UAC
        let _ = app.emit("mincapture://update-install-aborted", ());
        return Err(msg);
    }

    // On Windows NSIS, `install()` already launches the installer and exits;
    // on other flows or if install returns, force an immediate app restart.
    #[allow(unreachable_code)]
    {
        app.restart();
        Ok(())
    }
}

#[tauri::command]
pub fn skip_update_version(
    state: State<'_, AppState>,
    version: Option<String>,
) -> Result<(), String> {
    let cleaned = version
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty());
    let updated = {
        let mut guard = state.settings.write().map_err(|e| e.to_string())?;
        guard.skipped_update_version = cleaned;
        guard.clone()
    };
    updated.save(&state.settings_path())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skip_version_ignores_leading_v_and_respects_manual_override() {
        assert!(should_skip_version(false, Some("0.2.0"), "0.2.0"));
        assert!(should_skip_version(false, Some("v0.2.0"), "0.2.0"));
        assert!(should_skip_version(false, Some("0.2.0"), "v0.2.0"));
        assert!(!should_skip_version(false, Some("0.2.0"), "0.3.0"));
        assert!(!should_skip_version(true, Some("0.2.0"), "0.2.0"));
        assert!(!should_skip_version(false, None, "0.2.0"));
    }
}
