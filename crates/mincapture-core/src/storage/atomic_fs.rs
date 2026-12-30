//! Crash-safe atomic file persistence helpers for Windows and cross-platform targets.

use std::path::Path;

/// Atomically writes `bytes` to `path` using a unique temporary sibling file and
/// Windows `MoveFileExW(MOVEFILE_REPLACE_EXISTING)` (falling back to `rename`/`copy` if needed).
pub fn write_file_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }

    let unique = &uuid::Uuid::new_v4().simple().to_string()[..8];
    let tmp = match path.extension().and_then(|e| e.to_str()) {
        Some(ext) if !ext.is_empty() => path.with_extension(format!("{ext}.{unique}.tmp")),
        _ => path.with_extension(format!("{unique}.tmp")),
    };

    if let Err(e) = std::fs::write(&tmp, bytes) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.to_string());
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows::core::PCWSTR;
        use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_REPLACE_EXISTING};

        let src_w: Vec<u16> = tmp.as_os_str().encode_wide().chain(Some(0)).collect();
        let dst_w: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        if unsafe {
            MoveFileExW(
                PCWSTR(src_w.as_ptr()),
                PCWSTR(dst_w.as_ptr()),
                MOVEFILE_REPLACE_EXISTING,
            )
        }
        .is_ok()
        {
            return Ok(());
        }
    }

    if std::fs::rename(&tmp, path).is_ok() {
        return Ok(());
    }
    let cp = std::fs::copy(&tmp, path);
    let _ = std::fs::remove_file(&tmp);
    cp.map(|_| ()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_write_creates_and_replaces_without_leaving_temp_files() {
        let dir = std::env::temp_dir().join(format!("mincapture_atomic_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("project.json");

        write_file_atomic(&file, b"{\"v\":1}").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{\"v\":1}");

        write_file_atomic(&file, b"{\"v\":2}").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{\"v\":2}");

        let remaining: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(remaining, vec!["project.json".to_string()]);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
