use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use crate::broadcast::sources::FrameSlot;

#[cfg(target_os = "windows")]
struct WgcFlags {
    slot: Arc<FrameSlot>,
    stop_flag: Arc<AtomicBool>,
}

#[cfg(target_os = "windows")]
struct WgcHandler {
    slot: Arc<FrameSlot>,
    stop_flag: Arc<AtomicBool>,
    scratch: Vec<u8>,
}

#[cfg(target_os = "windows")]
impl windows_capture::capture::GraphicsCaptureApiHandler for WgcHandler {
    type Flags = WgcFlags;
    type Error = Box<dyn std::error::Error + Send + Sync>;

    fn new(ctx: windows_capture::capture::Context<Self::Flags>) -> Result<Self, Self::Error> {
        Ok(Self {
            slot: ctx.flags.slot,
            stop_flag: ctx.flags.stop_flag,
            scratch: Vec::new(),
        })
    }

    fn on_frame_arrived(
        &mut self,
        frame: &mut windows_capture::frame::Frame,
        capture_control: windows_capture::graphics_capture_api::InternalCaptureControl,
    ) -> Result<(), Self::Error> {
        if self.stop_flag.load(Ordering::Relaxed) {
            capture_control.stop();
            return Ok(());
        }

        let w = frame.width();
        let h = frame.height();
        if let Ok(buf) = frame.buffer() {
            let raw = buf.as_nopadding_buffer(&mut self.scratch);
            if raw.len() == (w as usize) * (h as usize) * 4 {
                self.slot.publish(w, h, raw.to_vec());
            }
        }
        Ok(())
    }

    fn on_closed(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
}

#[cfg(target_os = "windows")]
fn resolve_monitor_info(
    monitor_id: Option<u32>,
    monitor_index: usize,
) -> Option<crate::state::MonitorInfo> {
    let list = crate::capture::screen::list_monitors_info().ok()?;
    if let Some(id) = monitor_id {
        if let Some(m) = list.iter().find(|m| m.id == id) {
            return Some(m.clone());
        }
    }
    list.get(monitor_index)
        .cloned()
        .or_else(|| list.iter().find(|m| m.is_primary).cloned())
        .or_else(|| list.into_iter().next())
}

#[cfg(target_os = "windows")]
fn find_xcap_monitor(target: &crate::state::MonitorInfo) -> Option<xcap::Monitor> {
    let all = xcap::Monitor::all().ok()?;
    let mut best_by_pos = None;
    for m in all {
        if m.id().ok() == Some(target.id) {
            return Some(m);
        }
        if m.x().ok() == Some(target.x) && m.y().ok() == Some(target.y) {
            best_by_pos = Some(m);
        }
    }
    best_by_pos
}

#[cfg(target_os = "windows")]
fn resolve_wgc_monitor(
    target: Option<&crate::state::MonitorInfo>,
) -> Option<windows_capture::monitor::Monitor> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONEAREST};
    use windows_capture::monitor::Monitor;

    if let Some(info) = target {
        let pt = POINT {
            x: info.x + (info.width as i32) / 2,
            y: info.y + (info.height as i32) / 2,
        };
        let hmon = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
        if !hmon.is_invalid() {
            return Some(Monitor::from_raw_hmonitor(hmon.0));
        }
    }
    Monitor::primary().ok()
}

#[cfg(target_os = "windows")]
pub fn spawn_display_capture(
    monitor_id: Option<u32>,
    monitor_index: usize,
    capture_cursor: bool,
    slot: Arc<FrameSlot>,
    stop_flag: Arc<AtomicBool>,
) {
    std::thread::spawn(move || {
        use windows_capture::capture::GraphicsCaptureApiHandler;
        use windows_capture::settings::{
            ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings,
            MinimumUpdateIntervalSettings, SecondaryWindowSettings, Settings,
        };

        let target_info = resolve_monitor_info(monitor_id, monitor_index);

        // Publish an immediate initial seed frame from the EXACT target monitor
        if let Some(ref info) = target_info {
            if let Some(m) = find_xcap_monitor(info) {
                if let Ok(img) = m.capture_image() {
                    let (w, h) = img.dimensions();
                    slot.publish(w, h, img.into_raw());
                }
            }
        }

        let target_wgc = resolve_wgc_monitor(target_info.as_ref());

        let mut wgc_ok = false;
        if let Some(monitor) = target_wgc {
            let cursor_setting = if capture_cursor {
                CursorCaptureSettings::WithCursor
            } else {
                CursorCaptureSettings::WithoutCursor
            };

            let settings = Settings::new(
                monitor,
                cursor_setting,
                DrawBorderSettings::WithoutBorder,
                SecondaryWindowSettings::Default,
                MinimumUpdateIntervalSettings::Custom(Duration::from_millis(16)),
                DirtyRegionSettings::Default,
                ColorFormat::Rgba8,
                WgcFlags {
                    slot: slot.clone(),
                    stop_flag: stop_flag.clone(),
                },
            );

            // Free-threaded WGC lets us call control.stop() externally even if the display is static
            if let Ok(control) = WgcHandler::start_free_threaded(settings) {
                wgc_ok = true;
                while !stop_flag.load(Ordering::Relaxed) && !control.is_finished() {
                    std::thread::sleep(Duration::from_millis(40));
                }
                let _ = control.stop();
            }
        }

        // Fallback to xcap polling if WGC fails on a virtual/unsupported display adapter
        if !wgc_ok {
            while !stop_flag.load(Ordering::Relaxed) {
                if let Some(ref info) = target_info {
                    if let Some(m) = find_xcap_monitor(info) {
                        if let Ok(img) = m.capture_image() {
                            let (w, h) = img.dimensions();
                            slot.publish(w, h, img.into_raw());
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(33));
            }
        }
    });
}

#[cfg(target_os = "windows")]
pub fn spawn_window_capture(
    hwnd: isize,
    title: String,
    process_name: String,
    capture_cursor: bool,
    slot: Arc<FrameSlot>,
    stop_flag: Arc<AtomicBool>,
) {
    std::thread::spawn(move || {
        use windows_capture::capture::GraphicsCaptureApiHandler;
        use windows_capture::settings::{
            ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings,
            MinimumUpdateIntervalSettings, SecondaryWindowSettings, Settings,
        };
        use windows_capture::window::Window;

        // Try persisted HWND first; if stale across app restarts, re-match by process_name & title
        let mut resolved_hwnd = hwnd;
        let initial_valid = resolved_hwnd != 0
            && Window::from_raw_hwnd(resolved_hwnd as *mut core::ffi::c_void).is_valid();
        if !initial_valid && (!process_name.is_empty() || !title.is_empty()) {
            let visible = crate::platform::windows_info::enumerate_visible_windows();
            if let Some(exact) = visible
                .iter()
                .find(|w| {
                    !process_name.is_empty()
                        && w.process_name.eq_ignore_ascii_case(&process_name)
                        && (title.is_empty() || w.title == title)
                })
                .or_else(|| {
                    visible.iter().find(|w| {
                        !process_name.is_empty()
                            && w.process_name.eq_ignore_ascii_case(&process_name)
                    })
                })
                .or_else(|| {
                    visible
                        .iter()
                        .find(|w| !title.is_empty() && w.title.contains(&title))
                })
            {
                resolved_hwnd = exact.hwnd;
            }
        }

        if resolved_hwnd == 0 {
            return;
        }
        let target = Window::from_raw_hwnd(resolved_hwnd as *mut core::ffi::c_void);
        if !target.is_valid() {
            return;
        }

        let cursor_setting = if capture_cursor {
            CursorCaptureSettings::WithCursor
        } else {
            CursorCaptureSettings::WithoutCursor
        };

        let settings = Settings::new(
            target,
            cursor_setting,
            DrawBorderSettings::WithoutBorder,
            SecondaryWindowSettings::Default,
            MinimumUpdateIntervalSettings::Custom(Duration::from_millis(16)),
            DirtyRegionSettings::Default,
            ColorFormat::Rgba8,
            WgcFlags {
                slot,
                stop_flag: stop_flag.clone(),
            },
        );

        match WgcHandler::start_free_threaded(settings) {
            Ok(control) => {
                while !stop_flag.load(Ordering::Relaxed) && !control.is_finished() {
                    std::thread::sleep(Duration::from_millis(40));
                }
                let _ = control.stop();
            }
            Err(err) => {
                tracing::warn!("WGC window capture failed for hwnd {resolved_hwnd}: {err}");
            }
        }
    });
}

#[cfg(test)]
#[cfg(target_os = "windows")]
mod tests {
    use super::*;

    #[test]
    fn wgc_display_capture_delivers_live_frames() {
        // Headless CI runners do not host an interactive Windows Graphics Capture session
        if std::env::var_os("CI").is_some() {
            return;
        }
        // Skip gracefully when running on a locked/asleep Windows desktop session
        let can_capture_desktop = xcap::Monitor::all()
            .ok()
            .and_then(|mut ms| ms.drain(..).next())
            .and_then(|m| m.capture_image().ok())
            .is_some();
        if !can_capture_desktop {
            return;
        }

        let slot = Arc::new(FrameSlot::default());
        let stop = Arc::new(AtomicBool::new(false));
        spawn_display_capture(None, 0, true, slot.clone(), stop.clone());

        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        let mut first_gen = 0u64;
        while std::time::Instant::now() < deadline {
            if let Some(f) = slot.snapshot() {
                assert!(f.width > 0 && f.height > 0);
                assert_eq!(f.rgba.len(), (f.width as usize) * (f.height as usize) * 4);
                first_gen = f.generation;
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        stop.store(true, Ordering::SeqCst);
        assert!(
            first_gen > 0,
            "Display capture must publish at least one live RGBA frame"
        );
    }
}

#[cfg(not(target_os = "windows"))]
pub fn spawn_display_capture(
    _monitor_id: Option<u32>,
    _monitor_index: usize,
    _capture_cursor: bool,
    _slot: Arc<FrameSlot>,
    _stop_flag: Arc<AtomicBool>,
) {
}

#[cfg(not(target_os = "windows"))]
pub fn spawn_window_capture(
    _hwnd: isize,
    _title: String,
    _process_name: String,
    _capture_cursor: bool,
    _slot: Arc<FrameSlot>,
    _stop_flag: Arc<AtomicBool>,
) {
}
