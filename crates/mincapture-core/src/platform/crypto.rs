//! Windows DPAPI secret encryption and secret redaction helpers.
//! Protects sensitive credentials (such as RTMP stream keys) at rest using the current Windows
//! user's DPAPI scope (`CRYPTPROTECT_UI_FORBIDDEN`), while keeping cross-platform fallback clean.

const DPAPI_PREFIX: &str = "dpapi:v1:";

/// Encrypts a plaintext secret for storage on disk.
/// Empty or already-protected strings are returned unchanged.
pub fn protect_secret(plain: &str) -> Result<String, String> {
    if plain.is_empty() || plain.starts_with(DPAPI_PREFIX) {
        return Ok(plain.to_string());
    }

    #[cfg(target_os = "windows")]
    {
        use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
        use windows::Win32::Foundation::{LocalFree, HLOCAL};
        use windows::Win32::Security::Cryptography::{
            CryptProtectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
        };

        let mut input_bytes = plain.as_bytes().to_vec();
        let in_blob = CRYPT_INTEGER_BLOB {
            cbData: input_bytes.len() as u32,
            pbData: input_bytes.as_mut_ptr(),
        };
        let mut out_blob = CRYPT_INTEGER_BLOB::default();

        unsafe {
            CryptProtectData(
                &in_blob,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            )
            .map_err(|e| format!("DPAPI CryptProtectData failed: {e}"))?;

            let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
            let encoded = BASE64.encode(slice);
            let _ = LocalFree(HLOCAL(out_blob.pbData as *mut core::ffi::c_void));
            Ok(format!("{DPAPI_PREFIX}{encoded}"))
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        Ok(plain.to_string())
    }
}

/// Decrypts a stored secret. Plaintext strings without the `dpapi:v1:` prefix are returned as-is
/// for seamless backwards-compatible migration from older configs.
pub fn unprotect_secret(stored: &str) -> Result<String, String> {
    let Some(b64) = stored.strip_prefix(DPAPI_PREFIX) else {
        return Ok(stored.to_string());
    };

    #[cfg(target_os = "windows")]
    {
        use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
        use windows::Win32::Foundation::{LocalFree, HLOCAL};
        use windows::Win32::Security::Cryptography::{
            CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
        };

        let mut cipher = BASE64
            .decode(b64)
            .map_err(|e| format!("Invalid DPAPI base64 payload: {e}"))?;
        let in_blob = CRYPT_INTEGER_BLOB {
            cbData: cipher.len() as u32,
            pbData: cipher.as_mut_ptr(),
        };
        let mut out_blob = CRYPT_INTEGER_BLOB::default();

        unsafe {
            CryptUnprotectData(
                &in_blob,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            )
            .map_err(|e| format!("DPAPI CryptUnprotectData failed: {e}"))?;

            let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
            let plain = String::from_utf8(slice.to_vec())
                .map_err(|e| format!("Decrypted secret is not valid UTF-8: {e}"));
            let _ = LocalFree(HLOCAL(out_blob.pbData as *mut core::ffi::c_void));
            plain
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = b64;
        Err("DPAPI secrets can only be decrypted on Windows".to_string())
    }
}

/// Replaces any literal occurrence of a non-empty secret (or RTMP URL suffix containing it) with `***`.
pub fn redact_secret(text: &str, secret: &str) -> String {
    let trimmed = secret.trim();
    if trimmed.is_empty() {
        return text.to_string();
    }
    text.replace(trimmed, "***")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpapi_roundtrip_and_redaction() {
        let secret = "live_sk_test_9911-ABCD-xyz";
        let encrypted = protect_secret(secret).expect("protect");
        #[cfg(target_os = "windows")]
        {
            assert!(encrypted.starts_with(DPAPI_PREFIX));
            assert!(!encrypted.contains(secret));
        }
        let decrypted = unprotect_secret(&encrypted).expect("unprotect");
        assert_eq!(decrypted, secret);

        // Idempotent on already-protected value
        assert_eq!(protect_secret(&encrypted).unwrap(), encrypted);
        // Legacy plaintext passthrough
        assert_eq!(unprotect_secret("legacy-plain").unwrap(), "legacy-plain");
        // Empty stays empty
        assert_eq!(protect_secret("").unwrap(), "");
        assert_eq!(unprotect_secret("").unwrap(), "");

        // Redaction
        let log_line = format!("Connection refused to rtmps://live.example.com/app/{secret} (errno 10054)");
        let redacted = redact_secret(&log_line, secret);
        assert!(!redacted.contains(secret));
        assert!(redacted.contains("rtmps://live.example.com/app/***"));
    }
}
