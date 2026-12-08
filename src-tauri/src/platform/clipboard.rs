use arboard::{Clipboard, ImageData};
use std::borrow::Cow;

pub fn copy_text_to_clipboard(text: &str) -> Result<(), String> {
    let mut clipboard = Clipboard::new().map_err(|e| format!("Clipboard open error: {e}"))?;
    clipboard
        .set_text(text.to_string())
        .map_err(|e| format!("Clipboard text write error: {e}"))
}

pub fn copy_rgba_to_clipboard(width: usize, height: usize, rgba: &[u8]) -> Result<(), String> {
    let mut clipboard = Clipboard::new().map_err(|e| format!("Clipboard open error: {e}"))?;
    let img = ImageData {
        width,
        height,
        bytes: Cow::Borrowed(rgba),
    };
    clipboard
        .set_image(img)
        .map_err(|e| format!("Clipboard image write error: {e}"))
}

pub fn copy_image_file_to_clipboard(path: &str) -> Result<(), String> {
    let img = image::open(path).map_err(|e| format!("Failed to open image {path}: {e}"))?;
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    copy_rgba_to_clipboard(w as usize, h as usize, rgba.as_raw())
}
