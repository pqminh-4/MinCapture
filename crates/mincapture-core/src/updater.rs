use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use minisign_verify::{PublicKey, Signature};
use semver::Version;
use serde::{Deserialize, Serialize};

use crate::events::{emit_event, EventSink};
use crate::state::CoreState;

/// Canonical Ed25519 Minisign public key shared with GitHub Releases signing (`TAURI_SIGNING_PRIVATE_KEY`).
pub const NATIVE_UPDATER_PUBKEY_B64: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEZDMDZFQjk1NkE5QTZGNDcKUldSSGI1cHFsZXNHL01abWl4U21nZktWY2JKWVhxWFVHVzNkWDBRTGxmdU4yR3hGQzh1SE1ZdnkK";
pub const NATIVE_UPDATER_ENDPOINT: &str =
    "https://github.com/pqminh-4/MinCapture/releases/latest/download/latest-native.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheckResult {
    pub available: bool,
    pub current_version: String,
    pub latest_version: Option<String>,
    pub release_notes: Option<String>,
    pub pub_date: Option<String>,
    pub skipped: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProgressEvent {
    pub stage: String, // "checking" | "downloading" | "verifying" | "installing" | "error"
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub percent: f32,
    pub message: String,
}

#[derive(Debug, Clone, Deserialize)]
struct PlatformEntry {
    signature: String,
    url: String,
}

#[derive(Debug, Clone, Deserialize)]
struct ReleaseManifest {
    version: String,
    #[serde(default)]
    notes: Option<String>,
    #[serde(default)]
    pub_date: Option<String>,
    #[serde(default)]
    platforms: HashMap<String, PlatformEntry>,
}

pub fn decode_embedded_public_key() -> Result<PublicKey, String> {
    let raw = BASE64
        .decode(NATIVE_UPDATER_PUBKEY_B64.trim())
        .map_err(|e| format!("Invalid base64 public key: {e}"))?;
    let box_str =
        String::from_utf8(raw).map_err(|e| format!("Public key box is not UTF-8: {e}"))?;
    PublicKey::decode(&box_str).map_err(|e| format!("Minisign public key decode error: {e:?}"))
}

pub fn decode_signature_payload(sig_field: &str) -> Result<Signature, String> {
    let trimmed = sig_field.trim();
    if trimmed.starts_with("untrusted comment:") {
        return Signature::decode(trimmed)
            .map_err(|e| format!("Minisign signature decode error: {e:?}"));
    }
    let decoded = BASE64
        .decode(trimmed)
        .map_err(|e| format!("Signature is not valid base64: {e}"))?;
    let sig_text = String::from_utf8(decoded)
        .map_err(|e| format!("Decoded signature is not valid UTF-8: {e}"))?;
    Signature::decode(&sig_text).map_err(|e| format!("Minisign signature decode error: {e:?}"))
}

pub fn is_newer_version(current: &str, latest: &str) -> bool {
    let c = current.trim().trim_start_matches('v');
    let l = latest.trim().trim_start_matches('v');
    match (Version::parse(c), Version::parse(l)) {
        (Ok(cv), Ok(lv)) => lv > cv,
        _ => l != c && !l.is_empty(),
    }
}

pub fn should_skip_version(skipped: Option<&str>, latest: &str) -> bool {
    skipped
        .map(|s| {
            s.trim()
                .trim_start_matches('v')
                .eq_ignore_ascii_case(latest.trim().trim_start_matches('v'))
        })
        .unwrap_or(false)
}

fn validate_https_url(url: &str) -> Result<(), String> {
    if !url.trim().to_ascii_lowercase().starts_with("https://") {
        return Err("Refusing non-HTTPS update URL".to_string());
    }
    Ok(())
}

async fn fetch_manifest() -> Result<ReleaseManifest, String> {
    validate_https_url(NATIVE_UPDATER_ENDPOINT)?;
    let client = reqwest::Client::builder()
        .user_agent(format!("MinCapture-Native/{}", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(25))
        .build()
        .map_err(|e| format!("Updater HTTP client error: {e}"))?;

    let resp = client
        .get(NATIVE_UPDATER_ENDPOINT)
        .send()
        .await
        .map_err(|e| format!("Unable to reach update server: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("Update server returned HTTP {}", resp.status()));
    }

    let body = resp
        .text()
        .await
        .map_err(|e| format!("Failed reading update manifest body: {e}"))?;
    serde_json::from_str::<ReleaseManifest>(&body)
        .map_err(|e| format!("Invalid update manifest JSON: {e}"))
}

/// Checks GitHub Releases (`latest-native.json`) for a newer Windows x64 Native release.
pub async fn check_for_native_updates(
    state: &Arc<CoreState>,
    ignore_skipped: bool,
) -> Result<UpdateCheckResult, String> {
    let current = env!("CARGO_PKG_VERSION").to_string();
    let manifest = fetch_manifest().await?;

    let latest = manifest.version.trim().trim_start_matches('v').to_string();
    if !is_newer_version(&current, &latest) {
        return Ok(UpdateCheckResult {
            available: false,
            current_version: current,
            latest_version: Some(latest),
            release_notes: manifest.notes,
            pub_date: manifest.pub_date,
            skipped: false,
        });
    }

    let skipped_pref = state
        .settings
        .read()
        .ok()
        .and_then(|s| s.skipped_update_version.clone());
    let is_skipped = !ignore_skipped && should_skip_version(skipped_pref.as_deref(), &latest);

    Ok(UpdateCheckResult {
        available: !is_skipped,
        current_version: current,
        latest_version: Some(latest),
        release_notes: manifest.notes,
        pub_date: manifest.pub_date,
        skipped: is_skipped,
    })
}

struct UpdateBusyGuard(Arc<std::sync::atomic::AtomicBool>);
impl Drop for UpdateBusyGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// Downloads the signed NSIS installer, verifies its Ed25519 (Minisign) signature in Rust,
/// shuts down all capture/broadcast/audio subsystems cleanly, and launches the elevated installer.
pub async fn download_and_install_native_update(
    state: &Arc<CoreState>,
    sink: &EventSink,
) -> Result<bool, String> {
    if state.is_capture_or_broadcast_active() {
        return Err(
            "Không thể cài đặt cập nhật khi đang quay màn hình hoặc phát trực tiếp. Hãy dừng ghi hình trước."
                .to_string(),
        );
    }

    if state
        .update_in_progress
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err("Đang trong quá trình tải hoặc cài đặt bản cập nhật.".to_string());
    }
    let _busy = UpdateBusyGuard(state.update_in_progress.clone());

    let emit = |stage: &str, downloaded: u64, total: Option<u64>, percent: f32, msg: &str| {
        emit_event(
            sink,
            "mincapture://update-progress",
            &UpdateProgressEvent {
                stage: stage.to_string(),
                downloaded_bytes: downloaded,
                total_bytes: total,
                percent,
                message: msg.to_string(),
            },
        );
    };

    emit("checking", 0, None, 2.0, "Đang kiểm tra bản cập nhật mới...");
    let manifest = fetch_manifest().await.inspect_err(|e| {
        emit("error", 0, None, 0.0, e);
    })?;

    let current = env!("CARGO_PKG_VERSION");
    let latest = manifest.version.trim().trim_start_matches('v');
    if !is_newer_version(current, latest) {
        return Ok(false);
    }

    let platform = manifest
        .platforms
        .get("windows-x86_64")
        .or_else(|| manifest.platforms.get("windows-x86_64-nsis"))
        .ok_or_else(|| {
            let e = "Bản phát hành không chứa gói cài đặt Windows x64.".to_string();
            emit("error", 0, None, 0.0, &e);
            e
        })?;

    validate_https_url(&platform.url).inspect_err(|e| {
        emit("error", 0, None, 0.0, e);
    })?;

    let pubkey = decode_embedded_public_key().inspect_err(|e| {
        emit("error", 0, None, 0.0, e);
    })?;
    let signature = decode_signature_payload(&platform.signature).inspect_err(|e| {
        emit("error", 0, None, 0.0, e);
    })?;

    emit("downloading", 0, None, 5.0, "Đang tải bộ cài đặt MinCapture...");

    let client = reqwest::Client::builder()
        .user_agent(format!("MinCapture-Native/{current}"))
        .timeout(Duration::from_secs(300))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;

    let mut resp = client
        .get(&platform.url)
        .send()
        .await
        .map_err(|e| format!("Download failed: {e}"))?;
    if !resp.status().is_success() {
        let e = format!("Installer download HTTP {}", resp.status());
        emit("error", 0, None, 0.0, &e);
        return Err(e);
    }

    let total_bytes = resp.content_length();
    let installer_path: PathBuf = std::env::temp_dir().join(format!(
        "MinCapture_Update_{}_{}.exe",
        latest.replace(|c: char| !c.is_alphanumeric() && c != '.', "_"),
        &uuid::Uuid::new_v4().simple().to_string()[..8]
    ));

    let mut file = std::fs::File::create(&installer_path)
        .map_err(|e| format!("Cannot create temporary installer file: {e}"))?;
    let mut downloaded: u64 = 0;
    let mut raw_buf: Vec<u8> = Vec::with_capacity(total_bytes.unwrap_or(0).min(128 * 1024 * 1024) as usize);
    let mut last_emit_at = Instant::now() - Duration::from_secs(1);

    loop {
        let chunk = match resp.chunk().await {
            Ok(Some(c)) => c,
            Ok(None) => break,
            Err(e) => {
                drop(file);
                let _ = std::fs::remove_file(&installer_path);
                let msg = format!("Tải xuống bị gián đoạn: {e}");
                emit("error", downloaded, total_bytes, 0.0, &msg);
                return Err(msg);
            }
        };
        if let Err(e) = file.write_all(&chunk) {
            drop(file);
            let _ = std::fs::remove_file(&installer_path);
            let msg = format!("Lỗi ghi tệp cài đặt: {e}");
            emit("error", downloaded, total_bytes, 0.0, &msg);
            return Err(msg);
        }
        raw_buf.extend_from_slice(&chunk);
        downloaded += chunk.len() as u64;

        if last_emit_at.elapsed() >= Duration::from_millis(120) {
            let pct = total_bytes
                .filter(|&t| t > 0)
                .map(|t| ((downloaded as f64 / t as f64) * 85.0 + 5.0).min(90.0) as f32)
                .unwrap_or(45.0);
            let mb = downloaded as f64 / (1024.0 * 1024.0);
            let msg = if let Some(tot) = total_bytes {
                format!("Đang tải v{latest}... {mb:.1} / {:.1} MB", tot as f64 / (1024.0 * 1024.0))
            } else {
                format!("Đang tải v{latest}... {mb:.1} MB")
            };
            emit("downloading", downloaded, total_bytes, pct, &msg);
            last_emit_at = Instant::now();
        }
    }
    let _ = file.flush();
    drop(file);

    // Cryptographically verify Ed25519 Minisign signature BEFORE shutting down or running installer!
    emit("verifying", downloaded, total_bytes, 93.0, "Đang xác thực chữ ký số Ed25519...");
    let verify_res = tokio::task::spawn_blocking(move || pubkey.verify(&raw_buf, &signature, false))
        .await
        .map_err(|e| format!("Signature verify task failed: {e}"))?;

    if let Err(err) = verify_res {
        let _ = std::fs::remove_file(&installer_path);
        let msg = format!("Xác thực chữ ký Ed25519 thất bại ({err:?}). Đã hủy cài đặt để bảo vệ hệ thống.");
        emit("error", downloaded, total_bytes, 0.0, &msg);
        return Err(msg);
    }

    // Re-check that user did not start recording while downloading
    if state.is_capture_or_broadcast_active() {
        let _ = std::fs::remove_file(&installer_path);
        let msg = "Đã dừng cài đặt cập nhật vì một phiên ghi hình đang hoạt động.".to_string();
        emit("error", downloaded, total_bytes, 0.0, &msg);
        return Err(msg);
    }

    emit(
        "installing",
        downloaded,
        total_bytes,
        98.0,
        "Chữ ký Ed25519 hợp lệ! Đang khởi chạy trình cài đặt...",
    );

    // Launch elevated NSIS setup cleanly; shut down core workers right before handing off
    launch_verified_installer(&installer_path).inspect_err(|e| {
        emit("error", downloaded, total_bytes, 0.0, e);
    })?;
    state.shutdown_all();
    Ok(true)
}

#[cfg(target_os = "windows")]
fn launch_verified_installer(installer_path: &std::path::Path) -> Result<(), String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::{ShellExecuteExW, SHELLEXECUTEINFOW};
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let to_wide = |s: &str| -> Vec<u16> { OsStr::new(s).encode_wide().chain(Some(0)).collect() };
    let verb = to_wide("runas");
    let file = to_wide(&installer_path.to_string_lossy());
    let params = to_wide("/S");

    unsafe {
        let mut sei = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            lpVerb: PCWSTR(verb.as_ptr()),
            lpFile: PCWSTR(file.as_ptr()),
            lpParameters: PCWSTR(params.as_ptr()),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        ShellExecuteExW(&mut sei).map_err(|e| {
            format!("Không thể khởi chạy trình cài đặt cập nhật (người dùng hủy UAC hoặc lỗi hệ thống): {e}")
        })?;
    }
    Ok(())
}

#[cfg(not(target_os = "windows"))]
fn launch_verified_installer(_installer_path: &std::path::Path) -> Result<(), String> {
    Err("Native installer launch is only supported on Windows".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_ed25519_public_key_decodes_cleanly() {
        let pk = decode_embedded_public_key().expect("embedded pubkey must decode");
        let _ = pk;
    }

    #[test]
    fn semver_comparison_and_skip_logic() {
        assert!(is_newer_version("0.1.0", "0.2.0"));
        assert!(is_newer_version("0.1.0", "v0.1.1"));
        assert!(!is_newer_version("0.2.0", "0.2.0"));
        assert!(!is_newer_version("0.3.0", "0.2.9"));

        assert!(should_skip_version(Some("0.2.0"), "v0.2.0"));
        assert!(!should_skip_version(Some("0.2.0"), "0.2.1"));
        assert!(!should_skip_version(None, "0.2.0"));

        assert!(validate_https_url("https://github.com/pqminh-4/MinCapture").is_ok());
        assert!(validate_https_url("http://insecure.example.com/setup.exe").is_err());
    }
}
