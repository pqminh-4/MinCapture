use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};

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
    let dx12_dll = Path::new(r"C:\Windows\System32\d3d12.dll").exists()
        && Path::new(r"C:\Windows\System32\dxgi.dll").exists();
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
    let first = String::from_utf8_lossy(&out.stdout)
        .lines()
        .next()
        .unwrap_or("ffmpeg")
        .to_string();
    Ok(first)
}

fn install_staged_ffmpeg(staged: &Path, dest: &Path) -> Result<(), String> {
    verify_ffmpeg_executable(staged)?;
    if dest.exists() {
        if let Err(err) = std::fs::remove_file(dest) {
            return Err(format!(
                "Cannot replace ffmpeg.exe because it is currently in use (stop any active recording/broadcast first): {err}"
            ));
        }
    }
    std::fs::rename(staged, dest)
        .map_err(|e| format!("Failed installing ffmpeg.exe into binaries folder: {e}"))?;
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
    let staged = dest_exe.with_extension("exe.new");
    let _staged_guard = TempPathGuard(staged.clone());
    std::fs::copy(src_path, &staged).map_err(|e| format!("Failed copying ffmpeg.exe: {e}"))?;
    install_staged_ffmpeg(&staged, &dest_exe)?;
    Ok(dest_exe)
}

/// Downloads official Windows static FFmpeg (essentials build), extracts only `ffmpeg.exe`
/// into a staging binary, verifies it, and atomically swaps it into MinCapture's `binaries/` dir.
pub async fn download_and_install_ffmpeg(app: &AppHandle, data_dir: &Path) -> Result<PathBuf, String> {
    let dest_exe = local_ffmpeg_path().unwrap_or_else(|| data_dir.join("binaries").join("ffmpeg.exe"));
    if let Some(parent) = dest_exe.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }

    let emit_prog = |stage: &str, percent: f32, msg: &str| {
        let _ = app.emit(
            "mincapture://component-progress",
            ComponentProgressEvent {
                component: "ffmpeg".to_string(),
                stage: stage.to_string(),
                percent,
                message: msg.to_string(),
            },
        );
    };

    let mirrors = [
        "https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip",
        "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl.zip",
    ];

    emit_prog("downloading", 2.0, "Connecting to FFmpeg Windows x64 mirror...");

    let client = reqwest::Client::builder()
        .user_agent("MinCapture-Studio/0.1")
        .timeout(std::time::Duration::from_secs(300))
        .build()
        .map_err(|e| {
            let msg = format!("HTTP client error: {e}");
            emit_prog("error", 0.0, &msg);
            msg
        })?;

    let mut resp_opt = None;
    let mut last_err = String::new();
    for url in mirrors {
        match client.get(url).send().await {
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
        file.write_all(&chunk).map_err(|e| {
            let msg = format!("Disk write error: {e}");
            emit_prog("error", 0.0, &msg);
            msg
        })?;
        downloaded += chunk.len() as u64;
        let pct = if total_bytes > 0 {
            ((downloaded as f64 / total_bytes as f64) * 82.0).min(82.0) as f32
        } else {
            ((downloaded as f64 / 90_000_000.0) * 82.0).min(80.0) as f32
        };
        let pct_int = pct as i32;
        if pct_int != last_pct {
            last_pct = pct_int;
            let mb = downloaded as f64 / (1024.0 * 1024.0);
            let total_mb = total_bytes as f64 / (1024.0 * 1024.0);
            let label = if total_bytes > 0 {
                format!("Downloading FFmpeg... {mb:.1} / {total_mb:.1} MB")
            } else {
                format!("Downloading FFmpeg... {mb:.1} MB")
            };
            emit_prog("downloading", pct, &label);
        }
    }
    drop(file);

    emit_prog("extracting", 86.0, "Extracting ffmpeg.exe into local staging path...");

    let staged_exe = dest_exe.with_extension("exe.new");
    let _staged_guard = TempPathGuard(staged_exe.clone());

    let zip_str = tmp_zip.to_string_lossy().replace('\'', "''");
    let dst_str = staged_exe.to_string_lossy().replace('\'', "''");
    let ps_script = format!(
        "Add-Type -AssemblyName System.IO.Compression.FileSystem; \
         $z = [System.IO.Compression.ZipFile]::OpenRead('{zip_str}'); \
         try {{ \
           $e = $z.Entries | Where-Object {{ $_.FullName -like '*/bin/ffmpeg.exe' -or $_.Name -eq 'ffmpeg.exe' }} | Select-Object -First 1; \
           if (-not $e) {{ throw 'ffmpeg.exe not found in archive' }}; \
           [System.IO.Compression.ZipFileExtensions]::ExtractToFile($e, '{dst_str}', $true); \
         }} finally {{ $z.Dispose() }}"
    );

    let extract_out = tokio::task::spawn_blocking(move || {
        let mut cmd = Command::new("powershell");
        cmd.args(["-NoProfile", "-NonInteractive", "-Command", &ps_script]);
        #[cfg(target_os = "windows")]
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd.output()
    })
    .await
    .map_err(|e| {
        let msg = format!("Extract task error: {e}");
        emit_prog("error", 0.0, &msg);
        msg
    })?
    .map_err(|e| {
        let msg = format!("Failed launching PowerShell extractor: {e}");
        emit_prog("error", 0.0, &msg);
        msg
    })?;

    if !extract_out.status.success() {
        let err_msg = String::from_utf8_lossy(&extract_out.stderr).trim().to_string();
        let msg = format!("FFmpeg extraction failed: {err_msg}");
        emit_prog("error", 0.0, &msg);
        return Err(msg);
    }

    emit_prog("verifying", 95.0, "Verifying FFmpeg binary & GPU encoders...");
    if let Err(err) = install_staged_ffmpeg(&staged_exe, &dest_exe) {
        emit_prog("error", 0.0, &err);
        return Err(err);
    }
    emit_prog("done", 100.0, "FFmpeg installed successfully!");

    Ok(dest_exe)
}
