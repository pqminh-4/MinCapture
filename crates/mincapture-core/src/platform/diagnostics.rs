use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use crate::events::{emit_event, EventSink};

/// Pinned FFmpeg 7.1.1 Windows x64 essentials release + verified SHA-256 digest
/// (prevents supply-chain / MITM tampering of unverified floating URLs).
pub const FFMPEG_PINNED_MIRRORS: &[&str] = &[
    "https://github.com/GyanD/codexffmpeg/releases/download/7.1.1/ffmpeg-7.1.1-essentials_build.zip",
    "https://www.gyan.dev/ffmpeg/builds/packages/ffmpeg-7.1.1-essentials_build.zip",
];
pub const FFMPEG_PINNED_ZIP_SHA256: &str =
    "04861d3339c5ebe38b56c19a15cf2c0cc97f5de4fa8910e4d47e5e6404e4a2d4";

use crate::broadcast::compositor::{probe_gpu_compositor, GpuCompositorProbe};
use crate::broadcast::sources::webcam::list_webcams;
use crate::broadcast::virtual_cam::inspect_driver_status;
use crate::capture::screen::list_monitors_info;
use crate::ocr::models::inspect_model_status;
use crate::recorder::probe::{
    invalidate_probe_cache, local_ffmpeg_path, probe_hardware, resolve_ffmpeg_binary,
};

#[cfg(target_os = "windows")]
use crate::recorder::probe::CREATE_NO_WINDOW;
#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComponentProgressEvent {
    pub component: String,
    pub stage: String, // "downloading" | "extracting" | "verifying" | "done" | "error"
    pub percent: f32,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemComponentsReport {
    pub gpu: GpuCompositorProbe,
    pub dx12_runtime_ready: bool,
    pub ffmpeg_available: bool,
    pub ffmpeg_version: String,
    pub ffmpeg_path: String,
    pub ffmpeg_local_installed: bool,
    pub ddagrab_available: bool,
    pub encoders: Vec<String>,
    pub recommended_encoder: String,
    pub ocr_ready: bool,
    pub ocr_det_ready: bool,
    pub ocr_rec_ready: bool,
    pub ocr_dict_ready: bool,
    pub monitors_count: usize,
    pub webcams_count: usize,
    pub audio_outputs_count: usize,
    pub audio_inputs_count: usize,
    pub vcam_registered: bool,
    pub vcam_dll_available: bool,
    pub vcam_dll_path: String,
}

struct TempPathGuard(PathBuf);
impl Drop for TempPathGuard {
    fn drop(&mut self) {
        if self.0.exists() {
            let _ = std::fs::remove_file(&self.0);
        }
    }
}

pub fn collect_system_report(data_dir: &Path, models_dir: &Path) -> SystemComponentsReport {
    let gpu = probe_gpu_compositor();
    let sys_root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string());
    let sys32 = Path::new(&sys_root).join("System32");
    let dx12_dll = sys32.join("d3d12.dll").exists() && sys32.join("dxgi.dll").exists();
    let dx12_runtime_ready = dx12_dll && gpu.available;

    let hw = probe_hardware();
    let resolved_ffmpeg = resolve_ffmpeg_binary();
    let local_bin = local_ffmpeg_path().unwrap_or_else(|| data_dir.join("binaries").join("ffmpeg.exe"));
    let ffmpeg_local_installed = local_bin.exists();
    let ffmpeg_path = resolved_ffmpeg
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();

    let ocr = inspect_model_status(models_dir);
    let monitors_count = list_monitors_info().unwrap_or_default().len();
    let webcams_count = list_webcams().len();
    let vcam = inspect_driver_status(data_dir);

    SystemComponentsReport {
        gpu,
        dx12_runtime_ready,
        ffmpeg_available: hw.ffmpeg_available,
        ffmpeg_version: hw.ffmpeg_version,
        ffmpeg_path,
        ffmpeg_local_installed,
        ddagrab_available: hw.ddagrab_available,
        encoders: hw.encoders,
        recommended_encoder: hw.recommended_encoder,
        ocr_ready: ocr.onnx_ready,
        ocr_det_ready: ocr.det_ready,
        ocr_rec_ready: ocr.rec_ready,
        ocr_dict_ready: ocr.dict_ready,
        monitors_count,
        webcams_count,
        audio_outputs_count: hw.audio_output_devices.len(),
        audio_inputs_count: hw.audio_input_devices.len(),
        vcam_registered: vcam.registered,
        vcam_dll_available: vcam.dll_available,
        vcam_dll_path: vcam
            .registered_dll_path
            .or(vcam.bundled_dll_path)
            .unwrap_or_default(),
    }
}

fn verify_ffmpeg_executable(path: &Path) -> Result<String, String> {
    let mut cmd = Command::new(path);
    cmd.arg("-version");
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let out = cmd
        .output()
        .map_err(|e| format!("Failed executing ffmpeg.exe: {e}"))?;
    if !out.status.success() {
        return Err("ffmpeg.exe is invalid or corrupted".to_string());
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let first = stdout.lines().next().unwrap_or("").trim().to_string();
    if !first.to_ascii_lowercase().starts_with("ffmpeg version") {
        return Err("Selected executable is not a valid FFmpeg binary".to_string());
    }
    Ok(first)
}

fn install_staged_ffmpeg(staged: &Path, dest: &Path) -> Result<(), String> {
    verify_ffmpeg_executable(staged)?;
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows::core::PCWSTR;
        use windows::Win32::Storage::FileSystem::{
            MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
        };
        let src_w: Vec<u16> = staged.as_os_str().encode_wide().chain(Some(0)).collect();
        let dst_w: Vec<u16> = dest.as_os_str().encode_wide().chain(Some(0)).collect();
        unsafe {
            MoveFileExW(
                PCWSTR(src_w.as_ptr()),
                PCWSTR(dst_w.as_ptr()),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        }
        .map_err(|e| {
            format!(
                "Cannot replace ffmpeg.exe (stop any active recording/broadcast first): {e}"
            )
        })?;
    }
    #[cfg(not(target_os = "windows"))]
    {
        std::fs::rename(staged, dest)
            .map_err(|e| format!("Failed installing ffmpeg.exe into binaries folder: {e}"))?;
    }
    invalidate_probe_cache();
    Ok(())
}

pub fn import_ffmpeg_from_file(data_dir: &Path, src_path: &Path) -> Result<PathBuf, String> {
    if !src_path.exists() {
        return Err("Selected ffmpeg.exe file does not exist".to_string());
    }
    verify_ffmpeg_executable(src_path)?;
    let dest_exe = local_ffmpeg_path().unwrap_or_else(|| data_dir.join("binaries").join("ffmpeg.exe"));
    if let Some(parent) = dest_exe.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let staged = dest_exe.with_extension(format!("exe.{}.new", &uuid::Uuid::new_v4().simple().to_string()[..8]));
    let _staged_guard = TempPathGuard(staged.clone());
    std::fs::copy(src_path, &staged).map_err(|e| format!("Failed copying ffmpeg.exe: {e}"))?;
    install_staged_ffmpeg(&staged, &dest_exe)?;
    Ok(dest_exe)
}

/// Extracts `ffmpeg.exe` from a verified ZIP archive using pure-Rust `zip::ZipArchive`
/// (zero PowerShell invocation, zero command-injection surface, immune to Constrained Language Mode).
fn extract_ffmpeg_from_zip(zip_path: &Path, staged_exe: &Path) -> Result<(), String> {
    let file = std::fs::File::open(zip_path).map_err(|e| format!("Failed opening FFmpeg archive: {e}"))?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|e| format!("Invalid FFmpeg ZIP archive: {e}"))?;

    let mut target_idx: Option<usize> = None;
    for i in 0..archive.len() {
        let Ok(entry) = archive.by_index(i) else {
            continue;
        };
        if entry.is_dir() {
            continue;
        }
        let Ok(raw_name) = entry.name() else {
            continue;
        };
        let name = raw_name.replace('\\', "/").to_ascii_lowercase();
        if name.ends_with("/bin/ffmpeg.exe") || name == "ffmpeg.exe" {
            target_idx = Some(i);
            break;
        }
    }

    let idx = target_idx.ok_or_else(|| "ffmpeg.exe not found inside ZIP archive".to_string())?;
    let mut entry = archive
        .by_index(idx)
        .map_err(|e| format!("Failed reading ffmpeg.exe entry: {e}"))?;
    let mut out = std::fs::File::create(staged_exe)
        .map_err(|e| format!("Failed creating staged ffmpeg.exe: {e}"))?;
    std::io::copy(&mut entry, &mut out)
        .map_err(|e| format!("Failed extracting ffmpeg.exe: {e}"))?;
    out.flush().map_err(|e| e.to_string())?;
    Ok(())
}

/// Downloads pinned FFmpeg 7.1.1 Windows x64 essentials build, verifies its SHA-256 digest,
/// extracts `ffmpeg.exe` via pure-Rust `zip`, verifies `-version`, and atomically installs it.
pub async fn download_and_install_ffmpeg(sink: &EventSink, data_dir: &Path) -> Result<PathBuf, String> {
    let dest_exe = local_ffmpeg_path().unwrap_or_else(|| data_dir.join("binaries").join("ffmpeg.exe"));
    if let Some(parent) = dest_exe.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }

    let emit_prog = |stage: &str, percent: f32, msg: &str| {
        emit_event(
            sink,
            "mincapture://component-progress",
            &ComponentProgressEvent {
                component: "ffmpeg".to_string(),
                stage: stage.to_string(),
                percent,
                message: msg.to_string(),
            },
        );
    };

    emit_prog("downloading", 2.0, "Connecting to pinned FFmpeg 7.1.1 Windows x64 mirror...");

    let client = reqwest::Client::builder()
        .user_agent(format!("MinCapture-Studio/{}", env!("CARGO_PKG_VERSION")))
        .timeout(std::time::Duration::from_secs(300))
        .build()
        .map_err(|e| {
            let msg = format!("HTTP client error: {e}");
            emit_prog("error", 0.0, &msg);
            msg
        })?;

    let mut resp_opt = None;
    let mut last_err = String::new();
    for url in FFMPEG_PINNED_MIRRORS {
        match client.get(*url).send().await {
            Ok(r) if r.status().is_success() => {
                resp_opt = Some(r);
                break;
            }
            Ok(r) => last_err = format!("HTTP {} from {url}", r.status()),
            Err(e) => last_err = format!("{e}"),
        }
    }

    let mut resp = resp_opt.ok_or_else(|| {
        let msg = format!("Unable to download FFmpeg: {last_err}");
        emit_prog("error", 0.0, &msg);
        msg
    })?;

    let total_bytes = resp.content_length().unwrap_or(0);
    let tmp_zip = std::env::temp_dir().join(format!("mincapture_ffmpeg_{}.zip", uuid::Uuid::new_v4()));
    let _zip_guard = TempPathGuard(tmp_zip.clone());

    let mut file = std::fs::File::create(&tmp_zip).map_err(|e| {
        let msg = format!("Failed creating temp zip: {e}");
        emit_prog("error", 0.0, &msg);
        msg
    })?;

    let mut hasher = Sha256::new();
    let mut downloaded: u64 = 0;
    let mut last_pct: i32 = -1;

    loop {
        let chunk_opt = resp.chunk().await.map_err(|e| {
            let msg = format!("Network stream interrupted: {e}");
            emit_prog("error", 0.0, &msg);
            msg
        })?;
        let Some(chunk) = chunk_opt else {
            break;
        };
        hasher.update(&chunk);
        file.write_all(&chunk).map_err(|e| {
            let msg = format!("Disk write error: {e}");
            emit_prog("error", 0.0, &msg);
            msg
        })?;
        downloaded += chunk.len() as u64;
        let pct = if total_bytes > 0 {
            ((downloaded as f64 / total_bytes as f64) * 80.0).min(80.0) as f32
        } else {
            ((downloaded as f64 / 90_000_000.0) * 80.0).min(78.0) as f32
        };
        let pct_int = pct as i32;
        if pct_int != last_pct {
            last_pct = pct_int;
            let mb = downloaded as f64 / (1024.0 * 1024.0);
            let total_mb = total_bytes as f64 / (1024.0 * 1024.0);
            let label = if total_bytes > 0 {
                format!("Downloading FFmpeg 7.1.1... {mb:.1} / {total_mb:.1} MB")
            } else {
                format!("Downloading FFmpeg 7.1.1... {mb:.1} MB")
            };
            emit_prog("downloading", pct, &label);
        }
    }
    drop(file);

    emit_prog("verifying", 83.0, "Verifying SHA-256 cryptographic checksum...");
    let actual_sha: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if !actual_sha.eq_ignore_ascii_case(FFMPEG_PINNED_ZIP_SHA256) {
        let msg = format!(
            "FFmpeg SHA-256 checksum mismatch (expected {FFMPEG_PINNED_ZIP_SHA256}, got {actual_sha}). Download aborted."
        );
        emit_prog("error", 0.0, &msg);
        return Err(msg);
    }

    emit_prog("extracting", 88.0, "Extracting ffmpeg.exe (pure-Rust zip)...");
    let staged_exe = dest_exe.with_extension(format!(
        "exe.{}.new",
        &uuid::Uuid::new_v4().simple().to_string()[..8]
    ));
    let _staged_guard = TempPathGuard(staged_exe.clone());

    let zip_clone = tmp_zip.clone();
    let staged_clone = staged_exe.clone();
    tokio::task::spawn_blocking(move || extract_ffmpeg_from_zip(&zip_clone, &staged_clone))
        .await
        .map_err(|e| {
            let msg = format!("Extract task error: {e}");
            emit_prog("error", 0.0, &msg);
            msg
        })?
        .inspect_err(|e| {
            emit_prog("error", 0.0, e);
        })?;

    emit_prog("verifying", 95.0, "Verifying FFmpeg binary & GPU encoders...");
    let staged_install = staged_exe.clone();
    let dest_install = dest_exe.clone();
    tokio::task::spawn_blocking(move || install_staged_ffmpeg(&staged_install, &dest_install))
        .await
        .map_err(|e| {
            let msg = format!("Install task error: {e}");
            emit_prog("error", 0.0, &msg);
            msg
        })?
        .inspect_err(|err| {
            emit_prog("error", 0.0, err);
        })?;

    emit_prog("done", 100.0, "FFmpeg 7.1.1 installed & verified!");
    Ok(dest_exe)
}
