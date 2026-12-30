use tauri::WebviewWindow;

#[cfg(target_os = "windows")]
pub fn apply_obsidian_glass(
    window: &WebviewWindow,
    alpha: u8,
    theme_mode: &str,
) -> Result<(), String> {
    use windows::Win32::Foundation::{BOOL, HWND};
    use windows::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
        DWMWCP_ROUND,
    };

    let is_light = match theme_mode {
        "light" => true,
        "dark" => false,
        _ => matches!(window.theme(), Ok(tauri::Theme::Light)),
    };

    // Match Sequoia Dark Charcoal (#121419) or Warm Porcelain Light (#F7F5F4)
    let tint = if is_light {
        (247, 245, 244, alpha)
    } else {
        (18, 20, 25, alpha)
    };
    let _ = window_vibrancy::apply_acrylic(window, Some(tint));

    if let Ok(hwnd) = window.hwnd() {
        unsafe {
            let pref = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(
                HWND(hwnd.0),
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &pref as *const _ as *const _,
                std::mem::size_of_val(&pref) as u32,
            );
            let dark_mode = BOOL(if is_light { 0 } else { 1 });
            let _ = DwmSetWindowAttribute(
                HWND(hwnd.0),
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                &dark_mode as *const _ as *const _,
                std::mem::size_of_val(&dark_mode) as u32,
            );
        }
    }
    Ok(())
}

#[cfg(not(target_os = "windows"))]
pub fn apply_obsidian_glass(
    _window: &WebviewWindow,
    _alpha: u8,
    _theme_mode: &str,
) -> Result<(), String> {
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
    set_window_rect_physical_opts(window, x, y, width, height, true, true)
}

#[cfg(target_os = "windows")]
pub fn set_window_rect_physical_opts(
    window: &WebviewWindow,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    show: bool,
    activate: bool,
) -> Result<(), String> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, SetForegroundWindow, SetWindowPos, HWND_TOPMOST, SWP_FRAMECHANGED,
        SWP_NOACTIVATE, SWP_SHOWWINDOW,
    };

    let hwnd = window.hwnd().map_err(|e| e.to_string())?;
    let h = HWND(hwnd.0);
    let mut flags = SWP_FRAMECHANGED;
    if show {
        flags |= SWP_SHOWWINDOW;
    }
    if !activate {
        flags |= SWP_NOACTIVATE;
    }
    unsafe {
        // Position spanning the target desktop area strictly above Windows 11 Taskbar
        SetWindowPos(h, HWND_TOPMOST, x, y, width, height, flags).map_err(|e| e.to_string())?;
        if activate {
            let _ = BringWindowToTop(h);
            let _ = SetForegroundWindow(h);
        }
    }
    Ok(())
}

#[cfg(not(target_os = "windows"))]
pub fn set_window_rect_physical_opts(
    _window: &WebviewWindow,
    _x: i32,
    _y: i32,
    _width: i32,
    _height: i32,
    _show: bool,
    _activate: bool,
) -> Result<(), String> {
    Ok(())
}

#[cfg(target_os = "windows")]
pub fn set_window_opacity_native(
    window: &WebviewWindow,
    opacity: f32,
    theme_mode: &str,
) -> Result<(), String> {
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
        let _ = apply_obsidian_glass(window, 190, theme_mode);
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
pub fn set_window_opacity_native(
    _window: &WebviewWindow,
    _opacity: f32,
    _theme_mode: &str,
) -> Result<(), String> {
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
