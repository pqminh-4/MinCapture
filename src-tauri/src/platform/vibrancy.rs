use tauri::WebviewWindow;

#[cfg(target_os = "windows")]
pub fn apply_obsidian_glass(window: &WebviewWindow, alpha: u8) -> Result<(), String> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    };

    // Apply native Windows 11 Acrylic with deep smoked obsidian tint
    let _ = window_vibrancy::apply_acrylic(window, Some((10, 12, 18, alpha)));

    if let Ok(hwnd) = window.hwnd() {
        unsafe {
            let pref = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(
                HWND(hwnd.0),
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &pref as *const _ as *const _,
                std::mem::size_of_val(&pref) as u32,
            );
        }
    }
    Ok(())
}

#[cfg(not(target_os = "windows"))]
pub fn apply_obsidian_glass(_window: &WebviewWindow, _alpha: u8) -> Result<(), String> {
    Ok(())
}

#[cfg(target_os = "windows")]
pub fn set_exclude_from_capture(window: &WebviewWindow, exclude: bool) -> Result<(), String> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_NONE,
    };

    let hwnd = window.hwnd().map_err(|e| e.to_string())?;
    let affinity = if exclude {
        WDA_EXCLUDEFROMCAPTURE
    } else {
        WDA_NONE
    };
    unsafe {
        SetWindowDisplayAffinity(HWND(hwnd.0), affinity).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(not(target_os = "windows"))]
pub fn set_exclude_from_capture(_window: &WebviewWindow, _exclude: bool) -> Result<(), String> {
    Ok(())
}

#[cfg(target_os = "windows")]
pub fn hide_window_instant_for_capture(window: &WebviewWindow) {
    use windows::Win32::Foundation::{BOOL, HWND};
    use windows::Win32::Graphics::Dwm::{
        DwmFlush, DwmSetWindowAttribute, DWMWA_TRANSITIONS_FORCEDISABLED,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE,
    };

    if let Ok(hwnd_raw) = window.hwnd() {
        let hwnd = HWND(hwnd_raw.0);
        unsafe {
            // 1. Disable Windows 11 DWM fade-out animation so hide is instantaneous
            let disable_anim = BOOL(1);
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_TRANSITIONS_FORCEDISABLED,
                &disable_anim as *const _ as *const _,
                std::mem::size_of_val(&disable_anim) as u32,
            );
            // 2. Exclude window from all desktop capture APIs (DXGI / GDI / WGC)
            let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
        }
    }

    let _ = window.hide();

    // 3. Flush 2 DWM compositor frames so GPU desktop front-buffer has 100% removed the window
    unsafe {
        let _ = DwmFlush();
        let _ = DwmFlush();
    }
}

#[cfg(not(target_os = "windows"))]
pub fn hide_window_instant_for_capture(window: &WebviewWindow) {
    let _ = window.hide();
}

#[cfg(target_os = "windows")]
pub fn restore_window_after_capture(window: &WebviewWindow) {
    use windows::Win32::Foundation::{BOOL, HWND};
    use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_TRANSITIONS_FORCEDISABLED};
    use windows::Win32::UI::WindowsAndMessaging::{SetWindowDisplayAffinity, WDA_NONE};

    if let Ok(hwnd_raw) = window.hwnd() {
        let hwnd = HWND(hwnd_raw.0);
        unsafe {
            let _ = SetWindowDisplayAffinity(hwnd, WDA_NONE);
            let enable_anim = BOOL(0);
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_TRANSITIONS_FORCEDISABLED,
                &enable_anim as *const _ as *const _,
                std::mem::size_of_val(&enable_anim) as u32,
            );
        }
    }
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
}

#[cfg(not(target_os = "windows"))]
pub fn restore_window_after_capture(window: &WebviewWindow) {
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
}

#[cfg(target_os = "windows")]
pub fn set_window_rect_physical(
    window: &WebviewWindow,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
) -> Result<(), String> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, SetForegroundWindow, SetWindowPos, HWND_TOPMOST, SWP_FRAMECHANGED,
        SWP_SHOWWINDOW,
    };

    let hwnd = window.hwnd().map_err(|e| e.to_string())?;
    let h = HWND(hwnd.0);
    unsafe {
        // Position spanning the entire virtual desktop and force strictly above Windows 11 Taskbar
        SetWindowPos(
            h,
            HWND_TOPMOST,
            x,
            y,
            width,
            height,
            SWP_SHOWWINDOW | SWP_FRAMECHANGED,
        )
        .map_err(|e| e.to_string())?;
        let _ = BringWindowToTop(h);
        let _ = SetForegroundWindow(h);
    }
    Ok(())
}

#[cfg(target_os = "windows")]
pub fn set_window_opacity_native(window: &WebviewWindow, opacity: f32) -> Result<(), String> {
    use windows::Win32::Foundation::{COLORREF, HWND};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowLongW, SetLayeredWindowAttributes, SetWindowLongW, GWL_EXSTYLE, LWA_ALPHA,
        WS_EX_LAYERED,
    };

    let clamped = opacity.clamp(0.25, 1.0);
    let alpha_byte = (clamped * 255.0).round() as u8;

    if clamped < 0.99 {
        let _ = window_vibrancy::clear_acrylic(window);
    } else {
        let _ = apply_obsidian_glass(window, 190);
    }

    let hwnd_raw = window.hwnd().map_err(|e| e.to_string())?;
    let hwnd = HWND(hwnd_raw.0);
    unsafe {
        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE);
        if (ex_style as u32 & WS_EX_LAYERED.0) == 0 {
            let _ = SetWindowLongW(hwnd, GWL_EXSTYLE, ex_style | WS_EX_LAYERED.0 as i32);
        }
        SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha_byte, LWA_ALPHA)
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(not(target_os = "windows"))]
pub fn set_window_opacity_native(_window: &WebviewWindow, _opacity: f32) -> Result<(), String> {
    Ok(())
}

#[cfg(not(target_os = "windows"))]
pub fn set_window_rect_physical(
    _window: &WebviewWindow,
    _x: i32,
    _y: i32,
    _width: i32,
    _height: i32,
) -> Result<(), String> {
    Ok(())
}
