use arboard::{Clipboard, ImageData};
use std::borrow::Cow;
use std::time::Duration;

fn with_clipboard_retry<F>(mut op: F) -> Result<(), String>
where
    F: FnMut(&mut Clipboard) -> Result<(), String>,
{
    let mut last_err = String::new();
    for attempt in 0..5 {
        match Clipboard::new() {
            Ok(mut cb) => match op(&mut cb) {
                Ok(()) => return Ok(()),
                Err(e) => last_err = e,
            },
            Err(e) => last_err = format!("Clipboard open error: {e}"),
        }
        if attempt < 4 {
            std::thread::sleep(Duration::from_millis(25 * (attempt as u64 + 1)));
        }
    }
    Err(last_err)
}

pub fn copy_text_to_clipboard(text: &str) -> Result<(), String> {
    with_clipboard_retry(|cb| {
        cb.set_text(text.to_string())
            .map_err(|e| format!("Clipboard text write error: {e}"))
    })
}

pub fn copy_rgba_to_clipboard(width: usize, height: usize, rgba: &[u8]) -> Result<(), String> {
    if width == 0 || height == 0 {
        return Err("Invalid zero-dimension image for clipboard".to_string());
    }
    let expected = width
        .checked_mul(height)
        .and_then(|p| p.checked_mul(4))
        .ok_or_else(|| "Clipboard image dimensions overflow".to_string())?;
    if rgba.len() < expected {
        return Err("Clipboard RGBA buffer shorter than declared dimensions".to_string());
    }
    let slice = &rgba[..expected];
    with_clipboard_retry(|cb| {
        let img = ImageData {
            width,
            height,
            bytes: Cow::Borrowed(slice),
        };
        cb.set_image(img)
            .map_err(|e| format!("Clipboard image write error: {e}"))
    })
}

pub fn copy_image_file_to_clipboard(path: &str) -> Result<(), String> {
    let img = image::open(path).map_err(|e| format!("Failed to open image {path}: {e}"))?;
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    copy_rgba_to_clipboard(w as usize, h as usize, rgba.as_raw())
}

pub fn read_rgba_from_clipboard() -> Result<image::RgbaImage, String> {
    let mut cb = Clipboard::new().map_err(|e| format!("Clipboard open error: {e}"))?;
    let img = cb
        .get_image()
        .map_err(|e| format!("No image found on clipboard: {e}"))?;
    let w = img.width as u32;
    let h = img.height as u32;
    if w == 0 || h == 0 {
        return Err("Clipboard image has zero dimensions".to_string());
    }
    image::RgbaImage::from_raw(w, h, img.bytes.into_owned())
        .ok_or_else(|| "Invalid RGBA buffer from clipboard".to_string())
}
