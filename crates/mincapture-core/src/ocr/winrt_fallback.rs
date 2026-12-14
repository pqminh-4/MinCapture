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
    recognize_with_winrt_lang(img, preserve_code_indent, "vi-en")
}

/// Safe bounding-box scaling back into original image coordinates (guaranteed never to panic on edge rects).
#[allow(clippy::too_many_arguments)]
pub(crate) fn scale_winrt_box(
    min_x: f32,
    min_y: f32,
    max_x: f32,
    max_y: f32,
    scale_x: f32,
    scale_y: f32,
    orig_w: u32,
    orig_h: u32,
) -> (f32, f32, f32, f32) {
    let ow = orig_w.max(1) as f32;
    let oh = orig_h.max(1) as f32;
    let ox1 = (min_x * scale_x).clamp(0.0, (ow - 1.0).max(0.0));
    let oy1 = (min_y * scale_y).clamp(0.0, (oh - 1.0).max(0.0));
    let ox2 = (max_x * scale_x).clamp((ox1 + 1.0).min(ow), ow);
    let oy2 = (max_y * scale_y).clamp((oy1 + 1.0).min(oh), oh);
    (ox1, oy1, ox2, oy2)
}

#[cfg(target_os = "windows")]
pub fn recognize_with_winrt_lang(
    img: &RgbaImage,
    preserve_code_indent: bool,
    preferred_language: &str,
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

    let pick_engine = || -> Result<OcrEngine, String> {
        let pref = preferred_language.to_ascii_lowercase();
        if let Ok(langs) = OcrEngine::AvailableRecognizerLanguages() {
            let count = langs.Size().unwrap_or(0);
            let mut en_lang = None;
            let mut vi_lang = None;
            let mut first_lang = None;
            for i in 0..count {
                if let Ok(lang) = langs.GetAt(i) {
                    if let Ok(tag) = lang.LanguageTag() {
                        let tl = tag.to_string().to_ascii_lowercase();
                        if tl.starts_with("en") && en_lang.is_none() {
                            en_lang = Some(lang.clone());
                        } else if tl.starts_with("vi") && vi_lang.is_none() {
                            vi_lang = Some(lang.clone());
                        }
                    }
                    if first_lang.is_none() {
                        first_lang = Some(lang);
                    }
                }
            }
            if pref == "en" {
                if let Some(ref lang) = en_lang {
                    if let Ok(eng) = OcrEngine::TryCreateFromLanguage(lang) {
                        return Ok(eng);
                    }
                }
            } else if pref.starts_with("vi") {
                if let Some(ref lang) = vi_lang {
                    if let Ok(eng) = OcrEngine::TryCreateFromLanguage(lang) {
                        return Ok(eng);
                    }
                }
            }
            if let Ok(eng) = OcrEngine::TryCreateFromUserProfileLanguages() {
                return Ok(eng);
            }
            if let Some(ref lang) = en_lang.or(first_lang) {
                return OcrEngine::TryCreateFromLanguage(lang)
                    .map_err(|e| format!("WinRT OcrEngine creation failed: {e}"));
            }
            return Err("No Windows OCR language packs are installed on this system".to_string());
        }
        OcrEngine::TryCreateFromUserProfileLanguages()
            .map_err(|e| format!("WinRT OcrEngine unavailable: {e}"))
    };

    let engine = pick_engine()?;

    // Honor OcrEngine::MaxImageDimension() (~2600px) so 4K & scroll screenshots never fail!
    let max_dim = OcrEngine::MaxImageDimension().unwrap_or(2500).max(512);
    let work_img = if orig_w > max_dim || orig_h > max_dim {
        let ratio = (max_dim as f32 / orig_w as f32).min(max_dim as f32 / orig_h as f32);
        let nw = ((orig_w as f32 * ratio).floor() as u32).clamp(1, max_dim);
        let nh = ((orig_h as f32 * ratio).floor() as u32).clamp(1, max_dim);
        std::borrow::Cow::Owned(image::imageops::resize(img, nw, nh, FilterType::Triangle))
    } else {
        std::borrow::Cow::Borrowed(img)
    };

    let (w, h) = work_img.dimensions();
    let scale_x = orig_w as f32 / w.max(1) as f32;
    let scale_y = orig_h as f32 / h.max(1) as f32;

    // SoftwareBitmap expects BGRA8 premultiplied — composite alpha over white if transparent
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
            let inv = 255 - af;
            bgra.push(((b as u16 * af + 255 * inv + 127) / 255) as u8);
            bgra.push(((g as u16 * af + 255 * inv + 127) / 255) as u8);
            bgra.push(((r as u16 * af + 255 * inv + 127) / 255) as u8);
            bgra.push(255);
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
                let (ox1, oy1, ox2, oy2) =
                    scale_winrt_box(min_x, min_y, max_x, max_y, scale_x, scale_y, orig_w, orig_h);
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

#[cfg(not(target_os = "windows"))]
pub fn recognize_with_winrt_lang(
    _img: &RgbaImage,
    _preserve_code_indent: bool,
    _preferred_language: &str,
) -> Result<OcrResult, String> {
    Err("WinRT OCR is only available on Windows".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_winrt_box_never_panics_on_edge_coordinates() {
        // Previously panicked with clamp(ox1 + 1.0, orig_w) when ox1 > orig_w - 1.0!
        let (x1, y1, x2, y2) = scale_winrt_box(2500.0, 2500.0, 2500.5, 2500.5, 1.02, 1.02, 2500, 2500);
        assert!(x1 <= x2 && y1 <= y2);
        assert!(x2 <= 2500.0 && y2 <= 2500.0);

        let (ax1, ay1, ax2, ay2) = scale_winrt_box(0.5, 0.5, 1.0, 1.0, 1.0, 1.0, 1, 1);
        assert_eq!((ax1, ay1, ax2, ay2), (0.0, 0.0, 1.0, 1.0));
    }
}
