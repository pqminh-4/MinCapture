use std::ops::Deref;
use std::sync::Arc;

pub use mincapture_core::state::{
    CachedCaptureSession, CoreState, MonitorInfo, PinWindowData, WindowRectInfo,
};

pub struct AppState {
    pub core: CoreState,
    pub pending_update: Arc<tokio::sync::Mutex<Option<tauri_plugin_updater::Update>>>,
}

impl Deref for AppState {
    type Target = CoreState;

    fn deref(&self) -> &Self::Target {
        &self.core
    }
}

impl AppState {
    pub fn init() -> Result<Self, String> {
        Ok(Self {
            core: CoreState::init()?,
            pending_update: Arc::new(tokio::sync::Mutex::new(None)),
        })
    }
}
