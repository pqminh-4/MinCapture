use image::RgbaImage;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PixelColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub hex: String,
    #[serde(default)]
    pub rgb: String,
    #[serde(default)]
    pub hsl: String,
    #[serde(default)]
    pub oklch: String,
}

fn srgb_to_linear(c: f64) -> f64 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn format_hsl(r: u8, g: u8, b: u8) -> String {
    let rf = r as f64 / 255.0;
    let gf = g as f64 / 255.0;
    let bf = b as f64 / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let l = (max + min) * 0.5;
    let d = max - min;
    let (h, s) = if d.abs() < 1e-6 {
        (0.0, 0.0)
    } else {
        let s = d / (1.0 - (2.0 * l - 1.0).abs()).max(1e-6);
        let mut h = if (max - rf).abs() < 1e-6 {
            ((gf - bf) / d) % 6.0
        } else if (max - gf).abs() < 1e-6 {
            (bf - rf) / d + 2.0
        } else {
            (rf - gf) / d + 4.0
        };
        h *= 60.0;
        if h < 0.0 {
            h += 360.0;
        }
        (h, s)
    };
    format!(
        "hsl({}, {}%, {}%)",
        h.round() as i32,
        (s * 100.0).round() as i32,
        (l * 100.0).round() as i32
    )
}

fn format_oklch(r: u8, g: u8, b: u8) -> String {
    let lr = srgb_to_linear(r as f64 / 255.0);
    let lg = srgb_to_linear(g as f64 / 255.0);
    let lb = srgb_to_linear(b as f64 / 255.0);
    let l = (0.4122214708 * lr + 0.5363325363 * lg + 0.0514459929 * lb).cbrt();
    let m = (0.2119034982 * lr + 0.6806995451 * lg + 0.1073969566 * lb).cbrt();
    let s = (0.0883024619 * lr + 0.2817188376 * lg + 0.6299787005 * lb).cbrt();
    let ok_l = 0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s;
    let ok_a = 1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s;
    let ok_b = 0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s;
    let c = (ok_a * ok_a + ok_b * ok_b).sqrt();
    let mut h = ok_b.atan2(ok_a).to_degrees();
    if h < 0.0 {
        h += 360.0;
    }
    format!("oklch({:.1}% {:.3} {:.1})", (ok_l * 100.0).clamp(0.0, 100.0), c, h)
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
        rgb: format!("rgb({r}, {g}, {b})"),
        hsl: format_hsl(r, g, b),
        oklch: format_oklch(r, g, b),
    })
}

/// Offline QR & Barcode decoder powered by `rxing` (pure Rust ZXing port).
pub fn decode_qr_from_rgba(img: &RgbaImage) -> Option<String> {
    let (w, h) = img.dimensions();
    if w < 16 || h < 16 {
        return None;
    }
    let total_px = (w as usize).checked_mul(h as usize)?;

    // Composite alpha over white before converting to Luma8 so black-on-transparent PNG QR codes decode cleanly
    let mut luma = Vec::with_capacity(total_px);
    for px in img.pixels() {
        let [r, g, b, a] = px.0;
        let (cr, cg, cb) = if a == 255 {
            (r as u32, g as u32, b as u32)
        } else {
            let af = a as u32;
            let inv = 255 - af;
            (
                (r as u32 * af + 255 * inv + 127) / 255,
                (g as u32 * af + 255 * inv + 127) / 255,
                (b as u32 * af + 255 * inv + 127) / 255,
            )
        };
        let y = ((77 * cr + 150 * cg + 29 * cb) >> 8) as u8;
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
        assert_eq!(p0.rgb, "rgb(139, 92, 246)");
        assert!(p0.hsl.starts_with("hsl("));
        assert!(p0.oklch.starts_with("oklch("));
        let p1 = sample_pixel_rgba(&rgba, 2, 1, 1, 0).expect("p1");
        assert_eq!(p1.hex, "#E2C285");
    }
}
