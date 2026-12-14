use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, RwLock};

use crate::broadcast::engine::BroadcastEngine;
use crate::ocr::engine::LocalOcrManager;
use crate::platform::input_hook::InputHookController;
use crate::recorder::pipeline::RecorderController;
use crate::storage::db::Database;
use crate::storage::settings::AppSettings;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct WindowRectInfo {
    pub hwnd: isize,
    pub title: String,
    pub process_name: String,
    /// Virtual-desktop physical pixel coordinates
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct MonitorInfo {
    pub id: u32,
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale_factor: f32,
    pub is_primary: bool,
}

#[derive(Debug, Clone)]
pub struct CachedCaptureSession {
    pub id: String,
    pub mode: String,
    pub virtual_x: i32,
    pub virtual_y: i32,
    pub width: u32,
    pub height: u32,
    /// Raw RGBA8 pixels (width * height * 4) for fast cropping, loupe, OCR, and color picking
    pub rgba: Arc<Vec<u8>>,
    /// Pre-encoded uncompressed BMP bytes for instant zero-CPU delivery
    pub bmp_bytes: Arc<Vec<u8>>,
    pub monitors: Vec<MonitorInfo>,
    pub windows: Vec<WindowRectInfo>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PinWindowData {
    pub id: String,
    pub capture_id: Option<String>,
    pub file_path: String,
    pub width: u32,
    pub height: u32,
}

/// Framework-agnostic core state shared by both the Native Avalonia UI (via `mincapture-ffi`)
/// and the side-by-side Tauri WebView shell (`src-tauri`).
pub struct CoreState {
    pub data_dir: PathBuf,
    pub captures_dir: PathBuf,
    pub thumbs_dir: PathBuf,
    pub models_dir: PathBuf,
    pub db: Arc<Mutex<Database>>,
    pub settings: Arc<RwLock<AppSettings>>,
    pub sessions: Arc<RwLock<HashMap<String, CachedCaptureSession>>>,
    pub active_session_id: Arc<RwLock<Option<String>>>,
    pub restore_main_after_overlay: Arc<AtomicBool>,
    pub export_cancel: Arc<AtomicBool>,
    pub ocr_download_busy: Arc<AtomicBool>,
    pub capture_in_flight: Arc<AtomicBool>,
    pub capture_countdown_cancel: Arc<AtomicBool>,
    pub update_in_progress: Arc<AtomicBool>,
    pub instant_previews: Arc<RwLock<HashMap<String, Arc<Vec<u8>>>>>,
    pub pins: Arc<RwLock<HashMap<String, PinWindowData>>>,
    pub ocr: Arc<Mutex<LocalOcrManager>>,
    pub recorder: Arc<Mutex<RecorderController>>,
    pub input_hook: Arc<Mutex<InputHookController>>,
    pub broadcast: Arc<BroadcastEngine>,
}

impl CoreState {
    pub fn init() -> Result<Self, String> {
        let proj_dirs = directories::ProjectDirs::from("com", "MinCapture", "MinCapture")
            .ok_or_else(|| "Unable to resolve application data directory".to_string())?;

        let data_dir = proj_dirs.data_local_dir().to_path_buf();
        let default_captures_dir = directories::UserDirs::new()
            .and_then(|u| u.picture_dir().map(|p| p.join("MinCapture")))
            .unwrap_or_else(|| data_dir.join("captures"));
        let thumbs_dir = data_dir.join("thumbs");
        let models_dir = data_dir.join("models");

        std::fs::create_dir_all(&data_dir).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(&default_captures_dir).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(&thumbs_dir).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(&models_dir).map_err(|e| e.to_string())?;

        let settings_path = data_dir.join("settings.json");
        let settings = AppSettings::load_or_default(&settings_path, &default_captures_dir);
        let captures_dir = PathBuf::from(&settings.save_dir);
        let _ = std::fs::create_dir_all(&captures_dir);

        // Only sweep stale temp directories if we are the primary running instance (prevents
        // a second launch from deleting active `.mkv` recording segments of the first instance!).
        if is_primary_instance_for_cleanup() {
            let stale_tmp_rec = data_dir.join("tmp_rec");
            if stale_tmp_rec.exists() {
                // Only remove folders older than 1 hour so freshly preserved recovery folders survive restarts
                if let Ok(rd) = std::fs::read_dir(&stale_tmp_rec) {
                    for ent in rd.flatten() {
                        let is_old = ent
                            .metadata()
                            .ok()
                            .and_then(|m| m.modified().ok())
                            .and_then(|t| t.elapsed().ok())
                            .map(|d| d.as_secs() > 3600)
                            .unwrap_or(false);
                        if is_old {
                            let _ = std::fs::remove_dir_all(ent.path());
                        }
                    }
                }
            }
        }

        let db_path = data_dir.join("mincapture.db");
        let db = Database::open(&db_path).map_err(|e| format!("SQLite init error: {e}"))?;
        let broadcast = Arc::new(BroadcastEngine::init(&data_dir));

        Ok(Self {
            data_dir,
            captures_dir,
            thumbs_dir,
            models_dir,
            db: Arc::new(Mutex::new(db)),
            settings: Arc::new(RwLock::new(settings)),
            sessions: Arc::new(RwLock::new(HashMap::new())),
            active_session_id: Arc::new(RwLock::new(None)),
            restore_main_after_overlay: Arc::new(AtomicBool::new(false)),
            export_cancel: Arc::new(AtomicBool::new(false)),
            ocr_download_busy: Arc::new(AtomicBool::new(false)),
            capture_in_flight: Arc::new(AtomicBool::new(false)),
            capture_countdown_cancel: Arc::new(AtomicBool::new(false)),
            update_in_progress: Arc::new(AtomicBool::new(false)),
            instant_previews: Arc::new(RwLock::new(HashMap::new())),
            pins: Arc::new(RwLock::new(HashMap::new())),
            ocr: Arc::new(Mutex::new(LocalOcrManager::default())),
            recorder: Arc::new(Mutex::new(RecorderController::default())),
            input_hook: Arc::new(Mutex::new(InputHookController::default())),
            broadcast,
        })
    }

    pub fn is_capture_or_broadcast_active(&self) -> bool {
        let quick_rec_active = self
            .recorder
            .lock()
            .map(|r| {
                let st = r.snapshot_state();
                st.status == "recording" || st.status == "paused" || st.status == "finalizing"
            })
            .unwrap_or(false);
        let b_status = self.broadcast.snapshot_status(&self.current_save_dir());
        quick_rec_active || b_status.recording || b_status.streaming
    }

    pub fn shutdown_all(&self) {
        self.export_cancel
            .store(true, std::sync::atomic::Ordering::SeqCst);
        self.capture_countdown_cancel
            .store(true, std::sync::atomic::Ordering::SeqCst);
        if let Ok(mut hook) = self.input_hook.lock() {
            hook.stop();
        }
        if let Ok(mut rec) = self.recorder.lock() {
            rec.force_stop();
        }
        self.broadcast.shutdown_all();
    }

    pub fn settings_path(&self) -> PathBuf {
        self.data_dir.join("settings.json")
    }

    pub fn current_save_dir(&self) -> PathBuf {
        let dir = self
            .settings
            .read()
            .map(|s| PathBuf::from(&s.save_dir))
            .unwrap_or_else(|_| self.captures_dir.clone());
        if !dir.exists() {
            let _ = std::fs::create_dir_all(&dir);
        }
        dir
    }
}

impl Drop for CoreState {
    fn drop(&mut self) {
        self.shutdown_all();
    }
}

#[cfg(target_os = "windows")]
fn is_primary_instance_for_cleanup() -> bool {
    use std::sync::OnceLock;
    use windows::core::w;
    use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows::Win32::System::Threading::CreateMutexW;

    static INSTANCE_LOCK: OnceLock<bool> = OnceLock::new();
    *INSTANCE_LOCK.get_or_init(|| unsafe {
        match CreateMutexW(None, false, w!(r"Local\MinCapture_SingleInstance_Mutex_v1")) {
            Ok(h) if !h.is_invalid() => {
                // Deliberately keep mutex handle open for process lifetime
                let _ = h;
                GetLastError() != ERROR_ALREADY_EXISTS
            }
            _ => false,
        }
    })
}

#[cfg(not(target_os = "windows"))]
fn is_primary_instance_for_cleanup() -> bool {
    true
}
