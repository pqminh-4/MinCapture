use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::ocr::winrt_fallback;
use crate::ocr::OcrModelStatus;

// Pinned immutable HuggingFace commit revisions + verified SHA-256 digests
pub const DET_MODEL_URL: &str = "https://huggingface.co/PaddlePaddle/PP-OCRv5_mobile_det_onnx/resolve/e6f4fa85f00e168c862bc462aebca69eef9b3d3d/inference.onnx";
pub const DET_MODEL_SHA256: &str =
    "a431985659dc921974177a95adcfbb90fd9e51989a5e04d70d0b75f597b6e61d";

pub const REC_MODEL_URL: &str = "https://huggingface.co/PaddlePaddle/latin_PP-OCRv5_mobile_rec_onnx/resolve/89d3a50e2c27e2e7cceeab0e944c25c807d5db4f/inference.onnx";
pub const REC_MODEL_SHA256: &str =
    "7888113072263cb471b93f66dd5e2ad70548dc526fa1ace760d0d973dd121498";

pub const REC_YML_URL: &str = "https://huggingface.co/PaddlePaddle/latin_PP-OCRv5_mobile_rec_onnx/resolve/89d3a50e2c27e2e7cceeab0e944c25c807d5db4f/inference.yml";
pub const REC_YML_SHA256: &str =
    "0bbe984570f597af3638e50bdf2e8276f3ab26a61966096538b3b0d1849f5c84";

pub fn det_model_path(models_dir: &Path) -> PathBuf {
    models_dir.join("ppocr_v5_det.onnx")
}

pub fn rec_model_path(models_dir: &Path) -> PathBuf {
    models_dir.join("ppocr_v5_latin_rec.onnx")
}

pub fn dict_file_path(models_dir: &Path) -> PathBuf {
    models_dir.join("ppocr_v5_latin_dict.txt")
}

pub fn manifest_path(models_dir: &Path) -> PathBuf {
    models_dir.join("manifest.json")
}

pub fn inspect_model_status(models_dir: &Path) -> OcrModelStatus {
    let det = det_model_path(models_dir);
    let rec = rec_model_path(models_dir);
    let dict = dict_file_path(models_dir);

    let det_sz = std::fs::metadata(&det).map(|m| m.len()).unwrap_or(0);
    let rec_sz = std::fs::metadata(&rec).map(|m| m.len()).unwrap_or(0);
    let dict_sz = std::fs::metadata(&dict).map(|m| m.len()).unwrap_or(0);

    let det_ready = det_sz > 100_000;
    let rec_ready = rec_sz > 100_000;
    let dict_ready = dict_sz > 50;

    let winrt_languages = winrt_fallback::available_languages();
    let winrt_available = !winrt_languages.is_empty();

    OcrModelStatus {
        models_dir: models_dir.to_string_lossy().to_string(),
        det_ready,
        rec_ready,
        dict_ready,
        onnx_ready: det_ready && rec_ready && dict_ready,
        winrt_available,
        winrt_languages,
        total_size_bytes: det_sz + rec_sz + dict_sz,
    }
}

/// Verifies local OCR model files against `manifest.json` SHA-256 digests (manifest required).
pub fn verify_installed_manifest(models_dir: &Path) -> Result<(), String> {
    let det = det_model_path(models_dir);
    let rec = rec_model_path(models_dir);
    let dict = dict_file_path(models_dir);

    let det_bytes = std::fs::read(&det).map_err(|e| format!("Failed reading det model: {e}"))?;
    let rec_bytes = std::fs::read(&rec).map_err(|e| format!("Failed reading rec model: {e}"))?;
    let dict_bytes = std::fs::read(&dict).map_err(|e| format!("Failed reading dict file: {e}"))?;

    if det_bytes.len() <= 100_000 || rec_bytes.len() <= 100_000 || dict_bytes.len() <= 50 {
        return Err("Installed OCR model files are incomplete or corrupted".to_string());
    }

    let mf_path = manifest_path(models_dir);
    if !mf_path.exists() {
        return Err(
            "OCR manifest.json is missing — refusing to load unverified ONNX models. Please re-download or re-import models."
                .to_string(),
        );
    }

    let raw = std::fs::read_to_string(&mf_path)
        .map_err(|e| format!("Failed reading OCR manifest: {e}"))?;
    let json: serde_json::Value = serde_json::from_str(&raw)
        .map_err(|e| format!("Corrupted OCR manifest.json: {e}"))?;

    for (key, bytes, label) in [
        ("det", &det_bytes, "detection model"),
        ("rec", &rec_bytes, "recognition model"),
        ("dict", &dict_bytes, "dictionary"),
    ] {
        let expected = json
            .get(key)
            .and_then(|v| v.get("sha256"))
            .and_then(|v| v.as_str())
            .ok_or_else(|| format!("OCR manifest missing sha256 entry for {label}"))?;
        let actual = sha256_hex(bytes);
        if !actual.eq_ignore_ascii_case(expected) {
            return Err(format!(
                "OCR {label} SHA-256 mismatch (expected {expected}, got {actual}). Please re-download models."
            ));
        }
    }

    Ok(())
}

/// Extracts `character_dict:` entries from a PaddlePaddle `inference.yml` file, or loads
/// plain one-character-per-line `dict.txt` files seamlessly.
pub fn parse_dictionary_content(raw: &str) -> Vec<String> {
    if raw
        .lines()
        .any(|l| l.trim_start().starts_with("character_dict:"))
    {
        let mut chars = Vec::new();
        let mut in_dict = false;
        for line in raw.lines() {
            if !in_dict {
                if line.trim_start().starts_with("character_dict:") {
                    in_dict = true;
                }
                continue;
            }
            let trimmed = line.trim_start();
            if let Some(rest) = trimmed.strip_prefix("- ") {
                let token = unquote_yaml_scalar(rest.trim());
                chars.push(token);
            } else if !trimmed.is_empty() && !trimmed.starts_with('#') {
                // Reached next top-level YAML key
                break;
            }
        }
        return chars;
    }

    raw.lines()
        .map(|l| l.trim_end_matches('\r').to_string())
        .filter(|l| !l.is_empty())
        .collect()
}

fn unquote_yaml_scalar(s: &str) -> String {
    if let Some(inner) = s.strip_prefix('\'') {
        // Parse single-quoted YAML scalar up to closing unescaped quote
        let mut out = String::new();
        let mut chars = inner.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\'' {
                if chars.peek() == Some(&'\'') {
                    chars.next();
                    out.push('\'');
                } else {
                    return out;
                }
            } else {
                out.push(c);
            }
        }
        return out;
    }

    if let Some(inner) = s.strip_prefix('"') {
        // Parse double-quoted YAML scalar with \uXXXX / \UXXXXXXXX / \xXX / standard escapes
        let mut out = String::new();
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c == '"' {
                return out;
            }
            if c == '\\' {
                match chars.next() {
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some('n') => out.push('\n'),
                    Some('r') => out.push('\r'),
                    Some('t') => out.push('\t'),
                    Some('0') => out.push('\0'),
                    Some('x') => {
                        let hex: String = chars.by_ref().take(2).collect();
                        if let Ok(code) = u32::from_str_radix(&hex, 16) {
                            if let Some(ch) = char::from_u32(code) {
                                out.push(ch);
                            }
                        }
                    }
                    Some('u') => {
                        let hex: String = chars.by_ref().take(4).collect();
                        if let Ok(code) = u32::from_str_radix(&hex, 16) {
                            if let Some(ch) = char::from_u32(code) {
                                out.push(ch);
                            }
                        }
                    }
                    Some('U') => {
                        let hex: String = chars.by_ref().take(8).collect();
                        if let Ok(code) = u32::from_str_radix(&hex, 16) {
                            if let Some(ch) = char::from_u32(code) {
                                out.push(ch);
                            }
                        }
                    }
                    Some(other) => out.push(other),
                    None => break,
                }
            } else {
                out.push(c);
            }
        }
        return out;
    }

    // Unquoted scalar: strip trailing inline YAML comment (" # ...") if present
    if let Some(idx) = s.find(" #") {
        s[..idx].trim_end().to_string()
    } else {
        s.to_string()
    }
}

pub fn load_dictionary(path: &Path) -> Result<Vec<String>, String> {
    let raw = std::fs::read_to_string(path)
        .map_err(|e| format!("Failed reading OCR dictionary {}: {e}", path.display()))?;
    let dict = parse_dictionary_content(&raw);
    if dict.is_empty() {
        return Err("OCR character dictionary is empty".to_string());
    }
    Ok(dict)
}

async fn download_bytes_with_progress(
    client: &reqwest::Client,
    url: &str,
    sink: Option<&crate::events::EventSink>,
    label: &str,
    pct_start: f32,
    pct_span: f32,
) -> Result<Vec<u8>, String> {
    let mut resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Network request failed for {url}: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {} downloading {url}", resp.status()));
    }
    let total = resp.content_length().unwrap_or(0);
    let mut out = Vec::with_capacity(total.min(16 * 1024 * 1024) as usize);
    let mut last_pct = -1i32;

    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("Failed reading response body from {url}: {e}"))?
    {
        out.extend_from_slice(&chunk);
        if let Some(s) = sink {
            let frac = if total > 0 {
                (out.len() as f32 / total as f32).clamp(0.0, 1.0)
            } else {
                0.5
            };
            let pct = (pct_start + frac * pct_span).clamp(0.0, 99.0);
            let pct_i = pct as i32;
            if pct_i != last_pct {
                last_pct = pct_i;
                let mb = out.len() as f64 / (1024.0 * 1024.0);
                let msg = if total > 0 {
                    let tot_mb = total as f64 / (1024.0 * 1024.0);
                    format!("{label} ({mb:.1} / {tot_mb:.1} MB)")
                } else {
                    format!("{label} ({mb:.1} MB)")
                };
                crate::events::emit_event(
                    s,
                    "mincapture://component-progress",
                    &crate::platform::diagnostics::ComponentProgressEvent {
                        component: "ocr".to_string(),
                        stage: "downloading".to_string(),
                        percent: pct,
                        message: msg,
                    },
                );
            }
        }
    }
    Ok(out)
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

fn write_atomic_bytes(dest: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = dest.with_extension(format!("tmp.{}", uuid::Uuid::new_v4()));
    if let Err(e) = std::fs::write(&tmp, bytes) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("Failed writing temp file {}: {e}", tmp.display()));
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows::core::PCWSTR;
        use windows::Win32::Storage::FileSystem::{
            MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
        };
        let src_w: Vec<u16> = tmp.as_os_str().encode_wide().chain(Some(0)).collect();
        let dst_w: Vec<u16> = dest.as_os_str().encode_wide().chain(Some(0)).collect();
        if unsafe {
            MoveFileExW(
                PCWSTR(src_w.as_ptr()),
                PCWSTR(dst_w.as_ptr()),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        }
        .is_err()
        {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("Failed atomically replacing {}", dest.display()));
        }
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Err(e) = std::fs::rename(&tmp, dest) {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("Failed installing {}: {e}", dest.display()));
        }
        Ok(())
    }
}

fn write_manifest(
    models_dir: &Path,
    det_bytes: &[u8],
    rec_bytes: &[u8],
    dict_bytes: &[u8],
    dict_entries_count: usize,
    source: &str,
) -> Result<(), String> {
    let manifest = serde_json::json!({
        "source": source,
        "det": { "file": "ppocr_v5_det.onnx", "bytes": det_bytes.len(), "sha256": sha256_hex(det_bytes) },
        "rec": { "file": "ppocr_v5_latin_rec.onnx", "bytes": rec_bytes.len(), "sha256": sha256_hex(rec_bytes) },
        "dict": { "file": "ppocr_v5_latin_dict.txt", "bytes": dict_bytes.len(), "entries": dict_entries_count, "sha256": sha256_hex(dict_bytes) },
    });
    let payload = serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?;
    write_atomic_bytes(&manifest_path(models_dir), payload.as_bytes())
}

/// Downloads official PP-OCRv5 Mobile Detection + Latin/Vietnamese Recognition ONNX models
/// (~12.9 MB total) from pinned commit revisions with SHA-256 verification and optional progress events.
pub async fn download_default_models(models_dir: &Path) -> Result<OcrModelStatus, String> {
    download_default_models_with_progress(models_dir, None).await
}

pub async fn download_default_models_with_progress(
    models_dir: &Path,
    sink: Option<&crate::events::EventSink>,
) -> Result<OcrModelStatus, String> {
    std::fs::create_dir_all(models_dir).map_err(|e| e.to_string())?;

    let emit_prog = |stage: &str, percent: f32, msg: &str| {
        if let Some(s) = sink {
            crate::events::emit_event(
                s,
                "mincapture://component-progress",
                &crate::platform::diagnostics::ComponentProgressEvent {
                    component: "ocr".to_string(),
                    stage: stage.to_string(),
                    percent,
                    message: msg.to_string(),
                },
            );
        }
    };

    emit_prog("downloading", 2.0, "Downloading PP-OCRv5 Detector...");

    let client = reqwest::Client::builder()
        .user_agent(format!("MinCapture/{}", env!("CARGO_PKG_VERSION")))
        .timeout(std::time::Duration::from_secs(180))
        .build()
        .map_err(|e| {
            let m = e.to_string();
            emit_prog("error", 0.0, &m);
            m
        })?;

    let det_bytes = download_bytes_with_progress(
        &client,
        DET_MODEL_URL,
        sink,
        "Downloading PP-OCRv5 Detector",
        2.0,
        36.0,
    )
    .await
    .inspect_err(|m| emit_prog("error", 0.0, m))?;
    let det_hash = sha256_hex(&det_bytes);
    if !det_hash.eq_ignore_ascii_case(DET_MODEL_SHA256) {
        let m = format!(
            "SHA-256 verification failed for PP-OCRv5 det model (expected {DET_MODEL_SHA256}, got {det_hash})"
        );
        emit_prog("error", 0.0, &m);
        return Err(m);
    }

    let rec_bytes = download_bytes_with_progress(
        &client,
        REC_MODEL_URL,
        sink,
        "Downloading PP-OCRv5 Recognizer",
        38.0,
        48.0,
    )
    .await
    .inspect_err(|m| emit_prog("error", 0.0, m))?;
    let rec_hash = sha256_hex(&rec_bytes);
    if !rec_hash.eq_ignore_ascii_case(REC_MODEL_SHA256) {
        let m = format!(
            "SHA-256 verification failed for PP-OCRv5 rec model (expected {REC_MODEL_SHA256}, got {rec_hash})"
        );
        emit_prog("error", 0.0, &m);
        return Err(m);
    }

    let yml_bytes = download_bytes_with_progress(
        &client,
        REC_YML_URL,
        sink,
        "Downloading character dictionary",
        86.0,
        6.0,
    )
    .await
    .inspect_err(|m| emit_prog("error", 0.0, m))?;
    let yml_hash = sha256_hex(&yml_bytes);
    if !yml_hash.eq_ignore_ascii_case(REC_YML_SHA256) {
        let m = format!(
            "SHA-256 verification failed for PP-OCRv5 dictionary YAML (expected {REC_YML_SHA256}, got {yml_hash})"
        );
        emit_prog("error", 0.0, &m);
        return Err(m);
    }

    emit_prog("verifying", 94.0, "Installing verified PP-OCRv5 models...");

    let yml_text = String::from_utf8(yml_bytes)
        .map_err(|e| format!("Invalid UTF-8 in inference.yml: {e}"))?;
    let dict_entries = parse_dictionary_content(&yml_text);
    if dict_entries.len() < 50 {
        let m = "Downloaded character dictionary appears invalid".to_string();
        emit_prog("error", 0.0, &m);
        return Err(m);
    }
    let dict_joined = dict_entries.join("\n");

    let det_dest = det_model_path(models_dir);
    let rec_dest = rec_model_path(models_dir);
    let dict_dest = dict_file_path(models_dir);

    write_atomic_bytes(&det_dest, &det_bytes)?;
    write_atomic_bytes(&rec_dest, &rec_bytes)?;
    write_atomic_bytes(&dict_dest, dict_joined.as_bytes())?;
    write_manifest(
        models_dir,
        &det_bytes,
        &rec_bytes,
        dict_joined.as_bytes(),
        dict_entries.len(),
        "huggingface-pinned",
    )?;

    emit_prog("done", 100.0, "PP-OCRv5 ONNX models installed and verified.");
    Ok(inspect_model_status(models_dir))
}

pub fn import_local_models(
    models_dir: &Path,
    det_src: &Path,
    rec_src: &Path,
    dict_src: &Path,
) -> Result<OcrModelStatus, String> {
    std::fs::create_dir_all(models_dir).map_err(|e| e.to_string())?;
    let det_bytes =
        std::fs::read(det_src).map_err(|e| format!("Failed reading det model: {e}"))?;
    let rec_bytes =
        std::fs::read(rec_src).map_err(|e| format!("Failed reading rec model: {e}"))?;
    if det_bytes.len() <= 100_000 || rec_bytes.len() <= 100_000 {
        return Err("Provided ONNX model files are too small to be valid".to_string());
    }

    let raw_dict = std::fs::read_to_string(dict_src)
        .map_err(|e| format!("Failed reading dict file: {e}"))?;
    let parsed = parse_dictionary_content(&raw_dict);
    if parsed.len() < 10 {
        return Err("Provided dictionary has too few entries".to_string());
    }
    let dict_joined = parsed.join("\n");

    write_atomic_bytes(&det_model_path(models_dir), &det_bytes)?;
    write_atomic_bytes(&rec_model_path(models_dir), &rec_bytes)?;
    write_atomic_bytes(&dict_file_path(models_dir), dict_joined.as_bytes())?;
    write_manifest(
        models_dir,
        &det_bytes,
        &rec_bytes,
        dict_joined.as_bytes(),
        parsed.len(),
        "local-import",
    )?;

    Ok(inspect_model_status(models_dir))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_paddle_inference_yml_character_dict() {
        let sample = r#"
PostProcess:
  name: CTCLabelDecode
  character_dict:
  - '0'
  - A # inline comment
  - ''''
  - '-'
  - "\u0111"
  - ư
  - ơ
  - '#'
OtherKey: 123
"#;
        let dict = parse_dictionary_content(sample);
        assert_eq!(dict, vec!["0", "A", "'", "-", "đ", "ư", "ơ", "#"]);
    }

    #[test]
    fn verify_installed_manifest_detects_tampering() {
        let dir = std::env::temp_dir().join(format!("mincapture_ocr_mf_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();

        let det = vec![0x42u8; 120_000];
        let rec = vec![0x24u8; 120_000];
        let dict = (0..60).map(|i| format!("c{i}")).collect::<Vec<_>>().join("\n");

        write_atomic_bytes(&det_model_path(&dir), &det).unwrap();
        write_atomic_bytes(&rec_model_path(&dir), &rec).unwrap();
        write_atomic_bytes(&dict_file_path(&dir), dict.as_bytes()).unwrap();
        write_manifest(&dir, &det, &rec, dict.as_bytes(), 60, "test").unwrap();

        assert!(verify_installed_manifest(&dir).is_ok());

        // Tamper 1 byte in rec model
        let mut tampered = rec.clone();
        tampered[100] ^= 0xFF;
        write_atomic_bytes(&rec_model_path(&dir), &tampered).unwrap();
        assert!(verify_installed_manifest(&dir).is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
