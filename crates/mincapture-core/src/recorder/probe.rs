use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;
#[cfg(target_os = "windows")]
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HardwareProbe {
    pub ffmpeg_available: bool,
    pub ffmpeg_version: String,
    pub ddagrab_available: bool,
    pub encoders: Vec<String>,
    pub recommended_encoder: String,
    pub audio_output_devices: Vec<String>,
    pub audio_input_devices: Vec<String>,
}

struct CachedEncoderProbe {
    ffmpeg_path: PathBuf,
    ffmpeg_mtime: Option<SystemTime>,
    ffmpeg_version: String,
    ddagrab_available: bool,
    encoders: Vec<String>,
    recommended_encoder: String,
    probed_at: Instant,
}

static ENCODER_PROBE_CACHE: OnceLock<Mutex<Option<CachedEncoderProbe>>> = OnceLock::new();
static PROBE_IN_FLIGHT_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

/// Runs a short-lived FFmpeg CLI probe with a hard timeout so broken/hung GPU drivers never stall startup.
fn run_command_with_timeout(mut cmd: Command, timeout: Duration) -> Option<std::process::Output> {
    use std::process::Stdio;
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().ok()?;
    let stdout_handle = child.stdout.take().map(|mut s| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = std::io::Read::read_to_end(&mut s, &mut buf);
            buf
        })
    });
    let stderr_handle = child.stderr.take().map(|mut s| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = std::io::Read::read_to_end(&mut s, &mut buf);
            buf
        })
    });
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                if let Some(h) = stdout_handle {
                    let _ = h.join();
                }
                if let Some(h) = stderr_handle {
                    let _ = h.join();
                }
                return None;
            }
        }
    };
    let stdout = stdout_handle.and_then(|h| h.join().ok()).unwrap_or_default();
    let stderr = stderr_handle.and_then(|h| h.join().ok()).unwrap_or_default();
    Some(std::process::Output {
        status,
        stdout,
        stderr,
    })
}

pub fn invalidate_probe_cache() {
    if let Some(cell) = ENCODER_PROBE_CACHE.get() {
        if let Ok(mut g) = cell.lock() {
            *g = None;
        }
    }
}

/// Returns the canonical local AppData path where MinCapture's Settings installer places `ffmpeg.exe`.
pub fn local_ffmpeg_path() -> Option<PathBuf> {
    directories::ProjectDirs::from("com", "MinCapture", "MinCapture")
        .map(|d| d.data_local_dir().join("binaries").join("ffmpeg.exe"))
}

/// Resolves FFmpeg binary: Settings-installed local binary first, then bundled sidecar next to executable, then system PATH.
pub fn resolve_ffmpeg_binary() -> Option<PathBuf> {
    if let Some(local) = local_ffmpeg_path() {
        if local.exists() {
            return Some(local);
        }
    }

    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for candidate in [
                "ffmpeg.exe",
                "ffmpeg-x86_64-pc-windows-msvc.exe",
                "binaries/ffmpeg.exe",
            ] {
                let p = dir.join(candidate);
                if p.exists() {
                    return Some(p);
                }
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        let mut where_cmd = Command::new("where.exe");
        where_cmd.arg("ffmpeg.exe");
        where_cmd.creation_flags(CREATE_NO_WINDOW);
        if let Some(out) = run_command_with_timeout(where_cmd, Duration::from_secs(2)) {
            if out.status.success() {
                if let Some(first) = String::from_utf8_lossy(&out.stdout)
                    .lines()
                    .map(str::trim)
                    .find(|l| !l.is_empty() && Path::new(l).is_file())
                {
                    return Some(PathBuf::from(first));
                }
            }
        }
    }

    let mut cmd = Command::new("ffmpeg");
    cmd.arg("-version");
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);

    if run_command_with_timeout(cmd, Duration::from_secs(3))
        .map(|o| o.status.success())
        .unwrap_or(false)
    {
        return Some(PathBuf::from("ffmpeg"));
    }
    None
}

/// Enumerates WASAPI render/capture endpoints on a dedicated MTA thread so STA Tauri IPC threads
/// never fail with `RPC_E_CHANGED_MODE`.
#[cfg(target_os = "windows")]
fn enumerate_wasapi_devices() -> (Vec<String>, Vec<String>) {
    std::thread::spawn(|| {
        let mut outs = Vec::new();
        let mut ins = Vec::new();
        if wasapi::initialize_mta().is_ok() {
            if let Ok(col) = wasapi::DeviceCollection::new(&wasapi::Direction::Render) {
                for i in 0..col.get_nbr_devices().unwrap_or(0) {
                    if let Ok(dev) = col.get_device_at_index(i) {
                        if let Ok(name) = dev.get_friendlyname() {
                            outs.push(name);
                        }
                    }
                }
            }
            if let Ok(col) = wasapi::DeviceCollection::new(&wasapi::Direction::Capture) {
                for i in 0..col.get_nbr_devices().unwrap_or(0) {
                    if let Ok(dev) = col.get_device_at_index(i) {
                        if let Ok(name) = dev.get_friendlyname() {
                            ins.push(name);
                        }
                    }
                }
            }
        }
        (outs, ins)
    })
    .join()
    .unwrap_or_default()
}

#[cfg(not(target_os = "windows"))]
fn enumerate_wasapi_devices() -> (Vec<String>, Vec<String>) {
    (Vec::new(), Vec::new())
}

/// Actually tests whether a hardware encoder can initialize and encode a single 256x256 frame on
/// this machine's GPU. Prevents selecting `h264_nvenc` on non-NVIDIA PCs merely because FFmpeg was
/// compiled with NVENC support.
fn test_encoder_usable(ffmpeg_bin: &Path, encoder: &str) -> bool {
    let mut c = Command::new(ffmpeg_bin);
    let pix_fmt = if encoder == "h264_qsv" {
        "nv12"
    } else {
        "yuv420p"
    };
    c.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-f",
        "lavfi",
        "-i",
        "color=c=black:s=256x256:r=30:d=0.05",
        "-frames:v",
        "1",
        "-pix_fmt",
        pix_fmt,
        "-c:v",
        encoder,
        "-f",
        "null",
        "-",
    ]);
    #[cfg(target_os = "windows")]
    c.creation_flags(CREATE_NO_WINDOW);
    run_command_with_timeout(c, Duration::from_secs(4))
        .map(|o| o.status.success())
        .unwrap_or(false)
}

pub fn probe_hardware() -> HardwareProbe {
    let (audio_output_devices, audio_input_devices) = enumerate_wasapi_devices();

    let Some(ffmpeg_bin) = resolve_ffmpeg_binary() else {
        return HardwareProbe {
            ffmpeg_available: false,
            ffmpeg_version: "Not installed".to_string(),
            ddagrab_available: false,
            encoders: Vec::new(),
            recommended_encoder: "libx264".to_string(),
            audio_output_devices,
            audio_input_devices,
        };
    };

    let mtime = std::fs::metadata(&ffmpeg_bin)
        .ok()
        .and_then(|m| m.modified().ok());

    // Single-flight probe mutex prevents concurrent startup callers from spawning 2x9 FFmpeg processes
    let _flight_guard = PROBE_IN_FLIGHT_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .ok();

    let cache_cell = ENCODER_PROBE_CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = cache_cell.lock() {
        if let Some(ref cached) = *guard {
            if cached.ffmpeg_path == ffmpeg_bin
                && cached.ffmpeg_mtime == mtime
                && cached.probed_at.elapsed() < Duration::from_secs(300)
            {
                return HardwareProbe {
                    ffmpeg_available: true,
                    ffmpeg_version: cached.ffmpeg_version.clone(),
                    ddagrab_available: cached.ddagrab_available,
                    encoders: cached.encoders.clone(),
                    recommended_encoder: cached.recommended_encoder.clone(),
                    audio_output_devices,
                    audio_input_devices,
                };
            }
        }
    }

    let run_ff = |args: &[&str]| -> String {
        let mut c = Command::new(&ffmpeg_bin);
        c.args(args);
        #[cfg(target_os = "windows")]
        c.creation_flags(CREATE_NO_WINDOW);
        run_command_with_timeout(c, Duration::from_secs(4))
            .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
            .unwrap_or_default()
    };

    let ver_line = run_ff(&["-version"])
        .lines()
        .next()
        .unwrap_or("ffmpeg")
        .split_whitespace()
        .take(3)
        .collect::<Vec<_>>()
        .join(" ");

    let filters_out = run_ff(&["-hide_banner", "-filters"]);
    let ddagrab_available = filters_out.contains("ddagrab");

    let enc_out = run_ff(&["-hide_banner", "-encoders"]);
    let mut encoders = Vec::new();
    for candidate in [
        "h264_nvenc",
        "hevc_nvenc",
        "av1_nvenc",
        "h264_qsv",
        "h264_amf",
        "libx264",
    ] {
        if !enc_out.contains(candidate) {
            continue;
        }
        if candidate == "libx264" || test_encoder_usable(&ffmpeg_bin, candidate) {
            encoders.push(candidate.to_string());
        }
    }
    if encoders.is_empty() && enc_out.contains("libx264") {
        encoders.push("libx264".to_string());
    }

    let recommended_encoder = if encoders.iter().any(|e| e == "h264_nvenc") {
        "h264_nvenc".to_string()
    } else if encoders.iter().any(|e| e == "h264_qsv") {
        "h264_qsv".to_string()
    } else if encoders.iter().any(|e| e == "h264_amf") {
        "h264_amf".to_string()
    } else {
        "libx264".to_string()
    };

    if let Ok(mut guard) = cache_cell.lock() {
        *guard = Some(CachedEncoderProbe {
            ffmpeg_path: ffmpeg_bin,
            ffmpeg_mtime: mtime,
            ffmpeg_version: ver_line.clone(),
            ddagrab_available,
            encoders: encoders.clone(),
            recommended_encoder: recommended_encoder.clone(),
            probed_at: Instant::now(),
        });
    }

    HardwareProbe {
        ffmpeg_available: true,
        ffmpeg_version: ver_line,
        ddagrab_available,
        encoders,
        recommended_encoder,
        audio_output_devices,
        audio_input_devices,
    }
}
