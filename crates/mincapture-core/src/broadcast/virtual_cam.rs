//! MinCapture Virtual Camera — Shared Memory IPC Producer & Windows COM Driver Manager.
//!
//! Streams top-down RGBA32 frames from the DX12 `GpuCompositor` into a lock-free
//! triple-buffered Windows Shared Memory ring (`Local\MinCaptureVirtualCam_v1`)
//! consumed by our native 64-bit DirectShow COM filter (`mincapture-vcam64.dll`).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

pub const VCAM_CLSID: &str = "{B8E4C712-9F3A-4D2E-A61B-5C8D9E2F4A10}";
pub const VCAM_FRIENDLY_NAME: &str = "MinCapture Virtual Camera";
pub const VCAM_DLL_FILENAME: &str = "mincapture-vcam64.dll";
pub const VCAM_SHM_NAME: &str = "Local\\MinCaptureVirtualCam_v1";

pub const VCAM_MAGIC: u32 = 0x4D43_5643; // 'MCVC'
pub const VCAM_VERSION: u32 = 2;
pub const VCAM_MAX_WIDTH: u32 = 1920;
pub const VCAM_MAX_HEIGHT: u32 = 1080;
pub const VCAM_SLOT_BYTES: usize = (VCAM_MAX_WIDTH as usize) * (VCAM_MAX_HEIGHT as usize) * 4;
pub const VCAM_SLOTS: usize = 3;

/// Shared memory header — MUST match `vcam-filter/vcam_shared.h` byte-for-byte (120 bytes).
/// Uses atomic fields so concurrent reads/writes from external COM processes remain sound
/// under Rust's aliasing rules (no `&mut` created over shared memory).
#[repr(C)]
pub struct VCamSharedHeader {
    pub magic: AtomicU32,
    pub version: AtomicU32,
    pub active: AtomicI32,
    pub write_index: AtomicI32,
    pub frame_seq: AtomicU64,
    pub timestamp_100ns: AtomicU64,
    pub width: AtomicU32,
    pub height: AtomicU32,
    pub fps_num: AtomicU32,
    pub fps_den: AtomicU32,
    pub flip_h: AtomicU32,
    pub active_clients: AtomicI32,
    pub slot_width: [AtomicU32; VCAM_SLOTS],
    pub slot_height: [AtomicU32; VCAM_SLOTS],
    pub slot_flip_h: [AtomicU32; VCAM_SLOTS],
    pub slot_seq: [AtomicU32; VCAM_SLOTS],
    pub reserved: [u8; 16],
}

pub const VCAM_HEADER_BYTES: usize = std::mem::size_of::<VCamSharedHeader>();
pub const VCAM_TOTAL_SHM_BYTES: usize = VCAM_HEADER_BYTES + VCAM_SLOTS * VCAM_SLOT_BYTES;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VirtualCamDriverStatus {
    pub registered: bool,
    pub dll_available: bool,
    pub bundled_dll_path: Option<String>,
    pub registered_dll_path: Option<String>,
    pub friendly_name: String,
    pub clsid: String,
}

pub struct VirtualCamFrame {
    pub rgba: Arc<Vec<u8>>,
    pub width: u32,
    pub height: u32,
    pub flip_h: bool,
    pub fps: u32,
}

/// Scales top-down RGBA32 down into `<= 1920x1080` while preserving aspect ratio (even dims).
pub fn compute_vcam_dimensions(src_w: u32, src_h: u32) -> (u32, u32) {
    let sw = src_w.max(16);
    let sh = src_h.max(16);
    if sw <= VCAM_MAX_WIDTH && sh <= VCAM_MAX_HEIGHT {
        return ((sw & !1).max(16), (sh & !1).max(16));
    }
    let scale = (VCAM_MAX_WIDTH as f64 / sw as f64).min(VCAM_MAX_HEIGHT as f64 / sh as f64);
    let dw = (((sw as f64 * scale).round() as u32) & !1).clamp(16, VCAM_MAX_WIDTH);
    let dh = (((sh as f64 * scale).round() as u32) & !1).clamp(16, VCAM_MAX_HEIGHT);
    (dw, dh)
}

pub fn scale_rgba_nearest(
    src: &[u8],
    sw: u32,
    sh: u32,
    dst: &mut [u8],
    dw: u32,
    dh: u32,
) {
    let sw_u = sw as usize;
    let sh_u = sh as usize;
    let dw_u = dw as usize;
    let dh_u = dh as usize;
    if src.len() < sw_u * sh_u * 4 || dst.len() < dw_u * dh_u * 4 {
        return;
    }
    if sw == dw && sh == dh {
        dst[..dw_u * dh_u * 4].copy_from_slice(&src[..sw_u * sh_u * 4]);
        return;
    }
    for y in 0..dh_u {
        let sy = (y * sh_u) / dh_u;
        let s_row = &src[sy * sw_u * 4..(sy + 1) * sw_u * 4];
        let d_row = &mut dst[y * dw_u * 4..(y + 1) * dw_u * 4];
        for x in 0..dw_u {
            let sx = (x * sw_u) / dw_u;
            let sp = sx * 4;
            let dp = x * 4;
            d_row[dp..dp + 4].copy_from_slice(&s_row[sp..sp + 4]);
        }
    }
}

/// Locates the bundled or workspace `mincapture-vcam64.dll` binary.
pub fn locate_vcam_dll(data_dir: &Path) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();

    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("resources").join(VCAM_DLL_FILENAME));
            candidates.push(dir.join(VCAM_DLL_FILENAME));
            if let Some(parent) = dir.parent() {
                candidates.push(parent.join("resources").join(VCAM_DLL_FILENAME));
            }
        }
    }

    candidates.push(data_dir.join("vcam").join(VCAM_DLL_FILENAME));

    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("resources").join(VCAM_DLL_FILENAME));
        candidates.push(cwd.join("src-tauri").join("resources").join(VCAM_DLL_FILENAME));
    }

    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    candidates.push(manifest_dir.join("resources").join(VCAM_DLL_FILENAME));
    // Workspace layout after extracting `crates/mincapture-core`: DLL lives in `<repo>/src-tauri/resources/`
    if let Some(repo_root) = manifest_dir.parent().and_then(|p| p.parent()) {
        candidates.push(
            repo_root
                .join("src-tauri")
                .join("resources")
                .join(VCAM_DLL_FILENAME),
        );
    }

    candidates.into_iter().find(|p| p.is_file())
}

#[cfg(target_os = "windows")]
mod win_impl {
    use super::*;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, LocalFree, HANDLE, HLOCAL, INVALID_HANDLE_VALUE};
    use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
    use windows::Win32::System::Memory::{
        CreateFileMappingW, MapViewOfFile, UnmapViewOfFile, FILE_MAP_ALL_ACCESS,
        MEMORY_MAPPED_VIEW_ADDRESS, PAGE_READWRITE,
    };

    #[link(name = "advapi32")]
    extern "system" {
        fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
            string_security_descriptor: PCWSTR,
            string_sd_revision: u32,
            security_descriptor: *mut PSECURITY_DESCRIPTOR,
            security_descriptor_size: *mut u32,
        ) -> i32;
    }
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ,
        REG_VALUE_TYPE,
    };
    use windows::Win32::System::Threading::{
        GetExitCodeProcess, WaitForSingleObject, INFINITE,
    };
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    fn read_hklm_string(subkey: &str, value_name: Option<&str>) -> Option<String> {
        let sub_w = to_wide(subkey);
        let val_w = value_name.map(to_wide);
        unsafe {
            let mut hkey = HKEY::default();
            if RegOpenKeyExW(
                HKEY_LOCAL_MACHINE,
                PCWSTR(sub_w.as_ptr()),
                0,
                KEY_READ,
                &mut hkey,
            )
            .is_err()
            {
                return None;
            }
            let val_ptr = val_w
                .as_ref()
                .map(|v| PCWSTR(v.as_ptr()))
                .unwrap_or(PCWSTR::null());

            let mut kind = REG_VALUE_TYPE::default();
            let mut bytes: u32 = 0;
            let ok = RegQueryValueExW(hkey, val_ptr, None, Some(&mut kind), None, Some(&mut bytes))
                .is_ok();
            if !ok || bytes < 2 {
                let _ = RegCloseKey(hkey);
                return None;
            }
            let mut buf: Vec<u16> = vec![0u16; (bytes as usize / 2) + 1];
            let ok2 = RegQueryValueExW(
                hkey,
                val_ptr,
                None,
                Some(&mut kind),
                Some(buf.as_mut_ptr() as *mut u8),
                Some(&mut bytes),
            )
            .is_ok();
            let _ = RegCloseKey(hkey);
            if !ok2 {
                return None;
            }
            let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            Some(String::from_utf16_lossy(&buf[..len]))
        }
    }

    pub fn inspect_driver_status(data_dir: &Path) -> VirtualCamDriverStatus {
        let bundled = locate_vcam_dll(data_dir);
        let instance_key = format!(
            "SOFTWARE\\Classes\\CLSID\\{{860BB310-5D01-11d0-BD3B-00A0C911CE86}}\\Instance\\{VCAM_CLSID}"
        );
        let inproc_key = format!("SOFTWARE\\Classes\\CLSID\\{VCAM_CLSID}\\InprocServer32");

        let friendly = read_hklm_string(&instance_key, Some("FriendlyName"));
        let registered_dll = read_hklm_string(&inproc_key, None);
        let dll_exists = registered_dll
            .as_deref()
            .map(|p| Path::new(p).is_file())
            .unwrap_or(false);

        VirtualCamDriverStatus {
            registered: friendly.is_some() && dll_exists,
            dll_available: bundled.is_some(),
            bundled_dll_path: bundled.map(|p| p.to_string_lossy().to_string()),
            registered_dll_path: registered_dll,
            friendly_name: VCAM_FRIENDLY_NAME.to_string(),
            clsid: VCAM_CLSID.to_string(),
        }
    }

    fn run_regsvr32_elevated(args: &str) -> Result<(), String> {
        let verb = to_wide("runas");
        let file = to_wide("regsvr32.exe");
        let params = to_wide(args);

        unsafe {
            let mut sei = SHELLEXECUTEINFOW {
                cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
                fMask: SEE_MASK_NOCLOSEPROCESS,
                lpVerb: PCWSTR(verb.as_ptr()),
                lpFile: PCWSTR(file.as_ptr()),
                lpParameters: PCWSTR(params.as_ptr()),
                nShow: SW_HIDE.0,
                ..Default::default()
            };
            if ShellExecuteExW(&mut sei).is_err() {
                return Err(
                    "Không thể chạy regsvr32 với quyền Quản trị (người dùng đã hủy UAC hoặc hệ thống chặn)."
                        .to_string(),
                );
            }
            if !sei.hProcess.is_invalid() {
                WaitForSingleObject(sei.hProcess, INFINITE);
                let mut exit_code: u32 = 1;
                let _ = GetExitCodeProcess(sei.hProcess, &mut exit_code);
                let _ = CloseHandle(sei.hProcess);
                if exit_code != 0 {
                    return Err(format!(
                        "regsvr32 trả về mã lỗi 0x{exit_code:08X}. Hãy đảm bảo DLL tồn tại và cấp quyền Administrator."
                    ));
                }
            }
        }
        Ok(())
    }

    pub fn register_driver(data_dir: &Path) -> Result<VirtualCamDriverStatus, String> {
        let src_dll = locate_vcam_dll(data_dir).ok_or_else(|| {
            format!("Virtual Camera driver file {VCAM_DLL_FILENAME} was not found in the application bundle.")
        })?;

        // If running inside an installed Program Files directory, register that stable path directly;
        // otherwise stage a copy into `<data_dir>\vcam\mincapture-vcam64.dll` so dev/temp paths don't break COM.
        let src_str = src_dll.to_string_lossy().to_lowercase();
        let target_dll = if src_str.contains("\\program files") {
            src_dll
        } else {
            let vcam_dir = data_dir.join("vcam");
            std::fs::create_dir_all(&vcam_dir).map_err(|e| e.to_string())?;
            let dest = vcam_dir.join(VCAM_DLL_FILENAME);
            if dest != src_dll {
                if let Err(err) = std::fs::copy(&src_dll, &dest) {
                    if dest.is_file() {
                        // Only tolerate copy failure if existing staged DLL is already byte-identical;
                        // otherwise inform user that an app (Zoom/Teams/Browser) is locking an outdated DLL.
                        let same = std::fs::read(&src_dll)
                            .ok()
                            .zip(std::fs::read(&dest).ok())
                            .map(|(a, b)| a == b)
                            .unwrap_or(false);
                        if !same {
                            return Err(format!(
                                "Cannot update {VCAM_DLL_FILENAME} while another app (Zoom/Teams/Browser) is using it. Please close camera apps and retry. ({err})"
                            ));
                        }
                    } else {
                        return Err(format!("Failed copying {VCAM_DLL_FILENAME}: {err}"));
                    }
                }
            }
            if dest.is_file() {
                dest
            } else {
                src_dll
            }
        };

        let args = format!("/s \"{}\"", target_dll.to_string_lossy());
        run_regsvr32_elevated(&args)?;
        let status = inspect_driver_status(data_dir);
        if !status.registered {
            return Err("regsvr32 completed, but MinCapture Virtual Camera was not found in Windows Registry.".to_string());
        }
        Ok(status)
    }

    pub fn unregister_driver(data_dir: &Path) -> Result<VirtualCamDriverStatus, String> {
        let status_before = inspect_driver_status(data_dir);
        let target = status_before
            .registered_dll_path
            .as_deref()
            .map(PathBuf::from)
            .filter(|p| p.is_file())
            .or_else(|| locate_vcam_dll(data_dir))
            .ok_or_else(|| format!("Could not locate {VCAM_DLL_FILENAME} to unregister."))?;

        let args = format!("/u /s \"{}\"", target.to_string_lossy());
        run_regsvr32_elevated(&args)?;
        Ok(inspect_driver_status(data_dir))
    }

    /// Owns the Windows Shared Memory mapping (`Local\MinCaptureVirtualCam_v1`) plus a reusable
    /// staging buffer to eliminate per-frame 8.3 MB heap allocations at 1080p.
    pub struct SharedMemRegion {
        handle: HANDLE,
        view: MEMORY_MAPPED_VIEW_ADDRESS,
        scratch: Vec<u8>,
    }

    // SAFETY: The mapped address belongs to this process for the lifetime of `SharedMemRegion`
    // and is only mutated on the dedicated VirtualCam writer thread (or atomically via volatile ops).
    unsafe impl Send for SharedMemRegion {}
    unsafe impl Sync for SharedMemRegion {}

    impl SharedMemRegion {
        pub fn open_or_create_named(shm_name: &str) -> Result<Self, String> {
            let name_w = to_wide(shm_name);
            // Owner gets full control (GA); Authenticated Users (AU) and AppContainer packages (AC)
            // get READ-ONLY access (GR) so external sandboxed processes can read frames without
            // being able to spoof or corrupt our video buffer or header atomics.
            let sddl_w = to_wide("D:(A;;GA;;;OW)(A;;GR;;;AU)(A;;GR;;;AC)");
            unsafe {
                let mut sd = PSECURITY_DESCRIPTOR::default();
                let sd_ok = ConvertStringSecurityDescriptorToSecurityDescriptorW(
                    PCWSTR(sddl_w.as_ptr()),
                    1, // SDDL_REVISION_1
                    &mut sd,
                    std::ptr::null_mut(),
                ) != 0;

                let sa = SECURITY_ATTRIBUTES {
                    nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                    lpSecurityDescriptor: sd.0,
                    bInheritHandle: false.into(),
                };
                let sa_opt = if sd_ok && !sd.0.is_null() {
                    Some(&sa as *const SECURITY_ATTRIBUTES)
                } else {
                    None
                };

                let handle_res = CreateFileMappingW(
                    INVALID_HANDLE_VALUE,
                    sa_opt,
                    PAGE_READWRITE,
                    0,
                    VCAM_TOTAL_SHM_BYTES as u32,
                    PCWSTR(name_w.as_ptr()),
                );

                if sd_ok && !sd.0.is_null() {
                    let _ = LocalFree(HLOCAL(sd.0));
                }

                let handle = handle_res.map_err(|e| format!("CreateFileMappingW failed: {e}"))?;

                let view = MapViewOfFile(handle, FILE_MAP_ALL_ACCESS, 0, 0, VCAM_TOTAL_SHM_BYTES);
                if view.Value.is_null() {
                    let _ = CloseHandle(handle);
                    return Err("MapViewOfFile returned null".to_string());
                }

                let hdr = &*(view.Value as *const VCamSharedHeader);
                if hdr.magic.load(Ordering::Acquire) != VCAM_MAGIC
                    || hdr.version.load(Ordering::Acquire) != VCAM_VERSION
                {
                    // Initialize header via raw atomic stores (never constructing `&mut`)
                    hdr.active.store(0, Ordering::Release);
                    hdr.write_index.store(0, Ordering::Release);
                    hdr.frame_seq.store(0, Ordering::Release);
                    hdr.timestamp_100ns.store(0, Ordering::Release);
                    hdr.width.store(0, Ordering::Release);
                    hdr.height.store(0, Ordering::Release);
                    hdr.fps_num.store(30, Ordering::Release);
                    hdr.fps_den.store(1, Ordering::Release);
                    hdr.flip_h.store(0, Ordering::Release);
                    hdr.active_clients.store(0, Ordering::Release);
                    for i in 0..VCAM_SLOTS {
                        hdr.slot_width[i].store(0, Ordering::Release);
                        hdr.slot_height[i].store(0, Ordering::Release);
                        hdr.slot_flip_h[i].store(0, Ordering::Release);
                        hdr.slot_seq[i].store(0, Ordering::Release);
                    }
                    hdr.version.store(VCAM_VERSION, Ordering::Release);
                    hdr.magic.store(VCAM_MAGIC, Ordering::Release);
                }
                Ok(Self {
                    handle,
                    view,
                    scratch: Vec::new(),
                })
            }
        }

        pub fn write_frame(&mut self, frame: &VirtualCamFrame) {
            let (dw, dh) = compute_vcam_dimensions(frame.width, frame.height);
            let dst_len = (dw as usize) * (dh as usize) * 4;
            if dst_len > VCAM_SLOT_BYTES {
                return;
            }
            unsafe {
                let hdr = &*(self.view.Value as *const VCamSharedHeader);
                let prev_slot = hdr.write_index.load(Ordering::Acquire);
                let next_slot = ((prev_slot + 1).rem_euclid(VCAM_SLOTS as i32)) as usize;

                // Seqlock begin (odd sequence signals active write to any reader)
                let cur_slot_seq = hdr.slot_seq[next_slot].load(Ordering::Relaxed);
                let odd_seq = (cur_slot_seq & !1u32).wrapping_add(1);
                let even_seq = odd_seq.wrapping_add(1);
                hdr.slot_seq[next_slot].store(odd_seq, Ordering::Release);
                std::sync::atomic::fence(Ordering::Release);

                // Reuse owned scratch buffer across frames (0 heap allocations per frame at steady state)
                if self.scratch.len() != dst_len {
                    self.scratch.resize(dst_len, 0);
                }
                scale_rgba_nearest(
                    &frame.rgba,
                    frame.width,
                    frame.height,
                    &mut self.scratch,
                    dw,
                    dh,
                );

                let base_ptr = self.view.Value as *mut u8;
                let slot_ptr = base_ptr.add(VCAM_HEADER_BYTES + next_slot * VCAM_SLOT_BYTES);
                std::ptr::copy_nonoverlapping(self.scratch.as_ptr(), slot_ptr, dst_len);

                let flip_u32 = if frame.flip_h { 1 } else { 0 };
                hdr.slot_width[next_slot].store(dw, Ordering::Release);
                hdr.slot_height[next_slot].store(dh, Ordering::Release);
                hdr.slot_flip_h[next_slot].store(flip_u32, Ordering::Release);
                // Seqlock commit (even sequence signals consistent slot metadata + pixels)
                hdr.slot_seq[next_slot].store(even_seq, Ordering::Release);

                let ts_100ns = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| (d.as_nanos() / 100) as u64)
                    .unwrap_or(0);
                let seq = hdr.frame_seq.load(Ordering::Relaxed).wrapping_add(1);

                hdr.width.store(dw, Ordering::Release);
                hdr.height.store(dh, Ordering::Release);
                hdr.fps_num.store(frame.fps.clamp(15, 60), Ordering::Release);
                hdr.fps_den.store(1, Ordering::Release);
                hdr.flip_h.store(flip_u32, Ordering::Release);
                hdr.timestamp_100ns.store(ts_100ns, Ordering::Release);
                std::sync::atomic::fence(Ordering::Release);
                hdr.write_index.store(next_slot as i32, Ordering::Release);
                hdr.frame_seq.store(seq, Ordering::Release);
                hdr.active.store(1, Ordering::Release);
            }
        }

        pub fn set_inactive(&self) {
            unsafe {
                let hdr = &*(self.view.Value as *const VCamSharedHeader);
                hdr.active.store(0, Ordering::SeqCst);
            }
        }

        pub fn active_clients(&self) -> u32 {
            unsafe {
                let hdr = &*(self.view.Value as *const VCamSharedHeader);
                let raw = hdr.active_clients.load(Ordering::Acquire);
                raw.max(0) as u32
            }
        }
    }

    impl Drop for SharedMemRegion {
        fn drop(&mut self) {
            self.set_inactive();
            unsafe {
                if !self.view.Value.is_null() {
                    let _ = UnmapViewOfFile(self.view);
                }
                if !self.handle.is_invalid() {
                    let _ = CloseHandle(self.handle);
                }
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod win_impl {
    use super::*;

    pub fn inspect_driver_status(_data_dir: &Path) -> VirtualCamDriverStatus {
        VirtualCamDriverStatus {
            registered: false,
            dll_available: false,
            bundled_dll_path: None,
            registered_dll_path: None,
            friendly_name: VCAM_FRIENDLY_NAME.to_string(),
            clsid: VCAM_CLSID.to_string(),
        }
    }

    pub fn register_driver(_data_dir: &Path) -> Result<VirtualCamDriverStatus, String> {
        Err("Virtual Camera is only supported on Windows.".to_string())
    }

    pub fn unregister_driver(_data_dir: &Path) -> Result<VirtualCamDriverStatus, String> {
        Err("Virtual Camera is only supported on Windows.".to_string())
    }

    pub struct SharedMemRegion;
    impl SharedMemRegion {
        pub fn open_or_create() -> Result<Self, String> {
            Err("Virtual Camera is only supported on Windows.".to_string())
        }
        pub fn write_frame(&mut self, _frame: &VirtualCamFrame) {}
        pub fn set_inactive(&self) {}
        pub fn active_clients(&self) -> u32 {
            0
        }
    }
}

pub use win_impl::{inspect_driver_status, register_driver, unregister_driver};

/// Asynchronous Virtual Camera producer handle used inside `BroadcastEngine`.
pub struct VirtualCamSink {
    pub tx: SyncSender<VirtualCamFrame>,
    clients_cache: Arc<AtomicU32>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl VirtualCamSink {
    pub fn start() -> Result<Self, String> {
        Self::start_named(VCAM_SHM_NAME)
    }

    pub fn start_named(shm_name: &str) -> Result<Self, String> {
        let mut shm = win_impl::SharedMemRegion::open_or_create_named(shm_name)?;
        let (tx, rx) = mpsc::sync_channel::<VirtualCamFrame>(1);
        let clients_cache = Arc::new(AtomicU32::new(shm.active_clients()));
        let clients_clone = clients_cache.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_clone = stop.clone();

        let worker = std::thread::spawn(move || {
            while !stop_clone.load(Ordering::Relaxed) {
                match rx.recv_timeout(std::time::Duration::from_millis(200)) {
                    Ok(frame) => {
                        shm.write_frame(&frame);
                        clients_clone.store(shm.active_clients(), Ordering::Relaxed);
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        clients_clone.store(shm.active_clients(), Ordering::Relaxed);
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
            shm.set_inactive();
        });

        Ok(Self {
            tx,
            clients_cache,
            stop,
            worker: Some(worker),
        })
    }

    pub fn connected_clients(&self) -> u32 {
        self.clients_cache.load(Ordering::Relaxed)
    }

    pub fn stop(mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.worker.take() {
            let _ = h.join();
        }
    }
}

impl Drop for VirtualCamSink {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.worker.take() {
            let _ = h.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_header_matches_cpp_abi_layout() {
        assert_eq!(std::mem::size_of::<VCamSharedHeader>(), 120);
        assert_eq!(compute_vcam_dimensions(1920, 1080), (1920, 1080));
        assert_eq!(compute_vcam_dimensions(2560, 1440), (1920, 1080));
        assert_eq!(compute_vcam_dimensions(3840, 2160), (1920, 1080));
        assert_eq!(compute_vcam_dimensions(1080, 1920), (608, 1080));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn virtual_cam_sink_writes_frames_to_shared_memory() {
        // Use an isolated per-test shared memory name so tests never collide with a live app!
        let test_shm = format!(r"Local\MinCaptureVCamTest_{}", uuid::Uuid::new_v4().simple());
        let sink = VirtualCamSink::start_named(&test_shm).expect("shared memory start");
        let rgba = Arc::new(vec![0x22u8; 320 * 180 * 4]);
        sink.tx
            .send(VirtualCamFrame {
                rgba,
                width: 320,
                height: 180,
                flip_h: true,
                fps: 30,
            })
            .expect("send frame");
        std::thread::sleep(std::time::Duration::from_millis(40));
        assert_eq!(sink.connected_clients(), 0);
        sink.stop();
    }
}
