use std::ffi::{CStr, CString};
use std::os::raw::c_char;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Once, RwLock};

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use mincapture_core::broadcast::model::{
    BroadcastDeviceInventory, BroadcastProject, BroadcastRuntimeStatus,
};
use mincapture_core::broadcast::sources::webcam::{list_webcams, spawn_webcam_capture};
use mincapture_core::broadcast::sources::FrameSlot;
use mincapture_core::broadcast::virtual_cam::{
    inspect_driver_status, register_driver, unregister_driver,
};
use mincapture_core::capture::qr_color::{decode_qr_from_rgba, sample_pixel_rgba};
use mincapture_core::capture::screen::{
    capture_monitor_target, capture_virtual_desktop, crop_rgba_buffer, list_monitors_info,
    persist_capture_files_atomic, save_rgba_as_capture,
};
use mincapture_core::capture::scroll::capture_scrolling_region;
use mincapture_core::events::{emit_event, CoreEventSink, EventSink};
use mincapture_core::ocr::models::{download_default_models, import_local_models, inspect_model_status};
use mincapture_core::platform::clipboard;
use mincapture_core::platform::diagnostics::{
    collect_system_report, download_and_install_ffmpeg, import_ffmpeg_from_file,
};
use mincapture_core::platform::windows_info::enumerate_visible_windows;
use mincapture_core::recorder::export::export_trimmed_media_with_id;
use mincapture_core::recorder::probe::{invalidate_probe_cache, probe_hardware};
use mincapture_core::state::{CoreState, MonitorInfo, WindowRectInfo};
use mincapture_core::storage::db::{CaptureRecord, LibraryQuery};
use mincapture_core::storage::settings::AppSettings;
use mincapture_core::updater::{check_for_native_updates, download_and_install_native_update};

static TRACING_INIT: Once = Once::new();

pub type EventCallbackFn = extern "C" fn(event_name: *const c_char, payload_json: *const c_char);

struct FfiEventSink {
    cb: RwLock<Option<EventCallbackFn>>,
}

impl CoreEventSink for FfiEventSink {
    fn emit_json(&self, event: &str, payload_json: String) {
        // Hold the read lock across the callback invocation so `mincapture_shutdown`'s
        // write lock is guaranteed not to finish while any native thread is inside the C# delegate.
        if let Ok(guard) = self.cb.read() {
            if let Some(cb) = *guard {
                if let (Ok(ev_c), Ok(pl_c)) = (CString::new(event), CString::new(payload_json)) {
                    let _ = catch_unwind(AssertUnwindSafe(|| {
                        cb(ev_c.as_ptr(), pl_c.as_ptr());
                    }));
                }
            }
        }
    }
}

pub struct MinCaptureHandle {
    state: Arc<CoreState>,
    sink_impl: Arc<FfiEventSink>,
    sink: EventSink,
    rt: tokio::runtime::Runtime,
    pip_webcam: Mutex<Option<(Arc<FrameSlot>, Arc<AtomicBool>)>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CaptureSessionPayload {
    session_id: String,
    mode: String,
    virtual_x: i32,
    virtual_y: i32,
    width: u32,
    height: u32,
    monitors: Vec<MonitorInfo>,
    windows: Vec<WindowRectInfo>,
}

struct BusyFlagGuard(Arc<AtomicBool>);
impl Drop for BusyFlagGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

fn cstr_to_string(ptr: *const c_char) -> String {
    if ptr.is_null() {
        return String::new();
    }
    unsafe { CStr::from_ptr(ptr) }
        .to_string_lossy()
        .into_owned()
}

fn into_c_string(s: String) -> *mut c_char {
    // Strip interior NUL bytes defensively so CString::new never fails
    let clean = if s.contains('\0') {
        s.replace('\0', "")
    } else {
        s
    };
    CString::new(clean)
        .unwrap_or_else(|_| CString::new("{\"ok\":false,\"error\":\"FFI string error\"}").unwrap())
        .into_raw()
}

fn ok_envelope<T: Serialize>(data: &T) -> String {
    serde_json::to_string(&json!({ "ok": true, "data": data }))
        .unwrap_or_else(|e| err_envelope(&format!("Serialize error: {e}")))
}

fn err_envelope(msg: &str) -> String {
    serde_json::to_string(&json!({ "ok": false, "error": msg }))
        .unwrap_or_else(|_| "{\"ok\":false,\"error\":\"Serialization failed\"}".to_string())
}

fn spawn_bg_ocr(state: Arc<CoreState>, sink: EventSink, capture_id: String, file_path: String) {
    let auto_index = state
        .settings
        .read()
        .map(|s| s.ocr.auto_index_captures)
        .unwrap_or(false);
    if !auto_index {
        return;
    }
    std::thread::spawn(move || {
        let (engine_pref, lang_pref, keep_indent) = state
            .settings
            .read()
            .map(|s| {
                (
                    s.ocr.engine.clone(),
                    s.ocr.language.clone(),
                    s.ocr.preserve_code_indent,
                )
            })
            .unwrap_or_else(|_| ("auto".to_string(), "vi-en".to_string(), true));
        let Ok(dyn_img) = image::open(&file_path) else {
            return;
        };
        let rgba = dyn_img.to_rgba8();
        let res = {
            let Ok(mut mgr) = state.ocr.lock() else {
                return;
            };
            mgr.recognize_with_language(
                &state.models_dir,
                &rgba,
                &engine_pref,
                &lang_pref,
                keep_indent,
            )
        };
        if let Ok(ocr_res) = res {
            let blocks_json = serde_json::to_string(&ocr_res.blocks).ok();
            if let Ok(db) = state.db.lock() {
                let _ = db.update_ocr(&capture_id, &ocr_res.full_text, blocks_json.as_deref());
            }
            emit_event(
                &sink,
                "mincapture://capture-ocr-updated",
                &json!({
                    "captureId": capture_id,
                    "ocrText": ocr_res.full_text,
                    "ocrBlocksJson": blocks_json,
                }),
            );
        }
    });
}

fn validate_managed_path(state: &CoreState, raw_path: &str) -> Result<PathBuf, String> {
    let target = Path::new(raw_path);
    if !target.exists() {
        return Err("File or folder does not exist on disk".to_string());
    }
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
        .map(|db| db.has_tracked_path(raw_path))
        .unwrap_or(false);
    if !in_allowed && !tracked {
        return Err("Access denied: path is outside MinCapture managed folders".to_string());
    }
    Ok(canon)
}

fn strip_verbatim_prefix(path: &Path) -> String {
    let s = path.to_string_lossy();
    if let Some(unc) = s.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}")
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        s.into_owned()
    }
}

#[no_mangle]
pub extern "C" fn mincapture_init(event_cb: Option<EventCallbackFn>) -> *mut MinCaptureHandle {
    catch_unwind(AssertUnwindSafe(|| {
        TRACING_INIT.call_once(|| {
            let _ = tracing_subscriber::fmt()
                .with_env_filter(
                    tracing_subscriber::EnvFilter::try_from_default_env()
                        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
                )
                .try_init();
        });

        let Ok(rt) = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_name("mincapture-core-rt")
            .build()
        else {
            return std::ptr::null_mut();
        };

        let Ok(state) = CoreState::init() else {
            return std::ptr::null_mut();
        };
        // Native Avalonia UI renders raw RGBA8 directly at 60 FPS without JPEG encode/decode overhead!
        state.broadcast.set_raw_preview_mode(true);

        let sink_impl = Arc::new(FfiEventSink {
            cb: RwLock::new(event_cb),
        });
        let sink: EventSink = sink_impl.clone();

        let handle = Box::new(MinCaptureHandle {
            state: Arc::new(state),
            sink_impl,
            sink,
            rt,
            pip_webcam: Mutex::new(None),
        });
        Box::into_raw(handle)
    }))
    .unwrap_or(std::ptr::null_mut())
}

/// Shuts down all background capture/broadcast/audio workers and frees the core handle.
///
/// # Safety
/// `handle` must be either null or a valid pointer returned by `mincapture_init` that has not
/// already been passed to `mincapture_shutdown`.
#[no_mangle]
pub unsafe extern "C" fn mincapture_shutdown(handle: *mut MinCaptureHandle) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if handle.is_null() {
            return;
        }
        let boxed = unsafe { Box::from_raw(handle) };
        if let Ok(mut pip) = boxed.pip_webcam.lock() {
            if let Some((_, stop)) = pip.take() {
                stop.store(true, Ordering::SeqCst);
            }
        }
        if let Ok(mut guard) = boxed.sink_impl.cb.write() {
            *guard = None;
        }
        boxed.state.shutdown_all();
        drop(boxed);
    }));
}

/// Frees a UTF-8 C string previously returned by `mincapture_invoke` or `mincapture_save_annotated_rgba`.
///
/// # Safety
/// `ptr` must be null or a pointer originally returned by this library and not yet freed.
#[no_mangle]
pub unsafe extern "C" fn mincapture_free_string(ptr: *mut c_char) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if ptr.is_null() {
            return;
        }
        unsafe {
            let _ = CString::from_raw(ptr);
        }
    }));
}

/// Zero-JPEG direct copy of the latest Broadcast Studio DX12 RGBA8 frame into a caller buffer
/// (e.g., Avalonia `WriteableBitmap.Lock().Address`).
///
/// Returns:
/// - `1`  : New frame copied successfully (`out_seq`, `out_width`, `out_height` populated).
/// - `0`  : Frame unchanged (`seq == last_seq`).
/// - `-1` : Caller buffer too small (`out_width`, `out_height` populated with required dimensions).
/// - `-2` : No frame rendered yet or invalid handle.
///
/// # Safety
/// `handle` must be a live handle from `mincapture_init`; any non-null output pointers must be
/// valid for writes, and `out_buf` must point to at least `out_cap` writable bytes.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn mincapture_broadcast_copy_frame(
    handle: *mut MinCaptureHandle,
    is_preview: u8,
    last_seq: u64,
    out_buf: *mut u8,
    out_cap: usize,
    out_seq: *mut u64,
    out_width: *mut u32,
    out_height: *mut u32,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        if handle.is_null() {
            return -2;
        }
        let h = unsafe { &*handle };
        let Some((seq, w, h_px, pixels)) = h.state.broadcast.latest_raw_frame(is_preview != 0) else {
            return -2;
        };
        if !out_seq.is_null() {
            unsafe { *out_seq = seq };
        }
        if !out_width.is_null() {
            unsafe { *out_width = w };
        }
        if !out_height.is_null() {
            unsafe { *out_height = h_px };
        }
        if seq == last_seq {
            return 0;
        }
        let Some(needed) = (w as usize)
            .checked_mul(h_px as usize)
            .and_then(|n| n.checked_mul(4))
        else {
            return -2;
        };
        if pixels.len() < needed {
            return -2;
        }
        if out_buf.is_null() || out_cap < needed {
            return -1;
        }
        unsafe {
            std::ptr::copy_nonoverlapping(pixels.as_ptr(), out_buf, needed);
        }
        1
    }))
    .unwrap_or(-2)
}

/// Zero-JPEG direct copy of the latest Quick Recorder Webcam PiP RGBA8 frame into a caller buffer.
///
/// Returns: `1` = copied, `0` = unchanged, `-1` = buffer too small, `-2` = inactive / no frame yet.
///
/// # Safety
/// `handle` must be a live handle; any non-null output pointers must be valid for writes.
#[no_mangle]
pub unsafe extern "C" fn mincapture_webcam_copy_frame(
    handle: *mut MinCaptureHandle,
    last_seq: u64,
    out_buf: *mut u8,
    out_cap: usize,
    out_seq: *mut u64,
    out_width: *mut u32,
    out_height: *mut u32,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        if handle.is_null() {
            return -2;
        }
        let h = unsafe { &*handle };
        let slot = match h.pip_webcam.lock() {
            Ok(g) => g.as_ref().map(|(s, _)| s.clone()),
            Err(_) => None,
        };
        let Some(slot) = slot else {
            return -2;
        };
        let Some(frame) = slot.snapshot() else {
            return -2;
        };
        if !out_seq.is_null() {
            unsafe { *out_seq = frame.generation };
        }
        if !out_width.is_null() {
            unsafe { *out_width = frame.width };
        }
        if !out_height.is_null() {
            unsafe { *out_height = frame.height };
        }
        if frame.generation == last_seq {
            return 0;
        }
        let Some(needed) = (frame.width as usize)
            .checked_mul(frame.height as usize)
            .and_then(|n| n.checked_mul(4))
        else {
            return -2;
        };
        if frame.rgba.len() < needed {
            return -2;
        }
        if out_buf.is_null() || out_cap < needed {
            return -1;
        }
        unsafe {
            std::ptr::copy_nonoverlapping(frame.rgba.as_ptr(), out_buf, needed);
        }
        1
    }))
    .unwrap_or(-2)
}

/// Zero-decode direct copy of a frozen capture session's RGBA8 desktop screenshot into
/// Avalonia's `OverlayWindow` `WriteableBitmap`.
///
/// Returns:
/// - `1`  : Copied successfully.
/// - `-1` : Buffer too small (`out_width`, `out_height` set).
/// - `-2` : Session not found or invalid args.
///
/// # Safety
/// `handle` must be a live handle, `session_id` must be a valid NUL-terminated UTF-8 string,
/// and `out_buf` must point to at least `out_cap` writable bytes when non-null.
#[no_mangle]
pub unsafe extern "C" fn mincapture_session_copy_rgba(
    handle: *mut MinCaptureHandle,
    session_id: *const c_char,
    out_buf: *mut u8,
    out_cap: usize,
    out_width: *mut u32,
    out_height: *mut u32,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        if handle.is_null() || session_id.is_null() {
            return -2;
        }
        let h = unsafe { &*handle };
        let sid = cstr_to_string(session_id);
        let Ok(sessions) = h.state.sessions.read() else {
            return -2;
        };
        let Some(sess) = sessions.get(&sid) else {
            return -2;
        };
        if !out_width.is_null() {
            unsafe { *out_width = sess.width };
        }
        if !out_height.is_null() {
            unsafe { *out_height = sess.height };
        }
        let Some(needed) = (sess.width as usize)
            .checked_mul(sess.height as usize)
            .and_then(|n| n.checked_mul(4))
        else {
            return -2;
        };
        if sess.rgba.len() < needed {
            return -2;
        }
        if out_buf.is_null() || out_cap < needed {
            return -1;
        }
        unsafe {
            std::ptr::copy_nonoverlapping(sess.rgba.as_ptr(), out_buf, needed);
        }
        1
    }))
    .unwrap_or(-2)
}

/// Direct raw RGBA8 save/copy for Avalonia Annotation Studio (no PNG base64 roundtrip).
///
/// # Safety
/// `handle` must be a live handle, `rgba_ptr` must point to at least `rgba_len` readable bytes
/// (which must be `>= width * height * 4`), and `options_json` must be null or a valid NUL-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn mincapture_save_annotated_rgba(
    handle: *mut MinCaptureHandle,
    rgba_ptr: *const u8,
    rgba_len: usize,
    width: u32,
    height: u32,
    options_json: *const c_char,
) -> *mut c_char {
    catch_unwind(AssertUnwindSafe(|| {
        if handle.is_null() || rgba_ptr.is_null() || width == 0 || height == 0 {
            return into_c_string(err_envelope("Invalid RGBA buffer or dimensions"));
        }
        let Some(len) = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
        else {
            return into_c_string(err_envelope("RGBA dimensions overflow"));
        };
        if rgba_len < len {
            return into_c_string(err_envelope("RGBA buffer length smaller than width * height * 4"));
        }
        let h = unsafe { &*handle };
        let opts_str = cstr_to_string(options_json);

        #[derive(Deserialize, Default)]
        #[serde(rename_all = "camelCase", default)]
        struct SaveOpts {
            capture_id: Option<String>,
            title: Option<String>,
            copy_to_clipboard: bool,
            save_as_new: bool,
            clipboard_only: bool,
        }

        let opts: SaveOpts = serde_json::from_str(&opts_str).unwrap_or_default();
        let bytes = unsafe { std::slice::from_raw_parts(rgba_ptr, len) }.to_vec();
        let Some(rgba) = image::RgbaImage::from_raw(width, height, bytes) else {
            return into_c_string(err_envelope("RGBA image buffer length mismatch"));
        };

        match save_annotated_rgba_inner(
            &h.state,
            &h.sink,
            rgba,
            opts.capture_id,
            opts.title,
            opts.copy_to_clipboard,
            opts.save_as_new,
            opts.clipboard_only,
        ) {
            Ok(rec) => into_c_string(ok_envelope(&rec)),
            Err(err) => into_c_string(err_envelope(&err)),
        }
    }))
    .unwrap_or_else(|_| into_c_string(err_envelope("Internal panic in mincapture_save_annotated_rgba")))
}

#[allow(clippy::too_many_arguments)]
fn save_annotated_rgba_inner(
    state: &Arc<CoreState>,
    sink: &EventSink,
    rgba: image::RgbaImage,
    capture_id: Option<String>,
    title: Option<String>,
    copy_to_clipboard: bool,
    save_as_new: bool,
    clipboard_only: bool,
) -> Result<Option<CaptureRecord>, String> {
    if copy_to_clipboard || clipboard_only {
        clipboard::copy_rgba_to_clipboard(
            rgba.width() as usize,
            rgba.height() as usize,
            rgba.as_raw(),
        )?;
    }
    if clipboard_only {
        return Ok(None);
    }

    let settings = state.settings.read().map_err(|e| e.to_string())?.clone();
    let save_dir = state.current_save_dir();

    if !save_as_new {
        if let Some(cid) = capture_id {
            let existing = {
                let db = state.db.lock().map_err(|e| e.to_string())?;
                db.get_capture(&cid).map_err(|e| e.to_string())?
            };
            if let Some(mut rec) = existing {
                let target_path = PathBuf::from(&rec.file_path);
                let target_thumb = rec.thumb_path.clone().map(PathBuf::from);
                let target_ext = target_path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|s| s.to_ascii_lowercase())
                    .filter(|s| matches!(s.as_str(), "png" | "jpg" | "jpeg" | "webp"))
                    .unwrap_or_else(|| "png".to_string());
                let w = rgba.width();
                let h = rgba.height();
                let new_size = persist_capture_files_atomic(
                    &rgba,
                    &target_path,
                    target_thumb.as_deref(),
                    &target_ext,
                )?;
                rec.width = w;
                rec.height = h;
                rec.file_size_bytes = new_size;
                {
                    let db = state.db.lock().map_err(|e| e.to_string())?;
                    db.update_dimensions_and_size(&cid, w, h, new_size)
                        .map_err(|e| e.to_string())?;
                }
                spawn_bg_ocr(state.clone(), sink.clone(), rec.id.clone(), rec.file_path.clone());
                emit_event(sink, "mincapture://library-updated", &rec.id);
                return Ok(Some(rec));
            }
        }
    }

    let mut record = save_rgba_as_capture(
        &rgba,
        &save_dir,
        &state.thumbs_dir,
        &settings.file_name_template,
        &settings.image_format,
        "screenshot",
        Some("MinCapture Native Studio".to_string()),
    )?;
    if let Some(t) = title.filter(|s| !s.trim().is_empty()) {
        record.title = t;
    }
    {
        let db = state.db.lock().map_err(|e| e.to_string())?;
        db.insert_capture(&record).map_err(|e| e.to_string())?;
    }
    spawn_bg_ocr(
        state.clone(),
        sink.clone(),
        record.id.clone(),
        record.file_path.clone(),
    );
    emit_event(sink, "mincapture://library-updated", &record.id);
    Ok(Some(record))
}

/// Dispatches a JSON-RPC command into `mincapture-core`.
///
/// # Safety
/// `handle` must be a live handle from `mincapture_init`; `method` and `params_json` must be
/// null or valid NUL-terminated UTF-8 C strings.
#[no_mangle]
pub unsafe extern "C" fn mincapture_invoke(
    handle: *mut MinCaptureHandle,
    method: *const c_char,
    params_json: *const c_char,
) -> *mut c_char {
    catch_unwind(AssertUnwindSafe(|| {
        if handle.is_null() {
            return into_c_string(err_envelope("MinCapture core handle is null"));
        }
        let h = unsafe { &*handle };
        let method_name = cstr_to_string(method);
        let params_str = cstr_to_string(params_json);
        let params: Value = if params_str.trim().is_empty() {
            json!({})
        } else {
            match serde_json::from_str(&params_str) {
                Ok(v) => v,
                Err(e) => return into_c_string(err_envelope(&format!("Invalid JSON params: {e}"))),
            }
        };

        match dispatch_method(h, &method_name, params) {
            Ok(val) => into_c_string(ok_envelope(&val)),
            Err(err) => into_c_string(err_envelope(&err)),
        }
    }))
    .unwrap_or_else(|_| into_c_string(err_envelope("Internal panic in mincapture_invoke")))
}

fn dispatch_method(h: &MinCaptureHandle, method: &str, p: Value) -> Result<Value, String> {
    let state = &h.state;
    let sink = &h.sink;

    match method {
        // ── Settings & Diagnostics ──────────────────────────────────────────
        "get_app_version" => Ok(json!(env!("CARGO_PKG_VERSION"))),

        "get_settings" => {
            let s = state.settings.read().map_err(|e| e.to_string())?.clone();
            serde_json::to_value(s).map_err(|e| e.to_string())
        }

        "save_settings" => {
            let mut next: AppSettings = serde_json::from_value(p).map_err(|e| e.to_string())?;
            next.validate_and_clamp(&state.captures_dir)?;
            {
                let mut g = state.settings.write().map_err(|e| e.to_string())?;
                *g = next.clone();
                g.save(&state.settings_path())?;
            }
            emit_event(sink, "mincapture://settings-updated", &next);
            serde_json::to_value(next).map_err(|e| e.to_string())
        }

        "probe_hardware" => {
            let probe = probe_hardware();
            serde_json::to_value(probe).map_err(|e| e.to_string())
        }

        "inspect_system_components" => {
            let rep = collect_system_report(&state.data_dir, &state.models_dir);
            serde_json::to_value(rep).map_err(|e| e.to_string())
        }

        "download_ffmpeg_component" => {
            let data_dir = state.data_dir.clone();
            let models_dir = state.models_dir.clone();
            let sink_c = sink.clone();
            h.rt.block_on(download_and_install_ffmpeg(&sink_c, &data_dir))?;
            invalidate_probe_cache();
            let rep = collect_system_report(&data_dir, &models_dir);
            serde_json::to_value(rep).map_err(|e| e.to_string())
        }

        "import_local_ffmpeg" => {
            let source_path = p["sourcePath"]
                .as_str()
                .ok_or_else(|| "Missing sourcePath".to_string())?;
            import_ffmpeg_from_file(&state.data_dir, Path::new(source_path))?;
            invalidate_probe_cache();
            let rep = collect_system_report(&state.data_dir, &state.models_dir);
            serde_json::to_value(rep).map_err(|e| e.to_string())
        }

        // ── Library & Clipboard ─────────────────────────────────────────────
        "list_captures" => {
            let query: LibraryQuery = serde_json::from_value(p).unwrap_or(LibraryQuery {
                search: None,
                kind: None,
                favorites_only: None,
                limit: Some(100),
                offset: Some(0),
            });
            let db = state.db.lock().map_err(|e| e.to_string())?;
            let items = db.list_captures(&query).map_err(|e| e.to_string())?;
            serde_json::to_value(items).map_err(|e| e.to_string())
        }

        "get_capture" => {
            let id = p["id"].as_str().ok_or_else(|| "Missing id".to_string())?;
            let db = state.db.lock().map_err(|e| e.to_string())?;
            let item = db.get_capture(id).map_err(|e| e.to_string())?;
            serde_json::to_value(item).map_err(|e| e.to_string())
        }

        "update_capture_meta" => {
            let id = p["id"].as_str().ok_or_else(|| "Missing id".to_string())?;
            let title = p["title"].as_str();
            let tags = p["tags"].as_str();
            let is_favorite = p["isFavorite"].as_bool();
            {
                let db = state.db.lock().map_err(|e| e.to_string())?;
                db.update_meta(id, title, tags, is_favorite)
                    .map_err(|e| e.to_string())?;
            }
            emit_event(sink, "mincapture://library-updated", &id);
            Ok(json!(true))
        }

        "delete_capture" => {
            let id = p["id"].as_str().ok_or_else(|| "Missing id".to_string())?;
            let delete_file = p["deleteFile"].as_bool().unwrap_or(true);
            let existing = {
                let db = state.db.lock().map_err(|e| e.to_string())?;
                db.get_capture(id).map_err(|e| e.to_string())?
            };
            if delete_file {
                if let Some(ref rec) = existing {
                    let main_path = Path::new(&rec.file_path);
                    if main_path.exists() {
                        if let Err(err) = std::fs::remove_file(main_path) {
                            if err.kind() != std::io::ErrorKind::NotFound {
                                return Err(format!("Cannot delete file: {err}"));
                            }
                        }
                    }
                    if let Some(ref thumb) = rec.thumb_path {
                        let _ = std::fs::remove_file(Path::new(thumb));
                    }
                }
            }
            {
                let db = state.db.lock().map_err(|e| e.to_string())?;
                let _ = db.delete_capture(id).map_err(|e| e.to_string())?;
            }
            emit_event(sink, "mincapture://library-updated", &id);
            Ok(json!(true))
        }

        "get_library_stats" => {
            let db = state.db.lock().map_err(|e| e.to_string())?;
            let stats = db.stats().map_err(|e| e.to_string())?;
            serde_json::to_value(stats).map_err(|e| e.to_string())
        }

        "reveal_in_explorer" => {
            let path = p["path"]
                .as_str()
                .ok_or_else(|| "Missing path".to_string())?;
            let safe = validate_managed_path(state, path)?;
            #[cfg(target_os = "windows")]
            {
                let clean = strip_verbatim_prefix(&safe);
                if safe.is_dir() {
                    std::process::Command::new("explorer")
                        .arg(&clean)
                        .spawn()
                        .map_err(|e| e.to_string())?;
                } else {
                    std::process::Command::new("explorer")
                        .args(["/select,", &clean])
                        .spawn()
                        .map_err(|e| e.to_string())?;
                }
            }
            Ok(json!(true))
        }

        "copy_text" => {
            let text = p["text"].as_str().unwrap_or_default();
            clipboard::copy_text_to_clipboard(text)?;
            Ok(json!(true))
        }

        "copy_image_file" => {
            let path = p["path"]
                .as_str()
                .ok_or_else(|| "Missing path".to_string())?;
            let safe = validate_managed_path(state, path)?;
            clipboard::copy_image_file_to_clipboard(&safe.to_string_lossy())?;
            Ok(json!(true))
        }

        // ── Screen Capture & Overlay Session ────────────────────────────────
        "list_monitors" => {
            let list = list_monitors_info()?;
            serde_json::to_value(list).map_err(|e| e.to_string())
        }

        "start_capture_session" => {
            let mode = p["mode"].as_str().unwrap_or("region");
            let session = capture_virtual_desktop(mode)?;
            let payload = CaptureSessionPayload {
                session_id: session.id.clone(),
                mode: session.mode.clone(),
                virtual_x: session.virtual_x,
                virtual_y: session.virtual_y,
                width: session.width,
                height: session.height,
                monitors: session.monitors.clone(),
                windows: session.windows.clone(),
            };
            {
                let mut sessions = state.sessions.write().map_err(|e| e.to_string())?;
                sessions.clear();
                sessions.insert(session.id.clone(), session);
            }
            {
                let mut active = state.active_session_id.write().map_err(|e| e.to_string())?;
                *active = Some(payload.session_id.clone());
            }
            serde_json::to_value(payload).map_err(|e| e.to_string())
        }

        "get_active_session" => {
            let active_id = state
                .active_session_id
                .read()
                .map_err(|e| e.to_string())?
                .clone();
            let Some(sid) = active_id else {
                return Ok(Value::Null);
            };
            let sessions = state.sessions.read().map_err(|e| e.to_string())?;
            let Some(sess) = sessions.get(&sid) else {
                return Ok(Value::Null);
            };
            let payload = CaptureSessionPayload {
                session_id: sess.id.clone(),
                mode: sess.mode.clone(),
                virtual_x: sess.virtual_x,
                virtual_y: sess.virtual_y,
                width: sess.width,
                height: sess.height,
                monitors: sess.monitors.clone(),
                windows: sess.windows.clone(),
            };
            serde_json::to_value(payload).map_err(|e| e.to_string())
        }

        "discard_capture_session" => {
            let sid = p["sessionId"].as_str().unwrap_or_default();
            if let Ok(mut sessions) = state.sessions.write() {
                if sid.is_empty() {
                    sessions.clear();
                } else {
                    sessions.remove(sid);
                }
            }
            if let Ok(mut active) = state.active_session_id.write() {
                *active = None;
            }
            Ok(json!(true))
        }

        "capture_fullscreen_now" => {
            let monitor_id = p["monitorId"].as_u64().map(|v| v as u32);
            let capture_all = p["captureAll"].as_bool().unwrap_or(false);
            let (img, source_label) = capture_monitor_target(monitor_id, capture_all)?;
            let settings = state.settings.read().map_err(|e| e.to_string())?.clone();
            let save_dir = state.current_save_dir();
            if settings.auto_copy_screenshot {
                let _ = clipboard::copy_rgba_to_clipboard(
                    img.width() as usize,
                    img.height() as usize,
                    img.as_raw(),
                );
            }
            let record = save_rgba_as_capture(
                &img,
                &save_dir,
                &state.thumbs_dir,
                &settings.file_name_template,
                &settings.image_format,
                "screenshot",
                Some(source_label),
            )?;
            {
                let db = state.db.lock().map_err(|e| e.to_string())?;
                db.insert_capture(&record).map_err(|e| e.to_string())?;
            }
            spawn_bg_ocr(
                state.clone(),
                sink.clone(),
                record.id.clone(),
                record.file_path.clone(),
            );
            emit_event(sink, "mincapture://library-updated", &record.id);
            serde_json::to_value(record).map_err(|e| e.to_string())
        }

        "commit_region_capture" => {
            let session_id = p["sessionId"]
                .as_str()
                .ok_or_else(|| "Missing sessionId".to_string())?;
            let x = p["x"].as_i64().unwrap_or(0) as i32;
            let y = p["y"].as_i64().unwrap_or(0) as i32;
            let width = p["width"].as_u64().unwrap_or(1) as u32;
            let height = p["height"].as_u64().unwrap_or(1) as u32;
            let action = p["action"].as_str().unwrap_or("save");
            let source_app = p["sourceApp"].as_str().map(|s| s.to_string());

            let (rgba_arc, sw, sh) = {
                let sessions = state.sessions.read().map_err(|e| e.to_string())?;
                let sess = sessions
                    .get(session_id)
                    .ok_or_else(|| "Capture session expired".to_string())?;
                (sess.rgba.clone(), sess.width, sess.height)
            };
            let settings = state.settings.read().map_err(|e| e.to_string())?.clone();
            let cropped = crop_rgba_buffer(&rgba_arc, sw, sh, x, y, width, height)?;
            if action == "copy" || settings.auto_copy_screenshot {
                let _ = clipboard::copy_rgba_to_clipboard(
                    cropped.width() as usize,
                    cropped.height() as usize,
                    cropped.as_raw(),
                );
            }
            let record = save_rgba_as_capture(
                &cropped,
                &state.current_save_dir(),
                &state.thumbs_dir,
                &settings.file_name_template,
                &settings.image_format,
                "screenshot",
                source_app,
            )?;
            {
                let db = state.db.lock().map_err(|e| e.to_string())?;
                db.insert_capture(&record).map_err(|e| e.to_string())?;
            }
            if let Ok(mut sessions) = state.sessions.write() {
                sessions.remove(session_id);
            }
            if let Ok(mut active) = state.active_session_id.write() {
                *active = None;
            }
            spawn_bg_ocr(
                state.clone(),
                sink.clone(),
                record.id.clone(),
                record.file_path.clone(),
            );
            emit_event(sink, "mincapture://library-updated", &record.id);
            serde_json::to_value(record).map_err(|e| e.to_string())
        }

        "save_annotated_image" => {
            let base64_png = p["base64Png"]
                .as_str()
                .ok_or_else(|| "Missing base64Png".to_string())?;
            let raw_b64 = base64_png
                .strip_prefix("data:image/png;base64,")
                .or_else(|| base64_png.split_once(',').map(|(_, rest)| rest))
                .unwrap_or(base64_png);
            let bytes = BASE64
                .decode(raw_b64)
                .map_err(|e| format!("Invalid base64 image: {e}"))?;
            let rgba = image::load_from_memory(&bytes)
                .map_err(|e| e.to_string())?
                .to_rgba8();
            let rec = save_annotated_rgba_inner(
                state,
                sink,
                rgba,
                p["captureId"].as_str().map(|s| s.to_string()),
                p["title"].as_str().map(|s| s.to_string()),
                p["copyToClipboard"].as_bool().unwrap_or(false),
                p["saveAsNew"].as_bool().unwrap_or(false),
                p["clipboardOnly"].as_bool().unwrap_or(false),
            )?;
            serde_json::to_value(rec).map_err(|e| e.to_string())
        }

        "sample_session_pixel" => {
            let session_id = p["sessionId"]
                .as_str()
                .ok_or_else(|| "Missing sessionId".to_string())?;
            let x = p["x"].as_u64().unwrap_or(0) as u32;
            let y = p["y"].as_u64().unwrap_or(0) as u32;
            let sessions = state.sessions.read().map_err(|e| e.to_string())?;
            let sess = sessions
                .get(session_id)
                .ok_or_else(|| "Capture session expired".to_string())?;
            let px = sample_pixel_rgba(&sess.rgba, sess.width, sess.height, x, y)?;
            serde_json::to_value(px).map_err(|e| e.to_string())
        }

        "scan_qr_in_session" => {
            let session_id = p["sessionId"]
                .as_str()
                .ok_or_else(|| "Missing sessionId".to_string())?;
            let x = p["x"].as_i64().unwrap_or(0) as i32;
            let y = p["y"].as_i64().unwrap_or(0) as i32;
            let width = p["width"].as_u64().unwrap_or(1) as u32;
            let height = p["height"].as_u64().unwrap_or(1) as u32;
            let cropped = {
                let sessions = state.sessions.read().map_err(|e| e.to_string())?;
                let sess = sessions
                    .get(session_id)
                    .ok_or_else(|| "Capture session expired".to_string())?;
                crop_rgba_buffer(&sess.rgba, sess.width, sess.height, x, y, width, height)?
            };
            let decoded = decode_qr_from_rgba(&cropped);
            serde_json::to_value(decoded).map_err(|e| e.to_string())
        }

        "run_scrolling_capture" => {
            let x = p["x"].as_i64().unwrap_or(0) as i32;
            let y = p["y"].as_i64().unwrap_or(0) as i32;
            let width = p["width"].as_u64().unwrap_or(400) as u32;
            let height = p["height"].as_u64().unwrap_or(400) as u32;
            let max_frames = p["maxFrames"].as_u64().unwrap_or(18).clamp(2, 60) as usize;
            let delay_ms = p["stepDelayMs"].as_u64().unwrap_or(260).clamp(120, 1500);
            let stitched =
                capture_scrolling_region(Some(sink), x, y, width, height, max_frames, delay_ms)?;
            let settings = state.settings.read().map_err(|e| e.to_string())?.clone();
            if settings.auto_copy_screenshot {
                let _ = clipboard::copy_rgba_to_clipboard(
                    stitched.width() as usize,
                    stitched.height() as usize,
                    stitched.as_raw(),
                );
            }
            let record = save_rgba_as_capture(
                &stitched,
                &state.current_save_dir(),
                &state.thumbs_dir,
                &settings.file_name_template,
                &settings.image_format,
                "scroll",
                Some("Scrolling Capture".to_string()),
            )?;
            {
                let db = state.db.lock().map_err(|e| e.to_string())?;
                db.insert_capture(&record).map_err(|e| e.to_string())?;
            }
            spawn_bg_ocr(
                state.clone(),
                sink.clone(),
                record.id.clone(),
                record.file_path.clone(),
            );
            emit_event(sink, "mincapture://library-updated", &record.id);
            serde_json::to_value(record).map_err(|e| e.to_string())
        }

        // ── Local Offline OCR (PP-OCRv5 ONNX + WinRT Fallback) ──────────────
        "get_ocr_model_status" => {
            let st = inspect_model_status(&state.models_dir);
            serde_json::to_value(st).map_err(|e| e.to_string())
        }

        "download_ocr_models" => {
            if state
                .ocr_download_busy
                .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
            {
                return Err("OCR model download is already in progress".to_string());
            }
            let _guard = BusyFlagGuard(state.ocr_download_busy.clone());
            let st = h.rt.block_on(download_default_models(&state.models_dir))?;
            if let Ok(mut guard) = state.ocr.lock() {
                guard.invalidate();
            }
            serde_json::to_value(st).map_err(|e| e.to_string())
        }

        "import_local_ocr_models" => {
            let det = p["detPath"]
                .as_str()
                .ok_or_else(|| "Missing detPath".to_string())?;
            let rec = p["recPath"]
                .as_str()
                .ok_or_else(|| "Missing recPath".to_string())?;
            let dict = p["dictPath"]
                .as_str()
                .ok_or_else(|| "Missing dictPath".to_string())?;
            let st = import_local_models(
                &state.models_dir,
                Path::new(det),
                Path::new(rec),
                Path::new(dict),
            )?;
            if let Ok(mut guard) = state.ocr.lock() {
                guard.invalidate();
            }
            serde_json::to_value(st).map_err(|e| e.to_string())
        }

        "ocr_session_region" => {
            let session_id = p["sessionId"]
                .as_str()
                .ok_or_else(|| "Missing sessionId".to_string())?;
            let x = p["x"].as_i64().unwrap_or(0) as i32;
            let y = p["y"].as_i64().unwrap_or(0) as i32;
            let width = p["width"].as_u64().unwrap_or(1) as u32;
            let height = p["height"].as_u64().unwrap_or(1) as u32;
            let cropped = {
                let sessions = state.sessions.read().map_err(|e| e.to_string())?;
                let sess = sessions
                    .get(session_id)
                    .ok_or_else(|| "Capture session expired".to_string())?;
                crop_rgba_buffer(&sess.rgba, sess.width, sess.height, x, y, width, height)?
            };
            let settings = state.settings.read().map_err(|e| e.to_string())?.clone();
            let keep_indent = p["preserveCodeIndent"]
                .as_bool()
                .unwrap_or(settings.ocr.preserve_code_indent);
            let result = {
                let mut mgr = state.ocr.lock().map_err(|e| e.to_string())?;
                mgr.recognize_with_language(
                    &state.models_dir,
                    &cropped,
                    &settings.ocr.engine,
                    &settings.ocr.language,
                    keep_indent,
                )?
            };
            if settings.ocr.auto_copy && !result.full_text.trim().is_empty() {
                let _ = clipboard::copy_text_to_clipboard(&result.full_text);
            }
            serde_json::to_value(result).map_err(|e| e.to_string())
        }

        "ocr_capture_file" => {
            let capture_id = p["captureId"]
                .as_str()
                .ok_or_else(|| "Missing captureId".to_string())?;
            let record = {
                let db = state.db.lock().map_err(|e| e.to_string())?;
                db.get_capture(capture_id)
                    .map_err(|e| e.to_string())?
                    .ok_or_else(|| "Capture not found".to_string())?
            };
            let settings = state.settings.read().map_err(|e| e.to_string())?.clone();
            let keep_indent = p["preserveCodeIndent"]
                .as_bool()
                .unwrap_or(settings.ocr.preserve_code_indent);
            let rgba = image::open(&record.file_path)
                .map_err(|e| format!("Cannot open image for OCR: {e}"))?
                .to_rgba8();
            let result = {
                let mut mgr = state.ocr.lock().map_err(|e| e.to_string())?;
                mgr.recognize_with_language(
                    &state.models_dir,
                    &rgba,
                    &settings.ocr.engine,
                    &settings.ocr.language,
                    keep_indent,
                )?
            };
            let blocks_json = serde_json::to_string(&result.blocks).ok();
            {
                let db = state.db.lock().map_err(|e| e.to_string())?;
                db.update_ocr(capture_id, &result.full_text, blocks_json.as_deref())
                    .map_err(|e| e.to_string())?;
            }
            emit_event(
                sink,
                "mincapture://capture-ocr-updated",
                &json!({
                    "captureId": capture_id,
                    "ocrText": result.full_text,
                    "ocrBlocksJson": blocks_json,
                }),
            );
            serde_json::to_value(result).map_err(|e| e.to_string())
        }

        "ocr_image_path" => {
            let path = p["path"]
                .as_str()
                .ok_or_else(|| "Missing path".to_string())?;
            let safe = validate_managed_path(state, path)?;
            let settings = state.settings.read().map_err(|e| e.to_string())?.clone();
            let keep_indent = p["preserveCodeIndent"]
                .as_bool()
                .unwrap_or(settings.ocr.preserve_code_indent);
            let rgba = image::open(&safe)
                .map_err(|e| format!("Cannot open image for OCR: {e}"))?
                .to_rgba8();
            let result = {
                let mut mgr = state.ocr.lock().map_err(|e| e.to_string())?;
                mgr.recognize_with_language(
                    &state.models_dir,
                    &rgba,
                    &settings.ocr.engine,
                    &settings.ocr.language,
                    keep_indent,
                )?
            };
            if settings.ocr.auto_copy && !result.full_text.trim().is_empty() {
                let _ = clipboard::copy_text_to_clipboard(&result.full_text);
            }
            serde_json::to_value(result).map_err(|e| e.to_string())
        }

        // ── Native Ed25519 Auto-Updater ─────────────────────────────────────
        "check_for_updates" => {
            let ignore_skipped = p["ignoreSkipped"].as_bool().unwrap_or(false);
            let res = h
                .rt
                .block_on(check_for_native_updates(state, ignore_skipped))?;
            serde_json::to_value(res).map_err(|e| e.to_string())
        }

        "download_and_install_update" => {
            let installed = h
                .rt
                .block_on(download_and_install_native_update(state, sink))?;
            Ok(json!(installed))
        }

        "skip_update_version" => {
            let version = p["version"]
                .as_str()
                .map(|s| s.trim().trim_start_matches('v').to_string())
                .filter(|s| !s.is_empty());
            let updated = {
                let mut g = state.settings.write().map_err(|e| e.to_string())?;
                g.skipped_update_version = version;
                g.save(&state.settings_path())?;
                g.clone()
            };
            emit_event(sink, "mincapture://settings-updated", &updated);
            Ok(json!(true))
        }

        // ── Quick Screen Recorder & Video Export ────────────────────────────
        "get_recording_state" => {
            let rec = state.recorder.lock().map_err(|e| e.to_string())?;
            serde_json::to_value(rec.snapshot_state()).map_err(|e| e.to_string())
        }

        "start_recording" => {
            let x = p["x"].as_i64().unwrap_or(0) as i32;
            let y = p["y"].as_i64().unwrap_or(0) as i32;
            let width = p["width"].as_u64().unwrap_or(1920) as u32;
            let height = p["height"].as_u64().unwrap_or(1080) as u32;
            let settings = state.settings.read().map_err(|e| e.to_string())?.clone();
            let mut rec = state.recorder.lock().map_err(|e| e.to_string())?;
            let payload = rec.start(
                sink,
                x,
                y,
                width,
                height,
                &settings,
                &state.data_dir,
                state.current_save_dir(),
                state.thumbs_dir.clone(),
            )?;
            serde_json::to_value(payload).map_err(|e| e.to_string())
        }

        "pause_recording" => {
            let mut rec = state.recorder.lock().map_err(|e| e.to_string())?;
            let payload = rec.pause(sink)?;
            serde_json::to_value(payload).map_err(|e| e.to_string())
        }

        "resume_recording" => {
            let mut rec = state.recorder.lock().map_err(|e| e.to_string())?;
            let payload = rec.resume(sink)?;
            serde_json::to_value(payload).map_err(|e| e.to_string())
        }

        "stop_recording" => {
            if let Ok(mut hook) = state.input_hook.lock() {
                hook.stop();
            }
            let record = {
                let mut rec = state.recorder.lock().map_err(|e| e.to_string())?;
                rec.stop(sink)?
            };
            {
                let db = state.db.lock().map_err(|e| e.to_string())?;
                db.insert_capture(&record).map_err(|e| e.to_string())?;
            }
            emit_event(sink, "mincapture://library-updated", &record.id);
            serde_json::to_value(record).map_err(|e| e.to_string())
        }

        "set_recorder_mute" => {
            let mut rec = state.recorder.lock().map_err(|e| e.to_string())?;
            let payload = rec.set_mute(sink, p["micMuted"].as_bool(), p["systemMuted"].as_bool())?;
            serde_json::to_value(payload).map_err(|e| e.to_string())
        }

        "set_input_hook" => {
            let enabled = p["enabled"].as_bool().unwrap_or(false);
            let clicks = p["clicks"].as_bool().unwrap_or(enabled);
            let keys = p["keys"].as_bool().unwrap_or(enabled);
            let mut hook = state.input_hook.lock().map_err(|e| e.to_string())?;
            let active = hook.set_enabled_with_filters(sink, enabled, clicks, keys);
            Ok(json!(active))
        }

        "start_webcam_pip" => {
            let cams = list_webcams();
            let req_idx = p["deviceIndex"].as_u64().map(|v| v as u32);
            let cam = req_idx
                .and_then(|idx| cams.iter().find(|c| c.index == idx))
                .or_else(|| cams.first())
                .ok_or_else(|| "Không tìm thấy Webcam vật lý nào trên máy.".to_string())?;
            let slot = Arc::new(FrameSlot::default());
            let stop_flag = Arc::new(AtomicBool::new(false));
            {
                let mut pip = h.pip_webcam.lock().map_err(|e| e.to_string())?;
                if let Some((_, old_stop)) = pip.take() {
                    old_stop.store(true, Ordering::SeqCst);
                }
                *pip = Some((slot.clone(), stop_flag.clone()));
            }
            spawn_webcam_capture(cam.index, cam.name.clone(), slot, stop_flag);
            serde_json::to_value(cam).map_err(|e| e.to_string())
        }

        "stop_webcam_pip" => {
            if let Ok(mut pip) = h.pip_webcam.lock() {
                if let Some((_, old_stop)) = pip.take() {
                    old_stop.store(true, Ordering::SeqCst);
                }
            }
            Ok(json!(true))
        }

        "cancel_video_export" => {
            state.export_cancel.store(true, Ordering::SeqCst);
            Ok(json!(true))
        }

        "export_trimmed_video" => {
            let capture_id = p["captureId"]
                .as_str()
                .ok_or_else(|| "Missing captureId".to_string())?;
            let source = {
                let db = state.db.lock().map_err(|e| e.to_string())?;
                db.get_capture(capture_id)
                    .map_err(|e| e.to_string())?
                    .ok_or_else(|| "Source video not found".to_string())?
            };
            let settings = state.settings.read().map_err(|e| e.to_string())?.clone();
            let record = export_trimmed_media_with_id(
                sink,
                &state.export_cancel,
                capture_id,
                Path::new(&source.file_path),
                source.width,
                source.height,
                &state.current_save_dir(),
                &state.thumbs_dir,
                &settings.file_name_template,
                p["startSec"].as_f64().unwrap_or(0.0),
                p["endSec"].as_f64().unwrap_or(5.0),
                p["format"].as_str().unwrap_or("mp4"),
                p["gifFps"].as_u64().unwrap_or(15) as u32,
                p["gifWidth"].as_u64().unwrap_or(720) as u32,
            )?;
            {
                let db = state.db.lock().map_err(|e| e.to_string())?;
                db.insert_capture(&record).map_err(|e| e.to_string())?;
            }
            emit_event(sink, "mincapture://library-updated", &record.id);
            serde_json::to_value(record).map_err(|e| e.to_string())
        }

        // ── OBS-Class Broadcast Studio & Virtual Camera ─────────────────────
        "broadcast_get_project" => {
            let proj = state.broadcast.get_project()?;
            serde_json::to_value(proj).map_err(|e| e.to_string())
        }

        "broadcast_update_project" => {
            let proj: BroadcastProject = serde_json::from_value(p).map_err(|e| e.to_string())?;
            let updated = state.broadcast.update_project(proj)?;
            emit_event(sink, "mincapture://broadcast-project-updated", &updated);
            serde_json::to_value(updated).map_err(|e| e.to_string())
        }

        "broadcast_list_devices" => {
            let monitors = list_monitors_info().unwrap_or_default();
            let windows = enumerate_visible_windows();
            let webcams = list_webcams();
            let probe = probe_hardware();
            let inv = BroadcastDeviceInventory {
                monitors,
                windows,
                webcams,
                audio_outputs: probe.audio_output_devices,
                audio_inputs: probe.audio_input_devices,
                encoders: probe.encoders,
                recommended_encoder: probe.recommended_encoder,
            };
            serde_json::to_value(inv).map_err(|e| e.to_string())
        }

        "broadcast_get_status" => {
            let st: BroadcastRuntimeStatus = state.broadcast.snapshot_status(&state.current_save_dir());
            serde_json::to_value(st).map_err(|e| e.to_string())
        }

        "broadcast_start_preview" => {
            let st = state
                .broadcast
                .start_preview(sink.clone(), state.current_save_dir());
            serde_json::to_value(st).map_err(|e| e.to_string())
        }

        "broadcast_stop_preview" => {
            let st = state
                .broadcast
                .stop_preview_if_idle(&state.current_save_dir());
            serde_json::to_value(st).map_err(|e| e.to_string())
        }

        "broadcast_trigger_transition" => {
            let target = p["targetSceneId"].as_str().map(|s| s.to_string());
            let instant = p["instant"].as_bool().unwrap_or(false);
            let updated = state.broadcast.trigger_transition(target, instant);
            if let Some(ref u) = updated {
                emit_event(sink, "mincapture://broadcast-project-updated", u);
            }
            serde_json::to_value(updated).map_err(|e| e.to_string())
        }

        "broadcast_set_tbar" => {
            let progress = p["progress"].as_f64().unwrap_or(0.0) as f32;
            state.broadcast.set_tbar(progress);
            Ok(json!(true))
        }

        "broadcast_start_record" => {
            let st = state
                .broadcast
                .start_record(sink.clone(), state.current_save_dir())?;
            serde_json::to_value(st).map_err(|e| e.to_string())
        }

        "broadcast_pause_record" => {
            let st = state.broadcast.pause_record(&state.current_save_dir())?;
            serde_json::to_value(st).map_err(|e| e.to_string())
        }

        "broadcast_resume_record" => {
            let st = state.broadcast.resume_record(&state.current_save_dir())?;
            serde_json::to_value(st).map_err(|e| e.to_string())
        }

        "broadcast_stop_record" => {
            let template = state
                .settings
                .read()
                .map(|s| s.file_name_template.clone())
                .unwrap_or_else(|_| "MinCapture_{YYYY}-{MM}-{DD}_{HH}-{mm}-{ss}".to_string());
            let rec = state
                .broadcast
                .stop_record(&state.current_save_dir(), &state.thumbs_dir, &template)?;
            {
                let db = state.db.lock().map_err(|e| e.to_string())?;
                db.insert_capture(&rec).map_err(|e| e.to_string())?;
            }
            emit_event(sink, "mincapture://library-updated", &rec.id);
            serde_json::to_value(rec).map_err(|e| e.to_string())
        }

        "broadcast_start_replay" => {
            let st = state
                .broadcast
                .start_replay(sink.clone(), state.current_save_dir())?;
            serde_json::to_value(st).map_err(|e| e.to_string())
        }

        "broadcast_save_replay" => {
            let template = state
                .settings
                .read()
                .map(|s| s.file_name_template.clone())
                .unwrap_or_else(|_| "MinCapture_Replay_{YYYY}-{MM}-{DD}_{HH}-{mm}-{ss}".to_string());
            let rec = state
                .broadcast
                .save_replay(&state.current_save_dir(), &state.thumbs_dir, &template)?;
            {
                let db = state.db.lock().map_err(|e| e.to_string())?;
                db.insert_capture(&rec).map_err(|e| e.to_string())?;
            }
            emit_event(sink, "mincapture://library-updated", &rec.id);
            serde_json::to_value(rec).map_err(|e| e.to_string())
        }

        "broadcast_stop_replay" => {
            let st = state.broadcast.stop_replay(&state.current_save_dir());
            serde_json::to_value(st).map_err(|e| e.to_string())
        }

        "broadcast_start_stream" => {
            let st = state
                .broadcast
                .start_stream(sink.clone(), state.current_save_dir())?;
            serde_json::to_value(st).map_err(|e| e.to_string())
        }

        "broadcast_stop_stream" => {
            let st = state.broadcast.stop_stream(&state.current_save_dir());
            serde_json::to_value(st).map_err(|e| e.to_string())
        }

        "broadcast_vcam_driver_status" => {
            let st = inspect_driver_status(&state.data_dir);
            serde_json::to_value(st).map_err(|e| e.to_string())
        }

        "broadcast_register_vcam" => {
            let st = register_driver(&state.data_dir)?;
            serde_json::to_value(st).map_err(|e| e.to_string())
        }

        "broadcast_unregister_vcam" => {
            let st = unregister_driver(&state.data_dir)?;
            serde_json::to_value(st).map_err(|e| e.to_string())
        }

        "broadcast_start_virtual_cam" => {
            let driver = inspect_driver_status(&state.data_dir);
            if !driver.registered {
                return Err(
                    "MinCapture Virtual Camera chưa được đăng ký với Windows. Vui lòng nhấn Đăng ký Virtual Camera trước."
                        .to_string(),
                );
            }
            let st = state
                .broadcast
                .start_virtual_cam(sink.clone(), state.current_save_dir())?;
            serde_json::to_value(st).map_err(|e| e.to_string())
        }

        "broadcast_stop_virtual_cam" => {
            let st = state.broadcast.stop_virtual_cam(&state.current_save_dir());
            serde_json::to_value(st).map_err(|e| e.to_string())
        }

        _ => Err(format!("Unknown MinCapture FFI method: {method}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ffi_null_handles_and_undersized_buffers_fail_safely() {
        unsafe {
            // Null handle invoke returns JSON error envelope cleanly
            let res_ptr = mincapture_invoke(std::ptr::null_mut(), std::ptr::null(), std::ptr::null());
            assert!(!res_ptr.is_null());
            let s = cstr_to_string(res_ptr);
            assert!(s.contains("\"ok\":false"));
            mincapture_free_string(res_ptr);

            // Null handles on frame copy functions return -2
            assert_eq!(
                mincapture_broadcast_copy_frame(
                    std::ptr::null_mut(),
                    0,
                    0,
                    std::ptr::null_mut(),
                    0,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut()
                ),
                -2
            );
            assert_eq!(
                mincapture_webcam_copy_frame(
                    std::ptr::null_mut(),
                    0,
                    std::ptr::null_mut(),
                    0,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut()
                ),
                -2
            );
            assert_eq!(
                mincapture_session_copy_rgba(
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    std::ptr::null_mut(),
                    0,
                    std::ptr::null_mut(),
                    std::ptr::null_mut()
                ),
                -2
            );

            // Undersized RGBA buffer rejected cleanly before slice creation
            let small = [0u8; 4];
            let err_ptr = mincapture_save_annotated_rgba(
                std::ptr::null_mut(),
                small.as_ptr(),
                small.len(),
                100,
                100,
                std::ptr::null(),
            );
            assert!(cstr_to_string(err_ptr).contains("\"ok\":false"));
            mincapture_free_string(err_ptr);
        }
    }

    #[test]
    fn into_c_string_sanitizes_interior_nul_bytes() {
        let ptr = into_c_string("hello\0world".to_string());
        assert_eq!(cstr_to_string(ptr), "helloworld");
        unsafe { mincapture_free_string(ptr) };
    }

    #[test]
    fn strip_verbatim_prefix_handles_drive_and_unc_paths() {
        assert_eq!(
            strip_verbatim_prefix(Path::new(r"\\?\C:\Users\demo\pic.png")),
            r"C:\Users\demo\pic.png"
        );
        assert_eq!(
            strip_verbatim_prefix(Path::new(r"\\?\UNC\server\share\cap.png")),
            r"\\server\share\cap.png"
        );
        assert_eq!(
            strip_verbatim_prefix(Path::new(r"D:\Captures\a.png")),
            r"D:\Captures\a.png"
        );
    }
}
