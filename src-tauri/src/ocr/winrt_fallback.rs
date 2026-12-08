use image::{imageops::FilterType, RgbaImage};

use crate::ocr::{postprocess, OcrResult, OcrTextBlock};

#[cfg(target_os = "windows")]
pub fn available_languages() -> Vec<String> {
    use windows::Media::Ocr::OcrEngine;
    let Ok(langs) = OcrEngine::AvailableRecognizerLanguages() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if let Ok(len) = langs.Size() {
        for i in 0..len {
            if let Ok(lang) = langs.GetAt(i) {
                if let Ok(tag) = lang.LanguageTag() {
                    out.push(tag.to_string());
                }
            }
        }
    }
    out
}

#[cfg(not(target_os = "windows"))]
pub fn available_languages() -> Vec<String> {
    Vec::new()
}

/// Native Windows 11 `Windows.Media.Ocr` engine — zero external downloads required,
/// acts as an instantaneous built-in fallback when ONNX models haven't been installed yet.
#[cfg(target_os = "windows")]
pub fn recognize_with_winrt(
    img: &RgbaImage,
    preserve_code_indent: bool,
) -> Result<OcrResult, String> {
    use std::time::Instant;
    use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap};
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::Streams::DataWriter;

    let started = Instant::now();
    let (orig_w, orig_h) = img.dimensions();
    if orig_w == 0 || orig_h == 0 {
        return Err("Empty image for OCR".to_string());
    }

    // Try user profile languages first; if machine only has e.g. vi-VN (no Microsoft WinRT OCR pack),
    // automatically fall back to the first available installed recognizer language (typically en-US).
    let engine = OcrEngine::TryCreateFromUserProfileLanguages()
        .or_else(|_| {
            let langs = OcrEngine::AvailableRecognizerLanguages()?;
            let count = langs.Size()?;
            // Prefer English if present, else any available pack
            let mut fallback_lang = None;
            for i in 0..count {
                if let Ok(lang) = langs.GetAt(i) {
                    if let Ok(tag) = lang.LanguageTag() {
                        if tag.to_string().to_ascii_lowercase().starts_with("en") {
                            return OcrEngine::TryCreateFromLanguage(&lang);
                        }
                    }
                    if fallback_lang.is_none() {
                        fallback_lang = Some(lang);
                    }
                }
            }
            if let Some(lang) = fallback_lang {
                OcrEngine::TryCreateFromLanguage(&lang)
            } else {
                Err(windows::core::Error::from_win32())
            }
        })
        .map_err(|e| format!("WinRT OcrEngine unavailable: {e}"))?;

    // Honor OcrEngine::MaxImageDimension() (~2600px) so 4K & scroll screenshots never fail!
    let max_dim = OcrEngine::MaxImageDimension().unwrap_or(2500).max(512);
    let (work_img, scale_back) = if orig_w > max_dim || orig_h > max_dim {
        let ratio = (max_dim as f32 / orig_w as f32).min(max_dim as f32 / orig_h as f32);
        let nw = ((orig_w as f32 * ratio).floor() as u32).clamp(1, max_dim);
        let nh = ((orig_h as f32 * ratio).floor() as u32).clamp(1, max_dim);
        let resized = image::imageops::resize(img, nw, nh, FilterType::Triangle);
        (std::borrow::Cow::Owned(resized), 1.0 / ratio)
    } else {
        (std::borrow::Cow::Borrowed(img), 1.0_f32)
    };

    let (w, h) = work_img.dimensions();
    // SoftwareBitmap expects BGRA8 premultiplied — properly premultiply RGB by alpha
    let mut bgra = Vec::with_capacity((w as usize) * (h as usize) * 4);
    for px in work_img.pixels() {
        let [r, g, b, a] = px.0;
        if a == 255 {
            bgra.push(b);
            bgra.push(g);
            bgra.push(r);
            bgra.push(255);
        } else {
            let af = a as u16;
            bgra.push(((b as u16 * af + 127) / 255) as u8);
            bgra.push(((g as u16 * af + 127) / 255) as u8);
            bgra.push(((r as u16 * af + 127) / 255) as u8);
            bgra.push(a);
        }
    }

    let writer = DataWriter::new().map_err(|e| e.to_string())?;
    writer.WriteBytes(&bgra).map_err(|e| e.to_string())?;
    let buffer = writer.DetachBuffer().map_err(|e| e.to_string())?;

    let bitmap = SoftwareBitmap::CreateCopyWithAlphaFromBuffer(
        &buffer,
        BitmapPixelFormat::Bgra8,
        w as i32,
        h as i32,
        BitmapAlphaMode::Premultiplied,
    )
    .map_err(|e| format!("SoftwareBitmap create error: {e}"))?;

    let async_op = engine
        .RecognizeAsync(&bitmap)
        .map_err(|e| format!("WinRT RecognizeAsync failed: {e}"))?;
    let result = async_op
        .get()
        .map_err(|e| format!("WinRT OCR await failed: {e}"))?;

    let mut blocks = Vec::new();
    if let Ok(lines) = result.Lines() {
        let line_count = lines.Size().unwrap_or(0);
        for i in 0..line_count {
            if let Ok(line) = lines.GetAt(i) {
                let text = line.Text().map(|s| s.to_string()).unwrap_or_default();
                if text.trim().is_empty() {
                    continue;
                }
                let mut min_x = f32::INFINITY;
                let mut min_y = f32::INFINITY;
                let mut max_x = 0.0_f32;
                let mut max_y = 0.0_f32;
                if let Ok(words) = line.Words() {
                    let wc = words.Size().unwrap_or(0);
                    for j in 0..wc {
                        if let Ok(word) = words.GetAt(j) {
                            if let Ok(rect) = word.BoundingRect() {
                                min_x = min_x.min(rect.X);
                                min_y = min_y.min(rect.Y);
                                max_x = max_x.max(rect.X + rect.Width);
                                max_y = max_y.max(rect.Y + rect.Height);
                            }
                        }
                    }
                }
                if !min_x.is_finite() {
                    min_x = 0.0;
                    min_y = 0.0;
                    max_x = w as f32;
                    max_y = 20.0;
                }
                let ox1 = (min_x * scale_back).clamp(0.0, orig_w as f32);
                let oy1 = (min_y * scale_back).clamp(0.0, orig_h as f32);
                let ox2 = (max_x * scale_back).clamp(ox1 + 1.0, orig_w as f32);
                let oy2 = (max_y * scale_back).clamp(oy1 + 1.0, orig_h as f32);
                let bw = (ox2 - ox1).max(1.0);
                let bh = (oy2 - oy1).max(1.0);
                blocks.push(OcrTextBlock {
                    text,
                    confidence: 0.95,
                    polygon: [[ox1, oy1], [ox2, oy1], [ox2, oy2], [ox1, oy2]],
                    bbox: [ox1, oy1, bw, bh],
                });
            }
        }
    }

    let full_text = if blocks.is_empty() {
        result.Text().map(|s| s.to_string()).unwrap_or_default()
    } else {
        postprocess::reconstruct_layout(&mut blocks, preserve_code_indent)
    };

    let lang_tag = engine
        .RecognizerLanguage()
        .and_then(|l| l.LanguageTag())
        .map(|s| s.to_string())
        .unwrap_or_else(|_| "en-US".to_string());

    Ok(OcrResult {
        full_text,
        blocks,
        elapsed_ms: started.elapsed().as_millis() as u64,
        engine: "winrt-ocr".to_string(),
        language: lang_tag,
    })
}

#[cfg(not(target_os = "windows"))]
pub fn recognize_with_winrt(
    _img: &RgbaImage,
    _preserve_code_indent: bool,
) -> Result<OcrResult, String> {
    Err("WinRT OCR is only available on Windows".to_string())
}
