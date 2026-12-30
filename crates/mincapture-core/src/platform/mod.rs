pub mod clipboard;
pub mod crypto;
pub mod diagnostics;
pub mod input_hook;
pub mod job_object;
pub mod windows_info;

/// RAII Windows 1ms multimedia timer resolution guard (`timeBeginPeriod(1)` / `timeEndPeriod(1)`).
/// Eliminates the default 15.625ms Windows sleep quantization for 60 FPS video/audio loops.
pub struct HighResTimerGuard {
    #[cfg(target_os = "windows")]
    active: bool,
}

#[cfg(target_os = "windows")]
#[link(name = "winmm")]
extern "system" {
    fn timeBeginPeriod(uPeriod: u32) -> u32;
    fn timeEndPeriod(uPeriod: u32) -> u32;
}

impl HighResTimerGuard {
    pub fn acquire() -> Self {
        #[cfg(target_os = "windows")]
        {
            let ok = unsafe { timeBeginPeriod(1) == 0 };
            Self { active: ok }
        }
        #[cfg(not(target_os = "windows"))]
        {
            Self {}
        }
    }
}

impl Drop for HighResTimerGuard {
    fn drop(&mut self) {
        #[cfg(target_os = "windows")]
        if self.active {
            unsafe {
                timeEndPeriod(1);
            }
        }
    }
}
