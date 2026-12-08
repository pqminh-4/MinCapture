use image::RgbaImage;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PixelColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub hex: String,
}

pub fn sample_pixel_rgba(rgba: &[u8], width: u32, height: u32, x: u32, y: u32) -> Result<PixelColor, String> {
    if width == 0 || height == 0 {
        return Err("Empty frame".to_string());
    }
    let cx = x.min(width - 1);
    let cy = y.min(height - 1);
    let idx = ((cy as usize) * (width as usize) + (cx as usize)) * 4;
    if idx + 3 >= rgba.len() {
        return Err("Pixel out of bounds".to_string());
    }
    let r = rgba[idx];
    let g = rgba[idx + 1];
    let b = rgba[idx + 2];
    Ok(PixelColor {
        r,
        g,
        b,
        hex: format!("#{r:02X}{g:02X}{b:02X}"),
    })
}

/// Offline QR & Barcode decoder powered by `rxing` (pure Rust ZXing port).
pub fn decode_qr_from_rgba(img: &RgbaImage) -> Option<String> {
    let (w, h) = img.dimensions();
    if w < 16 || h < 16 {
        return None;
    }

    // Convert RGBA -> Luma8 for ZXing detection
    let mut luma = Vec::with_capacity((w * h) as usize);
    for px in img.pixels() {
        let [r, g, b, _] = px.0;
        let y = ((77 * r as u32 + 150 * g as u32 + 29 * b as u32) >> 8) as u8;
        luma.push(y);
    }

    if let Ok(result) = rxing::helpers::detect_in_luma(luma.clone(), w, h, None) {
        return Some(result.getText().to_string());
    }

    // Also try inverted polarity (dark-mode QR codes on Obsidian backgrounds!)
    let inverted: Vec<u8> = luma.into_iter().map(|v| 255u8.saturating_sub(v)).collect();
    if let Ok(result) = rxing::helpers::detect_in_luma(inverted, w, h, None) {
        return Some(result.getText().to_string());
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pixel_sampling_formats_hex_correctly() {
        let rgba = vec![139, 92, 246, 255, 226, 194, 133, 255];
        let p0 = sample_pixel_rgba(&rgba, 2, 1, 0, 0).expect("p0");
        assert_eq!(p0.hex, "#8B5CF6");
        let p1 = sample_pixel_rgba(&rgba, 2, 1, 1, 0).expect("p1");
        assert_eq!(p1.hex, "#E2C285");
    }
}
