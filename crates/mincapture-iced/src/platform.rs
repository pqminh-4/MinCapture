//! Native Windows platform integration for `mincapture-iced`:
//! - Single-Instance Named Mutex + IPC wake existing instance
//! - Native Win32 System Tray (`Shell_NotifyIconW`, `TaskbarCreated` auto-recovery, Win11 dark popup menu)
//! - Pure Win32 `RegisterHotKey` Global Hotkey listener thread (all 7 capture hotkeys + Broadcast scene & replay hotkeys)
//! - Win32 window helpers: physical-pixel multi-monitor topmost bounds (Overlay / InputHUD),
//!   `WDA_EXCLUDEFROMCAPTURE` (RecorderHUD), `WS_EX_LAYERED` hardware opacity (PinWindow),
//!   `WS_EX_TRANSPARENT` click-through (InputHUD), Windows Run-key startup, Explorer reveal, embedded icon.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use iced::window;
use mincapture_core::broadcast::model::BroadcastProject;
use mincapture_core::storage::settings::HotkeyConfig;
use tokio::sync::mpsc;

pub const APP_ICON_PNG_BYTES: &[u8] = include_bytes!("../../../src-tauri/icons/64x64.png");

#[derive(Debug, Clone)]
pub enum PlatformCommand {
    ShowMain,
    StartOverlay(String), // "region" | "ocr" | "scroll" | "color" | "record"
    CaptureFullscreen,
    ToggleQuickRecord,
    PinLatest,
    OpenBroadcast,
    CheckUpdates,
    SwitchScene(String),
    SaveReplay,
    HotkeyConflicts(Vec<(String, String)>),
    QuitApp,
}

#[derive(Debug, Clone)]
pub struct HotkeyBinding {
    pub combo: String,
    pub action: HotkeyAction,
}

#[derive(Debug, Clone)]
pub enum HotkeyAction {
    Overlay(String),
    Fullscreen,
    RecordToggle,
    PinLast,
    SwitchScene(String),
    SaveReplay,
}

impl HotkeyAction {
    pub fn label(&self) -> String {
        match self {
            HotkeyAction::Overlay(m) => format!("overlay:{m}"),
            HotkeyAction::Fullscreen => "fullscreen".into(),
            HotkeyAction::RecordToggle => "record".into(),
            HotkeyAction::PinLast => "pin-last".into(),
            HotkeyAction::SwitchScene(id) => format!("scene:{id}"),
            HotkeyAction::SaveReplay => "save-replay".into(),
        }
    }

    pub fn into_command(self) -> PlatformCommand {
        match self {
            HotkeyAction::Overlay(m) => PlatformCommand::StartOverlay(m),
            HotkeyAction::Fullscreen => PlatformCommand::CaptureFullscreen,
            HotkeyAction::RecordToggle => PlatformCommand::ToggleQuickRecord,
            HotkeyAction::PinLast => PlatformCommand::PinLatest,
            HotkeyAction::SwitchScene(id) => PlatformCommand::SwitchScene(id),
            HotkeyAction::SaveReplay => PlatformCommand::SaveReplay,
        }
    }
}

pub struct PlatformShared {
    pub is_vi: AtomicBool,
    pub is_recording: AtomicBool,
    pub hotkeys_display: Mutex<HotkeyConfig>,
    pub tx: mpsc::UnboundedSender<PlatformCommand>,
}

impl PlatformShared {
    pub fn set_language(&self, is_vi: bool) {
        self.is_vi.store(is_vi, Ordering::Relaxed);
    }

    pub fn set_recording(&self, recording: bool) {
        self.is_recording.store(recording, Ordering::Relaxed);
    }

    pub fn emit(&self, cmd: PlatformCommand) {
        let _ = self.tx.send(cmd);
    }
}

static PLATFORM_RX: OnceLock<Mutex<Option<mpsc::UnboundedReceiver<PlatformCommand>>>> =
    OnceLock::new();
static PLATFORM_SHARED: OnceLock<Arc<PlatformShared>> = OnceLock::new();
static PLATFORM_RUNTIME: OnceLock<Mutex<Option<PlatformRuntime>>> = OnceLock::new();

pub struct PlatformRuntime {
    _tray: SystemTrayRunner,
    hotkeys: GlobalHotkeyRunner,
}

pub fn init_platform_runtime(is_vi: bool) -> Arc<PlatformShared> {
    if let Some(existing) = PLATFORM_SHARED.get() {
        return existing.clone();
    }

    let (tx, rx) = mpsc::unbounded_channel();
    let shared = Arc::new(PlatformShared {
        is_vi: AtomicBool::new(is_vi),
        is_recording: AtomicBool::new(false),
        hotkeys_display: Mutex::new(HotkeyConfig::default()),
        tx,
    });
    let _ = PLATFORM_RX.set(Mutex::new(Some(rx)));
    let _ = PLATFORM_SHARED.set(shared.clone());

    let tray = SystemTrayRunner::start(shared.clone());
    let hotkeys = GlobalHotkeyRunner::start(shared.clone());
    let _ = PLATFORM_RUNTIME.set(Mutex::new(Some(PlatformRuntime {
        _tray: tray,
        hotkeys,
    })));

    shared
}

pub fn shared_platform() -> Option<Arc<PlatformShared>> {
    PLATFORM_SHARED.get().cloned()
}

pub fn take_platform_receiver() -> Option<mpsc::UnboundedReceiver<PlatformCommand>> {
    PLATFORM_RX.get().and_then(|m| m.lock().ok()?.take())
}

pub fn register_global_hotkeys(cfg: &HotkeyConfig, broadcast: Option<&BroadcastProject>) {
    if let Some(shared) = shared_platform() {
        if let Ok(mut g) = shared.hotkeys_display.lock() {
            *g = cfg.clone();
        }
    }
    let mut bindings = vec![
        HotkeyBinding {
            combo: cfg.capture_region.clone(),
            action: HotkeyAction::Overlay("region".into()),
        },
        HotkeyBinding {
            combo: cfg.capture_fullscreen.clone(),
            action: HotkeyAction::Fullscreen,
        },
        HotkeyBinding {
            combo: cfg.capture_ocr.clone(),
            action: HotkeyAction::Overlay("ocr".into()),
        },
        HotkeyBinding {
            combo: cfg.capture_scroll.clone(),
            action: HotkeyAction::Overlay("scroll".into()),
        },
        HotkeyBinding {
            combo: cfg.capture_color.clone(),
            action: HotkeyAction::Overlay("color".into()),
        },
        HotkeyBinding {
            combo: cfg.record_toggle.clone(),
            action: HotkeyAction::RecordToggle,
        },
        HotkeyBinding {
            combo: cfg.pin_last.clone(),
            action: HotkeyAction::PinLast,
        },
    ];

    if let Some(proj) = broadcast {
        for sc in &proj.scenes {
            if let Some(ref hk) = sc.hotkey {
                if !hk.trim().is_empty() {
                    bindings.push(HotkeyBinding {
                        combo: hk.clone(),
                        action: HotkeyAction::SwitchScene(sc.id.clone()),
                    });
                }
            }
        }
        if !proj.output.replay_hotkey.trim().is_empty() {
            bindings.push(HotkeyBinding {
                combo: proj.output.replay_hotkey.clone(),
                action: HotkeyAction::SaveReplay,
            });
        }
    }

    if let Some(cell) = PLATFORM_RUNTIME.get() {
        if let Ok(guard) = cell.lock() {
            if let Some(rt) = guard.as_ref() {
                rt.hotkeys.rebind(bindings);
            }
        }
    }
}

pub fn shutdown_platform_runtime() {
    if let Some(slot) = PLATFORM_RUNTIME.get() {
        if let Ok(mut guard) = slot.lock() {
            let _ = guard.take();
        }
    }
}

/// Decodes the embedded MinCapture PNG icon into an `iced::window::Icon` (64x64 RGBA8).
pub fn load_window_icon() -> Option<window::Icon> {
    let img = image::load_from_memory(APP_ICON_PNG_BYTES).ok()?;
    let rgba = img.resize_exact(64, 64, image::imageops::FilterType::Lanczos3).to_rgba8();
    window::icon::from_rgba(rgba.into_raw(), 64, 64).ok()
}

/// Parses a human-readable hotkey combo like `"Ctrl+Shift+A"` or `"Alt+F9"` into Win32 `(modifiers, vk)`.
pub fn parse_hotkey_combo(combo: &str) -> Option<(u32, u32)> {
    const MOD_ALT: u32 = 0x0001;
    const MOD_CONTROL: u32 = 0x0002;
    const MOD_SHIFT: u32 = 0x0004;
    const MOD_WIN: u32 = 0x0008;
    const MOD_NOREPEAT: u32 = 0x4000;

    let mut mods = MOD_NOREPEAT;
    let mut vk: u32 = 0;

    for raw in combo.split('+') {
        let part = raw.trim();
        if part.is_empty() {
            continue;
        }
        match part.to_ascii_uppercase().as_str() {
            "CTRL" | "CONTROL" | "CMDORCTRL" => mods |= MOD_CONTROL,
            "SHIFT" => mods |= MOD_SHIFT,
            "ALT" | "OPTION" => mods |= MOD_ALT,
            "WIN" | "SUPER" | "META" | "CMD" => mods |= MOD_WIN,
            "PRINTSCREEN" | "PRTSCR" | "PRTSC" | "SNAPSHOT" => vk = 0x2C,
            "SPACE" => vk = 0x20,
            "ENTER" | "RETURN" => vk = 0x0D,
            "TAB" => vk = 0x09,
            "ESC" | "ESCAPE" => vk = 0x1B,
            "BACKSPACE" | "BACK" => vk = 0x08,
            "DELETE" | "DEL" => vk = 0x2E,
            "INSERT" | "INS" => vk = 0x2D,
            "HOME" => vk = 0x24,
            "END" => vk = 0x23,
            "PAGEUP" | "PGUP" => vk = 0x21,
            "PAGEDOWN" | "PGDN" => vk = 0x22,
            "LEFT" => vk = 0x25,
            "UP" => vk = 0x26,
            "RIGHT" => vk = 0x27,
            "DOWN" => vk = 0x28,
            "PLUS" | "=" => vk = 0xBB,
            "MINUS" | "-" => vk = 0xBD,
            other => {
                if let Some(num_str) = other.strip_prefix('F') {
                    if let Ok(n) = num_str.parse::<u32>() {
                        if (1..=24).contains(&n) {
                            vk = 0x6F + n;
                            continue;
                        }
                    }
                }
                let mut chars = other.chars();
                if let (Some(ch), None) = (chars.next(), chars.next()) {
                    if ch.is_ascii_uppercase() || ch.is_ascii_digit() {
                        vk = ch as u32;
                    }
                }
            }
        }
    }

    if vk == 0 {
        None
    } else {
        Some((mods, vk))
    }
}

/// Formats Windows startup Run registry value.
pub fn format_startup_command(exe_path: &Path) -> String {
    format!("\"{}\" --minimized", exe_path.display())
}

/// Extracts Win32 `HWND` as `isize` from an Iced `window::Window` handle.
pub fn hwnd_from_window(w: &dyn window::Window) -> Option<isize> {
    #[cfg(windows)]
    {
        use window::raw_window_handle::RawWindowHandle;
        let handle = w.window_handle().ok()?;
        if let RawWindowHandle::Win32(win32) = handle.as_raw() {
            return Some(win32.hwnd.get());
        }
        None
    }
    #[cfg(not(windows))]
    {
        let _ = w;
        None
    }
}

// ============================================================================
// Windows Implementation
// ============================================================================

#[cfg(windows)]
mod win {
    use super::*;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::Foundation::{
        CloseHandle, GetLastError, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, HANDLE, HWND, LPARAM,
        LRESULT, POINT, WPARAM,
    };
    use windows_sys::Win32::Graphics::Gdi::{
        CreateBitmap, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
    };
    use windows_sys::Win32::System::LibraryLoader::{
        GetModuleHandleW, GetProcAddress, LoadLibraryW,
    };
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY,
        HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
    };
    use windows_sys::Win32::System::Threading::CreateMutexW;
    use windows_sys::Win32::UI::HiDpi::{GetDpiForSystem, GetSystemMetricsForDpi};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey};
    use windows_sys::Win32::UI::Shell::{
        ShellExecuteW, Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE,
        NIM_MODIFY, NOTIFYICONDATAW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, AppendMenuW, ChangeWindowMessageFilterEx, CreateIconIndirect,
        CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu, DestroyWindow,
        DispatchMessageW, FindWindowW, GetCursorPos, GetMessageW, GetSystemMetrics,
        GetWindowLongW, GetWindowThreadProcessId, KillTimer, LoadImageW, PostMessageW,
        PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SetForegroundWindow,
        SetLayeredWindowAttributes, SetTimer, SetWindowDisplayAffinity, SetWindowLongW,
        SetWindowPos, TrackPopupMenu, TranslateMessage, UnregisterClassW, GWL_EXSTYLE, HICON,
        HWND_MESSAGE, HWND_TOPMOST, ICONINFO, IMAGE_ICON, LR_DEFAULTCOLOR, LR_SHARED, LWA_ALPHA,
        MF_SEPARATOR, MF_STRING, MSG, MSGFLT_ALLOW, SM_CXSCREEN, SM_CXSMICON, SM_CYSCREEN,
        SM_CYSMICON, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_SHOWNORMAL, TPM_BOTTOMALIGN,
        TPM_LEFTALIGN, TPM_RETURNCMD, WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WM_APP, WM_DESTROY,
        WM_HOTKEY, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_NULL, WM_QUIT, WM_RBUTTONUP,
        WM_SETTINGCHANGE, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
        WS_EX_TRANSPARENT,
    };

    const SINGLE_INSTANCE_MUTEX_NAME: &str = "Local\\MinCapture_Iced_UI_SingleInstance_v1";
    const TRAY_WND_CLASS: &str = "MinCaptureIcedTrayHiddenWndClass";
    const RUN_REG_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const RUN_VALUE_NAME: &str = "MinCapture";

    const WM_TRAY_CALLBACK: u32 = WM_APP + 101;
    const WM_TRAY_SHUTDOWN: u32 = WM_APP + 103;
    const WM_MINCAPTURE_SHOW_MAIN: u32 = WM_APP + 104;
    const WM_TRAY_REBUILD: u32 = WM_APP + 105;
    const WM_HOTKEY_REBIND: u32 = WM_APP + 201;

    const TRAY_ICON_ID: u32 = 1;
    const TRAY_RETRY_TIMER_ID: usize = 12;
    const MAX_TRAY_RETRIES: u32 = 20;

    const CMD_OPEN_MAIN: usize = 1001;
    const CMD_REGION: usize = 1002;
    const CMD_FULLSCREEN: usize = 1003;
    const CMD_SCROLL: usize = 1004;
    const CMD_OCR: usize = 1005;
    const CMD_COLOR: usize = 1006;
    const CMD_RECORD: usize = 1007;
    const CMD_PIN_LAST: usize = 1008;
    const CMD_BROADCAST: usize = 1009;
    const CMD_UPDATES: usize = 1010;
    const CMD_QUIT: usize = 1099;

    static GLOBAL_SHARED: Mutex<Option<Arc<PlatformShared>>> = Mutex::new(None);
    static WM_TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
    static TRAY_HICON_RAW: AtomicIsize = AtomicIsize::new(0);
    static TRAY_HICON_OWNED: AtomicBool = AtomicBool::new(false);
    static TRAY_RETRY_COUNT: AtomicU32 = AtomicU32::new(0);

    fn wide_null(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(Some(0)).collect()
    }

    pub struct SingleInstanceGuard {
        handle: HANDLE,
    }

    unsafe impl Send for SingleInstanceGuard {}
    unsafe impl Sync for SingleInstanceGuard {}

    impl SingleInstanceGuard {
        pub fn try_acquire(wake_existing: bool) -> Option<Self> {
            unsafe {
                let name = wide_null(SINGLE_INSTANCE_MUTEX_NAME);
                let handle = CreateMutexW(null(), 0, name.as_ptr());
                if handle.is_null() {
                    if GetLastError() == ERROR_ACCESS_DENIED {
                        if wake_existing {
                            wake_existing_instance();
                        }
                        return None;
                    }
                    return Some(Self { handle: null_mut() });
                }
                if GetLastError() == ERROR_ALREADY_EXISTS {
                    CloseHandle(handle);
                    if wake_existing {
                        wake_existing_instance();
                    }
                    return None;
                }
                Some(Self { handle })
            }
        }
    }

    impl Drop for SingleInstanceGuard {
        fn drop(&mut self) {
            if !self.handle.is_null() {
                unsafe {
                    CloseHandle(self.handle);
                }
                self.handle = null_mut();
            }
        }
    }

    fn wake_existing_instance() {
        unsafe {
            let class_w = wide_null(TRAY_WND_CLASS);
            let hwnd = FindWindowW(class_w.as_ptr(), null());
            if !hwnd.is_null() {
                let mut pid: u32 = 0;
                GetWindowThreadProcessId(hwnd, &mut pid);
                if pid != 0 {
                    AllowSetForegroundWindow(pid);
                }
                PostMessageW(hwnd, WM_MINCAPTURE_SHOW_MAIN, 0, 0);
            }
        }
    }

    unsafe fn enable_win32_dark_popup_menus() {
        let dll = wide_null("uxtheme.dll");
        let hmod = LoadLibraryW(dll.as_ptr());
        if hmod.is_null() {
            return;
        }
        // Ordinal 135: SetPreferredAppMode(AllowDark = 1)
        let p_mode = GetProcAddress(hmod, std::ptr::without_provenance::<u8>(135));
        if let Some(f) = p_mode {
            let func: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(f);
            let _ = func(1);
        }
        // Ordinal 136: FlushMenuThemes()
        let p_flush = GetProcAddress(hmod, std::ptr::without_provenance::<u8>(136));
        if let Some(f) = p_flush {
            let func: unsafe extern "system" fn() = std::mem::transmute(f);
            func();
        }
    }

    unsafe fn create_hicon_from_embedded_png(size: i32) -> Option<HICON> {
        let sz = size.clamp(16, 64) as u32;
        let img = image::load_from_memory(APP_ICON_PNG_BYTES).ok()?;
        let rgba = img
            .resize_exact(sz, sz, image::imageops::FilterType::Lanczos3)
            .to_rgba8();

        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: sz as i32,
                biHeight: -(sz as i32), // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: [std::mem::zeroed()],
        };

        let mut bits: *mut std::ffi::c_void = null_mut();
        let hdc = CreateCompatibleDC(null_mut());
        let hbm_color = CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        DeleteDC(hdc);
        if hbm_color.is_null() || bits.is_null() {
            return None;
        }

        let dst_slice = std::slice::from_raw_parts_mut(bits as *mut u8, (sz * sz * 4) as usize);
        let src = rgba.as_raw();
        for (d, s) in dst_slice.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
            d[0] = s[2]; // B
            d[1] = s[1]; // G
            d[2] = s[0]; // R
            d[3] = s[3]; // A
        }

        let hbm_mask = CreateBitmap(sz as i32, sz as i32, 1, 1, null());
        let icon_info = ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: hbm_mask,
            hbmColor: hbm_color,
        };
        let hicon = CreateIconIndirect(&icon_info);
        DeleteObject(hbm_color);
        if !hbm_mask.is_null() {
            DeleteObject(hbm_mask);
        }
        if hicon.is_null() {
            None
        } else {
            Some(hicon)
        }
    }

    unsafe fn load_tray_hicon() -> HICON {
        let existing = TRAY_HICON_RAW.load(Ordering::Relaxed);
        if existing != 0 {
            return existing as HICON;
        }

        let dpi = GetDpiForSystem().max(96);
        let cx = GetSystemMetricsForDpi(SM_CXSMICON, dpi)
            .max(GetSystemMetrics(SM_CXSMICON))
            .clamp(16, 64);
        let cy = GetSystemMetricsForDpi(SM_CYSMICON, dpi)
            .max(GetSystemMetrics(SM_CYSMICON))
            .clamp(16, 64);

        let hinstance = GetModuleHandleW(null());
        let h_res = LoadImageW(
            hinstance,
            std::ptr::without_provenance::<u16>(1),
            IMAGE_ICON,
            cx,
            cy,
            LR_DEFAULTCOLOR | LR_SHARED,
        );
        if !h_res.is_null() {
            TRAY_HICON_RAW.store(h_res as isize, Ordering::SeqCst);
            TRAY_HICON_OWNED.store(false, Ordering::SeqCst);
            return h_res as HICON;
        }

        if let Some(created) = create_hicon_from_embedded_png(cx) {
            TRAY_HICON_RAW.store(created as isize, Ordering::SeqCst);
            TRAY_HICON_OWNED.store(true, Ordering::SeqCst);
            return created;
        }

        null_mut()
    }

    unsafe fn add_tray_icon(hwnd: HWND, is_initial_add: bool) -> bool {
        let hicon = load_tray_hicon();
        let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = TRAY_ICON_ID;
        nid.uFlags = NIF_MESSAGE | NIF_TIP | if !hicon.is_null() { NIF_ICON } else { 0 };
        nid.uCallbackMessage = WM_TRAY_CALLBACK;
        nid.hIcon = hicon;

        let tip: Vec<u16> = "MinCapture — Pure Rust 8x Loupe, PP-OCRv5 & Broadcast Studio"
            .encode_utf16()
            .take(127)
            .collect();
        nid.szTip[..tip.len()].copy_from_slice(&tip);

        let primary =
            Shell_NotifyIconW(if is_initial_add { NIM_ADD } else { NIM_MODIFY }, &nid) != 0;
        if !primary && !is_initial_add {
            Shell_NotifyIconW(NIM_ADD, &nid) != 0
        } else {
            primary
        }
    }

    unsafe fn remove_tray_icon(hwnd: HWND) {
        let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = TRAY_ICON_ID;
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
    }

    unsafe fn show_tray_menu(hwnd: HWND, shared: &PlatformShared) {
        let hmenu = CreatePopupMenu();
        if hmenu.is_null() {
            return;
        }
        let is_vi = shared.is_vi.load(Ordering::Relaxed);
        let is_rec = shared.is_recording.load(Ordering::Relaxed);
        let hk = shared
            .hotkeys_display
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();

        let add_item = |id: usize, text: String| {
            let w = wide_null(&text);
            AppendMenuW(hmenu, MF_STRING, id, w.as_ptr());
        };

        add_item(
            CMD_OPEN_MAIN,
            if is_vi {
                "Mở MinCapture Studio".into()
            } else {
                "Open MinCapture Studio".into()
            },
        );
        AppendMenuW(hmenu, MF_SEPARATOR, 0, null());

        add_item(
            CMD_REGION,
            format!(
                "{} ({})",
                if is_vi { "Chụp chọn vùng" } else { "Capture Region" },
                hk.capture_region
            ),
        );
        add_item(
            CMD_FULLSCREEN,
            format!(
                "{} ({})",
                if is_vi { "Chụp toàn màn hình" } else { "Capture Fullscreen" },
                hk.capture_fullscreen
            ),
        );
        add_item(
            CMD_SCROLL,
            format!(
                "{} ({})",
                if is_vi { "Chụp cuộn dài" } else { "Scrolling Capture" },
                hk.capture_scroll
            ),
        );
        add_item(
            CMD_OCR,
            format!(
                "{} ({})",
                if is_vi { "Quét chữ OCR vùng" } else { "OCR Region" },
                hk.capture_ocr
            ),
        );
        add_item(
            CMD_COLOR,
            format!(
                "{} ({})",
                if is_vi { "Soi màu 8x OKLCH" } else { "8x Color Picker" },
                hk.capture_color
            ),
        );
        add_item(
            CMD_RECORD,
            format!(
                "{} ({})",
                if is_rec {
                    if is_vi { "■ Dừng quay màn hình" } else { "■ Stop Recording" }
                } else if is_vi {
                    "● Quay màn hình 60 FPS"
                } else {
                    "● Record Screen 60 FPS"
                },
                hk.record_toggle
            ),
        );
        add_item(
            CMD_PIN_LAST,
            format!(
                "{} ({})",
                if is_vi { "Ghim ảnh gần nhất" } else { "Pin Latest Capture" },
                hk.pin_last
            ),
        );

        AppendMenuW(hmenu, MF_SEPARATOR, 0, null());
        add_item(
            CMD_BROADCAST,
            if is_vi {
                "Mở Broadcast Studio DX12".into()
            } else {
                "Open DX12 Broadcast Studio".into()
            },
        );
        add_item(
            CMD_UPDATES,
            if is_vi {
                "Kiểm tra cập nhật...".into()
            } else {
                "Check for Updates...".into()
            },
        );
        AppendMenuW(hmenu, MF_SEPARATOR, 0, null());
        add_item(
            CMD_QUIT,
            if is_vi {
                "Thoát MinCapture".into()
            } else {
                "Quit MinCapture".into()
            },
        );

        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        SetForegroundWindow(hwnd);
        let selected = TrackPopupMenu(
            hmenu,
            TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RETURNCMD,
            pt.x,
            pt.y,
            0,
            hwnd,
            null(),
        ) as usize;
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(hmenu);

        match selected {
            CMD_OPEN_MAIN => shared.emit(PlatformCommand::ShowMain),
            CMD_REGION => shared.emit(PlatformCommand::StartOverlay("region".into())),
            CMD_FULLSCREEN => shared.emit(PlatformCommand::CaptureFullscreen),
            CMD_SCROLL => shared.emit(PlatformCommand::StartOverlay("scroll".into())),
            CMD_OCR => shared.emit(PlatformCommand::StartOverlay("ocr".into())),
            CMD_COLOR => shared.emit(PlatformCommand::StartOverlay("color".into())),
            CMD_RECORD => shared.emit(PlatformCommand::ToggleQuickRecord),
            CMD_PIN_LAST => shared.emit(PlatformCommand::PinLatest),
            CMD_BROADCAST => shared.emit(PlatformCommand::OpenBroadcast),
            CMD_UPDATES => shared.emit(PlatformCommand::CheckUpdates),
            CMD_QUIT => shared.emit(PlatformCommand::QuitApp),
            _ => {}
        }
    }

    unsafe extern "system" fn tray_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let taskbar_msg = WM_TASKBAR_CREATED.load(Ordering::Relaxed);
        if taskbar_msg != 0 && msg == taskbar_msg {
            PostMessageW(hwnd, WM_TRAY_REBUILD, 0, 0);
            return 0;
        }

        match msg {
            WM_TRAY_REBUILD => {
                if add_tray_icon(hwnd, true) {
                    KillTimer(hwnd, TRAY_RETRY_TIMER_ID);
                } else {
                    SetTimer(hwnd, TRAY_RETRY_TIMER_ID, 1500, None);
                }
                0
            }
            WM_TRAY_SHUTDOWN => {
                DestroyWindow(hwnd);
                0
            }
            WM_SETTINGCHANGE => {
                enable_win32_dark_popup_menus();
                0
            }
            WM_TIMER => {
                if wparam == TRAY_RETRY_TIMER_ID {
                    let count = TRAY_RETRY_COUNT.fetch_add(1, Ordering::Relaxed) + 1;
                    if add_tray_icon(hwnd, true) || count >= MAX_TRAY_RETRIES {
                        KillTimer(hwnd, TRAY_RETRY_TIMER_ID);
                    }
                }
                0
            }
            WM_MINCAPTURE_SHOW_MAIN => {
                if let Ok(g) = GLOBAL_SHARED.lock() {
                    if let Some(shared) = g.as_ref() {
                        shared.emit(PlatformCommand::ShowMain);
                    }
                }
                0
            }
            WM_TRAY_CALLBACK => {
                let mouse_msg = (lparam & 0xFFFF) as u32;
                let shared_opt = GLOBAL_SHARED.lock().ok().and_then(|g| g.clone());
                if let Some(shared) = shared_opt {
                    match mouse_msg {
                        WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                            shared.emit(PlatformCommand::ShowMain);
                        }
                        WM_RBUTTONUP => {
                            show_tray_menu(hwnd, &shared);
                        }
                        _ => {}
                    }
                }
                0
            }
            WM_DESTROY => {
                KillTimer(hwnd, TRAY_RETRY_TIMER_ID);
                remove_tray_icon(hwnd);
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    pub struct SystemTrayRunner {
        hwnd_raw: Arc<AtomicIsize>,
        join_handle: Option<JoinHandle<()>>,
    }

    impl SystemTrayRunner {
        pub fn start(shared: Arc<PlatformShared>) -> Self {
            if let Ok(mut slot) = GLOBAL_SHARED.lock() {
                *slot = Some(shared);
            }

            let hwnd_raw = Arc::new(AtomicIsize::new(0));
            let hwnd_clone = hwnd_raw.clone();
            let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<()>(1);

            let join_handle = thread::Builder::new()
                .name("mincapture-system-tray".into())
                .spawn(move || unsafe {
                    let taskbar_w = wide_null("TaskbarCreated");
                    let taskbar_msg = RegisterWindowMessageW(taskbar_w.as_ptr());
                    WM_TASKBAR_CREATED.store(taskbar_msg, Ordering::SeqCst);

                    let hinstance = GetModuleHandleW(null());
                    let class_w = wide_null(TRAY_WND_CLASS);

                    let mut wc: WNDCLASSW = std::mem::zeroed();
                    wc.lpfnWndProc = Some(tray_wnd_proc);
                    wc.hInstance = hinstance;
                    wc.lpszClassName = class_w.as_ptr();
                    RegisterClassW(&wc);

                    let hwnd = CreateWindowExW(
                        0,
                        class_w.as_ptr(),
                        class_w.as_ptr(),
                        0,
                        0,
                        0,
                        0,
                        0,
                        null_mut(),
                        null_mut(),
                        hinstance,
                        null(),
                    );
                    if hwnd.is_null() {
                        let _ = ready_tx.send(());
                        return;
                    }

                    hwnd_clone.store(hwnd as isize, Ordering::SeqCst);
                    ChangeWindowMessageFilterEx(
                        hwnd,
                        WM_MINCAPTURE_SHOW_MAIN,
                        MSGFLT_ALLOW,
                        null_mut(),
                    );
                    if taskbar_msg != 0 {
                        ChangeWindowMessageFilterEx(hwnd, taskbar_msg, MSGFLT_ALLOW, null_mut());
                    }

                    enable_win32_dark_popup_menus();
                    TRAY_RETRY_COUNT.store(0, Ordering::Relaxed);
                    if !add_tray_icon(hwnd, true) {
                        SetTimer(hwnd, TRAY_RETRY_TIMER_ID, 1500, None);
                    }
                    let _ = ready_tx.send(());

                    let mut msg: MSG = std::mem::zeroed();
                    while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }

                    UnregisterClassW(class_w.as_ptr(), hinstance);
                    if TRAY_HICON_OWNED.swap(false, Ordering::SeqCst) {
                        let raw = TRAY_HICON_RAW.swap(0, Ordering::SeqCst);
                        if raw != 0 {
                            DestroyIcon(raw as HICON);
                        }
                    }
                })
                .ok();

            let _ = ready_rx.recv_timeout(Duration::from_secs(2));
            Self {
                hwnd_raw,
                join_handle,
            }
        }
    }

    impl Drop for SystemTrayRunner {
        fn drop(&mut self) {
            let raw = self.hwnd_raw.swap(0, Ordering::SeqCst);
            if raw != 0 {
                unsafe {
                    PostMessageW(raw as HWND, WM_TRAY_SHUTDOWN, 0, 0);
                }
            }
            if let Some(jh) = self.join_handle.take() {
                let _ = jh.join();
            }
        }
    }

    pub struct GlobalHotkeyRunner {
        hwnd_raw: Arc<AtomicIsize>,
        pending: Arc<Mutex<Vec<HotkeyBinding>>>,
        join_handle: Option<JoinHandle<()>>,
    }

    impl GlobalHotkeyRunner {
        pub fn start(shared: Arc<PlatformShared>) -> Self {
            let hwnd_raw = Arc::new(AtomicIsize::new(0));
            let hwnd_clone = hwnd_raw.clone();
            let pending = Arc::new(Mutex::new(Vec::<HotkeyBinding>::new()));
            let pending_clone = pending.clone();
            let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<()>(1);

            let join_handle = thread::Builder::new()
                .name("mincapture-global-hotkeys".into())
                .spawn(move || unsafe {
                    let static_cls = wide_null("STATIC");
                    let title = wide_null("MinCaptureGlobalHotkeys");
                    let hwnd = CreateWindowExW(
                        0,
                        static_cls.as_ptr(),
                        title.as_ptr(),
                        0,
                        0,
                        0,
                        0,
                        0,
                        HWND_MESSAGE,
                        null_mut(),
                        null_mut(),
                        null(),
                    );
                    hwnd_clone.store(hwnd as isize, Ordering::SeqCst);
                    let _ = ready_tx.send(());
                    if hwnd.is_null() {
                        return;
                    }

                    let mut registered: std::collections::HashMap<i32, HotkeyAction> =
                        std::collections::HashMap::new();

                    let apply = |hwnd: HWND,
                                 registered: &mut std::collections::HashMap<i32, HotkeyAction>,
                                 list: Vec<HotkeyBinding>| {
                        for id in registered.keys() {
                            UnregisterHotKey(hwnd, *id);
                        }
                        registered.clear();

                        let mut next_id = 100i32;
                        let mut conflicts: Vec<(String, String)> = Vec::new();
                        for b in list {
                            let trimmed = b.combo.trim();
                            if trimmed.is_empty() {
                                continue;
                            }
                            if let Some((mods, vk)) = parse_hotkey_combo(trimmed) {
                                let id = next_id;
                                next_id += 1;
                                if RegisterHotKey(hwnd, id, mods, vk) != 0 {
                                    registered.insert(id, b.action);
                                } else {
                                    conflicts.push((trimmed.to_string(), b.action.label()));
                                }
                            } else {
                                conflicts.push((trimmed.to_string(), b.action.label()));
                            }
                        }
                        if !conflicts.is_empty() {
                            shared.emit(PlatformCommand::HotkeyConflicts(conflicts));
                        }
                    };

                    if let Ok(list) = pending_clone.lock().map(|g| g.clone()) {
                        if !list.is_empty() {
                            apply(hwnd, &mut registered, list);
                        }
                    }

                    let mut msg: MSG = std::mem::zeroed();
                    while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                        if msg.message == WM_HOTKEY_REBIND {
                            if let Ok(list) = pending_clone.lock().map(|g| g.clone()) {
                                apply(hwnd, &mut registered, list);
                            }
                        } else if msg.message == WM_HOTKEY {
                            let id = msg.wParam as i32;
                            if let Some(action) = registered.get(&id) {
                                shared.emit(action.clone().into_command());
                            }
                        } else {
                            TranslateMessage(&msg);
                            DispatchMessageW(&msg);
                        }
                    }

                    for id in registered.keys() {
                        UnregisterHotKey(hwnd, *id);
                    }
                    DestroyWindow(hwnd);
                    hwnd_clone.store(0, Ordering::SeqCst);
                })
                .ok();

            let _ = ready_rx.recv_timeout(Duration::from_secs(2));
            Self {
                hwnd_raw,
                pending,
                join_handle,
            }
        }

        pub fn rebind(&self, bindings: Vec<HotkeyBinding>) {
            if let Ok(mut g) = self.pending.lock() {
                *g = bindings;
            }
            let raw = self.hwnd_raw.load(Ordering::SeqCst);
            if raw != 0 {
                unsafe {
                    PostMessageW(raw as HWND, WM_HOTKEY_REBIND, 0, 0);
                }
            }
        }
    }

    impl Drop for GlobalHotkeyRunner {
        fn drop(&mut self) {
            let raw = self.hwnd_raw.swap(0, Ordering::SeqCst);
            if raw != 0 {
                unsafe {
                    PostMessageW(raw as HWND, WM_QUIT, 0, 0);
                }
            }
            if let Some(jh) = self.join_handle.take() {
                let _ = jh.join();
            }
        }
    }

    pub fn set_window_physical_bounds_topmost(
        hwnd_raw: isize,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        activate: bool,
    ) {
        if hwnd_raw == 0 {
            return;
        }
        let mut flags = SWP_SHOWWINDOW;
        if !activate {
            flags |= SWP_NOACTIVATE;
        }
        unsafe {
            SetWindowPos(hwnd_raw as HWND, HWND_TOPMOST, x, y, w.max(1), h.max(1), flags);
            if activate {
                SetForegroundWindow(hwnd_raw as HWND);
            }
        }
    }

    pub fn set_window_exclude_from_capture(hwnd_raw: isize, exclude: bool) {
        if hwnd_raw == 0 {
            return;
        }
        unsafe {
            SetWindowDisplayAffinity(
                hwnd_raw as HWND,
                if exclude {
                    WDA_EXCLUDEFROMCAPTURE
                } else {
                    WDA_NONE
                },
            );
        }
    }

    pub fn set_window_opacity(hwnd_raw: isize, opacity: f32) {
        if hwnd_raw == 0 {
            return;
        }
        let alpha = (opacity.clamp(0.25, 1.0) * 255.0).round() as u8;
        unsafe {
            let hwnd = hwnd_raw as HWND;
            let ex = GetWindowLongW(hwnd, GWL_EXSTYLE);
            if (ex & WS_EX_LAYERED as i32) == 0 {
                SetWindowLongW(hwnd, GWL_EXSTYLE, ex | WS_EX_LAYERED as i32);
            }
            SetLayeredWindowAttributes(hwnd, 0, alpha, LWA_ALPHA);
        }
    }

    pub fn set_window_click_through(hwnd_raw: isize) {
        if hwnd_raw == 0 {
            return;
        }
        unsafe {
            let hwnd = hwnd_raw as HWND;
            let ex = GetWindowLongW(hwnd, GWL_EXSTYLE);
            let next = ex
                | WS_EX_LAYERED as i32
                | WS_EX_TRANSPARENT as i32
                | WS_EX_TOOLWINDOW as i32
                | WS_EX_NOACTIVATE as i32;
            SetWindowLongW(hwnd, GWL_EXSTYLE, next);
        }
    }

    pub fn set_startup_registry(enable: bool) -> Result<(), String> {
        unsafe {
            let subkey = wide_null(RUN_REG_SUBKEY);
            let value_name = wide_null(RUN_VALUE_NAME);
            let mut hkey: HKEY = null_mut();
            if enable {
                let rc = RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    subkey.as_ptr(),
                    0,
                    null_mut(),
                    REG_OPTION_NON_VOLATILE,
                    KEY_SET_VALUE,
                    null(),
                    &mut hkey,
                    null_mut(),
                );
                if rc != 0 {
                    return Err(format!("RegCreateKeyExW failed ({rc})"));
                }
                let exe = std::env::current_exe().map_err(|e| e.to_string())?;
                let cmd_w = wide_null(&format_startup_command(&exe));
                let rc2 = RegSetValueExW(
                    hkey,
                    value_name.as_ptr(),
                    0,
                    REG_SZ,
                    cmd_w.as_ptr() as *const u8,
                    (cmd_w.len() * 2) as u32,
                );
                RegCloseKey(hkey);
                if rc2 != 0 {
                    return Err(format!("RegSetValueExW failed ({rc2})"));
                }
            } else {
                let rc = RegOpenKeyExW(
                    HKEY_CURRENT_USER,
                    subkey.as_ptr(),
                    0,
                    KEY_SET_VALUE,
                    &mut hkey,
                );
                if rc == 0 {
                    let _ = RegDeleteValueW(hkey, value_name.as_ptr());
                    RegCloseKey(hkey);
                }
            }
        }
        Ok(())
    }

    pub fn open_path_in_explorer(path: &str) {
        let p = Path::new(path);
        let arg = if p.is_file() {
            format!("/select,\"{}\"", path.replace('/', "\\"))
        } else {
            format!("\"{}\"", path.replace('/', "\\"))
        };
        let op = wide_null("open");
        let exe = wide_null("explorer.exe");
        let params = wide_null(&arg);
        unsafe {
            ShellExecuteW(
                null_mut(),
                op.as_ptr(),
                exe.as_ptr(),
                params.as_ptr(),
                null(),
                SW_SHOWNORMAL,
            );
        }
    }

    pub fn open_file_default(path: &str) {
        let op = wide_null("open");
        let file = wide_null(&path.replace('/', "\\"));
        unsafe {
            ShellExecuteW(
                null_mut(),
                op.as_ptr(),
                file.as_ptr(),
                null(),
                null(),
                SW_SHOWNORMAL,
            );
        }
    }

    pub fn get_system_dpi_scale() -> f32 {
        unsafe { (GetDpiForSystem().max(96) as f32) / 96.0 }
    }

    pub fn get_primary_screen_logical_size() -> (f32, f32) {
        let scale = get_system_dpi_scale();
        unsafe {
            let w = GetSystemMetrics(SM_CXSCREEN).max(800) as f32 / scale;
            let h = GetSystemMetrics(SM_CYSCREEN).max(600) as f32 / scale;
            (w, h)
        }
    }
}

#[cfg(not(windows))]
mod win {
    use super::*;
    pub struct SingleInstanceGuard;
    impl SingleInstanceGuard {
        pub fn try_acquire(_wake_existing: bool) -> Option<Self> {
            Some(Self)
        }
    }
    pub struct SystemTrayRunner;
    impl SystemTrayRunner {
        pub fn start(_shared: Arc<PlatformShared>) -> Self {
            Self
        }
    }
    pub struct GlobalHotkeyRunner;
    impl GlobalHotkeyRunner {
        pub fn start(_shared: Arc<PlatformShared>) -> Self {
            Self
        }
        pub fn rebind(&self, _bindings: Vec<HotkeyBinding>) {}
    }
    pub fn set_window_physical_bounds_topmost(
        _hwnd_raw: isize,
        _x: i32,
        _y: i32,
        _w: i32,
        _h: i32,
        _activate: bool,
    ) {
    }
    pub fn set_window_exclude_from_capture(_hwnd_raw: isize, _exclude: bool) {}
    pub fn set_window_opacity(_hwnd_raw: isize, _opacity: f32) {}
    pub fn set_window_click_through(_hwnd_raw: isize) {}
    pub fn set_startup_registry(_enable: bool) -> Result<(), String> {
        Ok(())
    }
    pub fn open_path_in_explorer(_path: &str) {}
    pub fn open_file_default(_path: &str) {}
    pub fn get_system_dpi_scale() -> f32 {
        1.0
    }
    pub fn get_primary_screen_logical_size() -> (f32, f32) {
        (1920.0, 1080.0)
    }
}

pub use win::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_windows_global_hotkey_combos() {
        let (mods, vk) = parse_hotkey_combo("Ctrl+Shift+A").expect("Ctrl+Shift+A");
        assert_eq!(vk, 'A' as u32);
        assert_ne!(mods & 0x0002, 0); // MOD_CONTROL
        assert_ne!(mods & 0x0004, 0); // MOD_SHIFT
        assert_ne!(mods & 0x4000, 0); // MOD_NOREPEAT

        let (m2, vk2) = parse_hotkey_combo("Alt+F12").expect("Alt+F12");
        assert_eq!(vk2, 0x7B);
        assert_ne!(m2 & 0x0001, 0);

        assert!(parse_hotkey_combo("Ctrl+Shift+PrintScreen").is_some());
        assert!(parse_hotkey_combo("Ctrl+Shift").is_none());
        assert!(parse_hotkey_combo("").is_none());
    }

    #[test]
    fn loads_embedded_window_icon() {
        assert!(load_window_icon().is_some());
    }
}
