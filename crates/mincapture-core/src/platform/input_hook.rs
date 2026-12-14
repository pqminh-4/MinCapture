use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;

use crate::events::{emit_event, EventSink};

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InputHudEvent {
    pub kind: String, // "click" | "key"
    pub label: String,
    pub accent: String,
    /// Physical desktop coordinates for click ripple overlays
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub virtual_x: i32,
    pub virtual_y: i32,
    pub virtual_width: i32,
    pub virtual_height: i32,
}

static INPUT_HOOK_ACTIVE: AtomicBool = AtomicBool::new(false);
static ENABLE_CLICKS: AtomicBool = AtomicBool::new(true);
static ENABLE_KEYS: AtomicBool = AtomicBool::new(true);
static EVENT_TX_CELL: OnceLock<Mutex<Option<SyncSender<InputHudEvent>>>> = OnceLock::new();

fn enqueue_hud(kind: &str, label: &str, accent: &str, pt: Option<(i32, i32)>) {
    if !INPUT_HOOK_ACTIVE.load(Ordering::Relaxed) {
        return;
    }
    if kind == "click" && !ENABLE_CLICKS.load(Ordering::Relaxed) {
        return;
    }
    if kind == "key" && !ENABLE_KEYS.load(Ordering::Relaxed) {
        return;
    }
    let (vx, vy, vw, vh) = crate::platform::windows_info::get_virtual_desktop_bounds();
    // Use try_lock + try_send so the Win32 low-level hook callback NEVER blocks or hits LowLevelHooksTimeout
    if let Some(cell) = EVENT_TX_CELL.get() {
        if let Ok(guard) = cell.try_lock() {
            if let Some(ref tx) = *guard {
                let _ = tx.try_send(InputHudEvent {
                    kind: kind.to_string(),
                    label: label.to_string(),
                    accent: accent.to_string(),
                    x: pt.map(|p| p.0),
                    y: pt.map(|p| p.1),
                    virtual_x: vx,
                    virtual_y: vy,
                    virtual_width: vw.max(1),
                    virtual_height: vh.max(1),
                });
            }
        }
    }
}

struct ActiveHookHandle {
    stop: Arc<AtomicBool>,
    hook_tid: Arc<AtomicU32>,
    install_clicks: bool,
    install_keys: bool,
    hook_thread: Option<JoinHandle<()>>,
    emitter_thread: Option<JoinHandle<()>>,
}

#[derive(Default)]
pub struct InputHookController {
    active: Option<ActiveHookHandle>,
}

impl InputHookController {
    pub fn is_active(&self) -> bool {
        self.active.is_some()
    }

    pub fn set_filters(&self, clicks: bool, keys: bool) {
        ENABLE_CLICKS.store(clicks, Ordering::Relaxed);
        ENABLE_KEYS.store(keys, Ordering::Relaxed);
    }

    pub fn stop(&mut self) {
        INPUT_HOOK_ACTIVE.store(false, Ordering::SeqCst);
        if let Some(cell) = EVENT_TX_CELL.get() {
            if let Ok(mut g) = cell.lock() {
                *g = None;
            }
        }
        if let Some(mut handle) = self.active.take() {
            handle.stop.store(true, Ordering::SeqCst);
            #[cfg(target_os = "windows")]
            {
                use windows::Win32::Foundation::{LPARAM, WPARAM};
                use windows::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_QUIT};
                let tid = handle.hook_tid.load(Ordering::Acquire);
                if tid != 0 {
                    unsafe {
                        let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
                    }
                }
            }
            if let Some(t) = handle.hook_thread.take() {
                let _ = t.join();
            }
            if let Some(t) = handle.emitter_thread.take() {
                let _ = t.join();
            }
        }
    }

    #[cfg(target_os = "windows")]
    pub fn set_enabled_with_filters(
        &mut self,
        sink: &EventSink,
        enabled: bool,
        clicks: bool,
        keys: bool,
    ) -> bool {
        self.set_filters(clicks, keys);

        if !enabled || (!clicks && !keys) {
            self.stop();
            return false;
        }

        // If already running with the exact same hook set, keep running without restart
        if let Some(ref h) = self.active {
            if h.install_clicks == clicks && h.install_keys == keys {
                INPUT_HOOK_ACTIVE.store(true, Ordering::SeqCst);
                return true;
            }
        }
        if self.active.is_some() {
            self.stop();
        }

        let (tx, rx) = mpsc::sync_channel::<InputHudEvent>(64);
        let cell = EVENT_TX_CELL.get_or_init(|| Mutex::new(None));
        if let Ok(mut g) = cell.lock() {
            *g = Some(tx);
        }

        let sink_clone = sink.clone();
        let emitter_thread = std::thread::spawn(move || {
            while let Ok(evt) = rx.recv() {
                emit_event(&sink_clone, "mincapture://input-event", &evt);
            }
        });

        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = stop.clone();
        let hook_tid = Arc::new(AtomicU32::new(0));
        let hook_tid_thread = hook_tid.clone();
        let (ready_tx, ready_rx) = mpsc::sync_channel::<bool>(1);
        INPUT_HOOK_ACTIVE.store(true, Ordering::SeqCst);

        let hook_thread = std::thread::spawn(move || {
            use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
            use windows::Win32::System::Threading::GetCurrentThreadId;
            use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
            use windows::Win32::UI::WindowsAndMessaging::{
                CallNextHookEx, DispatchMessageW, GetMessageW, PeekMessageW, SetWindowsHookExW,
                TranslateMessage, UnhookWindowsHookEx, HHOOK, KBDLLHOOKSTRUCT, MSG,
                MSLLHOOKSTRUCT, PM_NOREMOVE, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_KEYDOWN,
                WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_RBUTTONDOWN, WM_SYSKEYDOWN,
            };

            unsafe extern "system" fn mouse_proc(
                code: i32,
                wparam: WPARAM,
                lparam: LPARAM,
            ) -> LRESULT {
                if code == 0 && lparam.0 != 0 && INPUT_HOOK_ACTIVE.load(Ordering::Relaxed) {
                    let msg = wparam.0 as u32;
                    if msg == WM_LBUTTONDOWN || msg == WM_RBUTTONDOWN || msg == WM_MBUTTONDOWN {
                        let ms = &*(lparam.0 as *const MSLLHOOKSTRUCT);
                        let pt = Some((ms.pt.x, ms.pt.y));
                        match msg {
                            WM_LBUTTONDOWN => enqueue_hud("click", "L-Click", "cyan", pt),
                            WM_RBUTTONDOWN => enqueue_hud("click", "R-Click", "titanium", pt),
                            WM_MBUTTONDOWN => enqueue_hud("click", "M-Click", "violet", pt),
                            _ => {}
                        }
                    }
                }
                CallNextHookEx(HHOOK::default(), code, wparam, lparam)
            }

            unsafe extern "system" fn kb_proc(
                code: i32,
                wparam: WPARAM,
                lparam: LPARAM,
            ) -> LRESULT {
                if code == 0 && lparam.0 != 0 && INPUT_HOOK_ACTIVE.load(Ordering::Relaxed) {
                    let msg = wparam.0 as u32;
                    if msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN {
                        let kb = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
                        let vk = kb.vkCode;
                        // Only render clean display labels for shortcuts & named keys (never logs passwords)
                        let ctrl = (GetAsyncKeyState(0x11) as u16 & 0x8000) != 0;
                        let shift = (GetAsyncKeyState(0x10) as u16 & 0x8000) != 0;
                        let alt = (GetAsyncKeyState(0x12) as u16 & 0x8000) != 0;
                        let win_key = ((GetAsyncKeyState(0x5B) as u16 & 0x8000) != 0)
                            || ((GetAsyncKeyState(0x5C) as u16 & 0x8000) != 0);

                        let key_name: Option<String> = match vk {
                            0x0D => Some("Enter".into()),
                            0x1B => Some("Esc".into()),
                            0x09 => Some("Tab".into()),
                            0x20 => Some("Space".into()),
                            0x08 => Some("⌫".into()),
                            0x2E => Some("Del".into()),
                            0x25 => Some("←".into()),
                            0x26 => Some("↑".into()),
                            0x27 => Some("→".into()),
                            0x28 => Some("↓".into()),
                            0x41..=0x5A if ctrl || alt || win_key => {
                                Some(((vk as u8) as char).to_string())
                            }
                            0x30..=0x39 if ctrl || alt || win_key => {
                                Some(((vk as u8) as char).to_string())
                            }
                            0x70..=0x7B => Some(format!("F{}", vk - 0x6F)),
                            _ => None,
                        };

                        if let Some(k) = key_name {
                            let mut parts = Vec::new();
                            if win_key {
                                parts.push("Win");
                            }
                            if ctrl {
                                parts.push("Ctrl");
                            }
                            if alt {
                                parts.push("Alt");
                            }
                            if shift {
                                parts.push("Shift");
                            }
                            let label = if parts.is_empty() {
                                k
                            } else {
                                format!("{} + {k}", parts.join(" + "))
                            };
                            enqueue_hud("key", &label, "violet", None);
                        }
                    }
                }
                CallNextHookEx(HHOOK::default(), code, wparam, lparam)
            }

            unsafe {
                // Force creation of this thread's Win32 message queue before exposing its TID
                let mut init_msg = MSG::default();
                let _ = PeekMessageW(&mut init_msg, None, 0, 0, PM_NOREMOVE);
                hook_tid_thread.store(GetCurrentThreadId(), Ordering::Release);

                // Only install the exact low-level hooks requested (never install WH_KEYBOARD_LL if keys=false)
                let h_mouse = if clicks {
                    SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), None, 0).ok()
                } else {
                    None
                };
                let h_kb = if keys {
                    SetWindowsHookExW(WH_KEYBOARD_LL, Some(kb_proc), None, 0).ok()
                } else {
                    None
                };
                let installed_any = h_mouse.is_some() || h_kb.is_some();
                let _ = ready_tx.try_send(installed_any);

                if installed_any {
                    // Blocking GetMessageW pumps low-level hooks with ZERO artificial sleep latency
                    // (previously PeekMessageW + sleep(8ms) stalled system-wide mouse/keyboard by 15.6ms!)
                    let mut msg = MSG::default();
                    while !stop_thread.load(Ordering::Relaxed) {
                        let ret = GetMessageW(&mut msg, None, 0, 0);
                        if ret.0 <= 0 {
                            break;
                        }
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }

                if let Some(h) = h_mouse {
                    let _ = UnhookWindowsHookEx(h);
                }
                if let Some(h) = h_kb {
                    let _ = UnhookWindowsHookEx(h);
                }
            }
        });

        let ok = ready_rx
            .recv_timeout(std::time::Duration::from_millis(500))
            .unwrap_or(false);
        if !ok {
            INPUT_HOOK_ACTIVE.store(false, Ordering::SeqCst);
            let _ = hook_thread.join();
            if let Some(cell) = EVENT_TX_CELL.get() {
                if let Ok(mut g) = cell.lock() {
                    *g = None;
                }
            }
            let _ = emitter_thread.join();
            return false;
        }

        self.active = Some(ActiveHookHandle {
            stop,
            hook_tid,
            install_clicks: clicks,
            install_keys: keys,
            hook_thread: Some(hook_thread),
            emitter_thread: Some(emitter_thread),
        });
        true
    }

    #[cfg(not(target_os = "windows"))]
    pub fn set_enabled_with_filters(
        &mut self,
        _sink: &EventSink,
        _enabled: bool,
        _clicks: bool,
        _keys: bool,
    ) -> bool {
        false
    }

    pub fn set_enabled(&mut self, sink: &EventSink, enabled: bool) -> bool {
        let mut clicks = ENABLE_CLICKS.load(Ordering::Relaxed);
        let keys = ENABLE_KEYS.load(Ordering::Relaxed);
        // Preserve user's click/key filter preferences; only default clicks=true if BOTH were disabled
        if enabled && !clicks && !keys {
            clicks = true;
        }
        self.set_enabled_with_filters(sink, enabled, clicks, keys)
    }
}

impl Drop for InputHookController {
    fn drop(&mut self) {
        self.stop();
    }
}
