use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HotkeyConfig {
    pub capture_region: String,
    pub capture_fullscreen: String,
    pub capture_ocr: String,
    pub capture_scroll: String,
    pub capture_color: String,
    pub record_toggle: String,
    pub pin_last: String,
}

impl Default for HotkeyConfig {
    fn default() -> Self {
        Self {
            capture_region: "Ctrl+Shift+A".to_string(),
            capture_fullscreen: "Ctrl+Shift+F".to_string(),
            capture_ocr: "Ctrl+Shift+O".to_string(),
            capture_scroll: "Ctrl+Shift+S".to_string(),
            capture_color: "Ctrl+Shift+C".to_string(),
            record_toggle: "Ctrl+Shift+R".to_string(),
            pin_last: "Ctrl+Shift+P".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RecorderSettings {
    pub fps: u32,
    pub encoder: String, // "auto" | "h264_nvenc" | "hevc_nvenc" | "av1_nvenc" | "h264_qsv" | "h264_amf" | "libx264"
    pub quality_cq: u32,
    pub format: String, // "mp4" | "webm"
    pub capture_system_audio: bool,
    pub capture_microphone: bool,
    pub mic_device: Option<String>,
    pub show_webcam: bool,
    pub webcam_shape: String, // "circle" | "squircle" | "rounded"
    pub show_click_effects: bool,
    pub show_keystrokes: bool,
    pub hide_hud_from_capture: bool,
}

impl Default for RecorderSettings {
    fn default() -> Self {
        Self {
            fps: 60,
            encoder: "auto".to_string(),
            quality_cq: 20,
            format: "mp4".to_string(),
            capture_system_audio: true,
            capture_microphone: true,
            mic_device: None,
            show_webcam: false,
            webcam_shape: "circle".to_string(),
            show_click_effects: true,
            show_keystrokes: false,
            hide_hud_from_capture: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OcrSettings {
    pub engine: String,   // "ppocr-onnx" | "winrt"
    pub language: String, // "vi-en" | "cjk-en" | "en"
    pub auto_copy: bool,
    pub auto_index_captures: bool,
    pub preserve_code_indent: bool,
}

impl Default for OcrSettings {
    fn default() -> Self {
        Self {
            engine: "ppocr-onnx".to_string(),
            language: "vi-en".to_string(),
            auto_copy: true,
            auto_index_captures: true,
            preserve_code_indent: true,
        }
    }
}

fn default_false() -> bool {
    false
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppSettings {
    pub language: String, // "vi" | "en"
    pub save_dir: String,
    pub file_name_template: String,
    pub image_format: String, // "png" | "jpg" | "webp"
    pub auto_copy_screenshot: bool,
    pub open_studio_after_capture: bool,
    pub glass_alpha: u8,      // 140..245
    pub accent_theme: String, // "aurora-glass" | "cyber-cyan" | "quantum-violet" | "titanium-gold"
    pub theme_mode: String,   // "dark" | "light" | "system"
    #[serde(default = "default_false")]
    pub ui_theme_v2_migrated: bool,
    pub launch_at_startup: bool,
    pub minimize_to_tray: bool,
    pub auto_check_updates: bool,
    pub skipped_update_version: Option<String>,
    pub delay_seconds: u32,
    pub hotkeys: HotkeyConfig,
    pub recorder: RecorderSettings,
    pub ocr: OcrSettings,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            language: "vi".to_string(),
            save_dir: String::new(),
            file_name_template: "MinCapture_{YYYY}-{MM}-{DD}_{HH}-{mm}-{ss}".to_string(),
            image_format: "png".to_string(),
            auto_copy_screenshot: true,
            open_studio_after_capture: true,
            glass_alpha: 214,
            accent_theme: "cyber-cyan".to_string(),
            theme_mode: "dark".to_string(),
            ui_theme_v2_migrated: true,
            launch_at_startup: false,
            minimize_to_tray: true,
            auto_check_updates: true,
            skipped_update_version: None,
            delay_seconds: 0,
            hotkeys: HotkeyConfig::default(),
            recorder: RecorderSettings::default(),
            ocr: OcrSettings::default(),
        }
    }
}

impl AppSettings {
    pub fn default_with_dir(save_dir: &Path) -> Self {
        Self {
            save_dir: save_dir.to_string_lossy().to_string(),
            ..Self::default()
        }
    }

    pub fn validate_and_clamp(&mut self, fallback_save_dir: &Path) -> Result<(), String> {
        self.glass_alpha = self.glass_alpha.clamp(140, 245);
        self.delay_seconds = self.delay_seconds.min(30);
        self.recorder.fps = self.recorder.fps.clamp(15, 120);
        self.recorder.quality_cq = self.recorder.quality_cq.clamp(12, 35);
        if self.language != "en" {
            self.language = "vi".to_string();
        }
        if !matches!(self.image_format.as_str(), "png" | "jpg" | "webp") {
            self.image_format = "png".to_string();
        }
        if !matches!(self.recorder.format.as_str(), "mp4" | "mkv" | "webm") {
            self.recorder.format = "mp4".to_string();
        }
        if !matches!(
            self.accent_theme.as_str(),
            "aurora-glass" | "cyber-cyan" | "quantum-violet" | "titanium-gold" | "dark" | "light" | "system"
        ) {
            self.accent_theme = "aurora-glass".to_string();
        }
        if !matches!(self.theme_mode.as_str(), "dark" | "light" | "system") {
            self.theme_mode = "dark".to_string();
        }
        if !matches!(self.ocr.engine.as_str(), "ppocr-onnx" | "winrt" | "auto") {
            self.ocr.engine = "ppocr-onnx".to_string();
        }
        if !matches!(self.ocr.language.as_str(), "vi-en" | "vi" | "en" | "cjk-en") {
            self.ocr.language = "vi-en".to_string();
        }
        if !matches!(
            self.recorder.webcam_shape.as_str(),
            "circle" | "squircle" | "rounded"
        ) {
            self.recorder.webcam_shape = "circle".to_string();
        }
        if !matches!(
            self.recorder.encoder.as_str(),
            "auto" | "h264_nvenc" | "hevc_nvenc" | "av1_nvenc" | "h264_qsv" | "h264_amf" | "libx264"
        ) {
            self.recorder.encoder = "auto".to_string();
        }
        if self.file_name_template.trim().is_empty() {
            self.file_name_template = "MinCapture_{YYYY}-{MM}-{DD}_{HH}-{mm}-{ss}".to_string();
        }
        if self.save_dir.trim().is_empty() {
            self.save_dir = fallback_save_dir.to_string_lossy().to_string();
        }
        let dir = Path::new(&self.save_dir);
        if dir.exists() && !dir.is_dir() {
            return Err(format!("Save path is not a directory: {}", self.save_dir));
        }
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("Cannot create or access save folder '{}': {e}", self.save_dir))?;
        Ok(())
    }

    pub fn load_or_default(path: &Path, default_save_dir: &Path) -> Self {
        if let Ok(raw) = std::fs::read_to_string(path) {
            match serde_json::from_str::<AppSettings>(&raw) {
                Ok(mut parsed) => {
                    if parsed.save_dir.trim().is_empty() {
                        parsed.save_dir = default_save_dir.to_string_lossy().to_string();
                    }
                    if !parsed.ui_theme_v2_migrated {
                        if parsed.accent_theme == "quantum-violet" || parsed.accent_theme.is_empty() {
                            parsed.accent_theme = "cyber-cyan".to_string();
                        }
                        parsed.ui_theme_v2_migrated = true;
                        let _ = parsed.save(path);
                    }
                    if parsed.validate_and_clamp(default_save_dir).is_err() {
                        parsed.save_dir = default_save_dir.to_string_lossy().to_string();
                        let _ = parsed.validate_and_clamp(default_save_dir);
                    }
                    return parsed;
                }
                Err(err) => {
                    tracing::warn!(
                        "Corrupted settings.json ({err}); backing up before restoring defaults"
                    );
                    let backup = path.with_extension("json.corrupt.bak");
                    let _ = std::fs::copy(path, &backup);
                }
            }
        }
        let defaults = Self::default_with_dir(default_save_dir);
        let _ = defaults.save(path);
        defaults
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        let unique = &uuid::Uuid::new_v4().simple().to_string()[..8];
        let tmp = path.with_extension(format!("json.{unique}.tmp"));
        if let Err(e) = std::fs::write(&tmp, &json) {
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
        if std::fs::rename(&tmp, path).is_err() {
            let cp = std::fs::copy(&tmp, path);
            let _ = std::fs::remove_file(&tmp);
            cp.map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_settings_json_preserves_existing_values_without_reset() {
        let partial = r#"{ "language": "en", "glassAlpha": 180, "minimizeToTray": false }"#;
        let parsed: AppSettings = serde_json::from_str(partial).expect("deserialize partial");
        assert_eq!(parsed.language, "en");
        assert_eq!(parsed.glass_alpha, 180);
        assert!(!parsed.minimize_to_tray);
        assert!(parsed.auto_check_updates);
        assert_eq!(parsed.skipped_update_version, None);
        assert_eq!(parsed.image_format, "png");
        assert_eq!(parsed.theme_mode, "dark");
        assert_eq!(parsed.hotkeys.capture_region, "Ctrl+Shift+A");
    }

    #[test]
    fn theme_mode_validates_and_preserves_dark_light_system() {
        let dir = std::env::temp_dir().join(format!("mincapture_theme_test_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();

        let mut light: AppSettings = serde_json::from_str(r#"{ "themeMode": "light" }"#).unwrap();
        light.validate_and_clamp(&dir).unwrap();
        assert_eq!(light.theme_mode, "light");

        let mut system: AppSettings = serde_json::from_str(r#"{ "themeMode": "system" }"#).unwrap();
        system.validate_and_clamp(&dir).unwrap();
        assert_eq!(system.theme_mode, "system");

        let mut invalid: AppSettings = serde_json::from_str(r#"{ "themeMode": "neon" }"#).unwrap();
        invalid.validate_and_clamp(&dir).unwrap();
        assert_eq!(invalid.theme_mode, "dark");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn settings_v2_migration_and_clamping_work_cleanly() {
        let dir = std::env::temp_dir().join(format!("mincapture_settings_test_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");

        // Legacy v1 file lacks `uiThemeV2Migrated` and uses "cyan" + out-of-range FPS/CQ
        let legacy = r#"{ "accentTheme": "cyan", "recorder": { "fps": 240, "qualityCq": 5, "format": "mkv" } }"#;
        std::fs::write(&path, legacy).unwrap();

        let loaded = AppSettings::load_or_default(&path, &dir);
        assert!(loaded.ui_theme_v2_migrated);
        assert_eq!(loaded.accent_theme, "aurora-glass");
        assert_eq!(loaded.recorder.fps, 120);
        assert_eq!(loaded.recorder.quality_cq, 12);
        assert_eq!(loaded.recorder.format, "mkv");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
