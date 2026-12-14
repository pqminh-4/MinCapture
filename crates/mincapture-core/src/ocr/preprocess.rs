use image::{imageops::FilterType, Rgba, RgbaImage};

/// Prepared detection input tensor along with coordinate reverse-mapping metadata.
pub struct DetPreprocessResult {
    pub tensor_data: Vec<f32>,
    pub tensor_w: usize,
    pub tensor_h: usize,
    pub pad_px: u32,
    pub upscale_factor: f32,
    pub working_image: RgbaImage,
}

/// Composites straight RGBA onto a white opaque background so dark text on transparent PNGs
/// stays legible instead of turning solid black.
#[inline]
fn composite_rgba_over_white(px: [u8; 4]) -> [u8; 3] {
    let [r, g, b, a] = px;
    if a == 255 {
        [r, g, b]
    } else {
        let af = a as u16;
        let inv = 255 - af;
        [
            ((r as u16 * af + 255 * inv + 127) / 255) as u8,
            ((g as u16 * af + 255 * inv + 127) / 255) as u8,
            ((b as u16 * af + 255 * inv + 127) / 255) as u8,
        ]
    }
}

/// Smartly upscales tight/small UI crops and pads edges with the dominant border color
/// so DBNet reliably detects thin UI fonts and edge characters.
pub fn prepare_detection_input(src: &RgbaImage) -> DetPreprocessResult {
    let (orig_w, orig_h) = src.dimensions();
    if orig_w == 0 || orig_h == 0 {
        let empty = RgbaImage::from_pixel(32, 32, Rgba([255, 255, 255, 255]));
        return DetPreprocessResult {
            tensor_data: vec![0.0; 3 * 32 * 32],
            tensor_w: 32,
            tensor_h: 32,
            pad_px: 0,
            upscale_factor: 1.0,
            working_image: empty,
        };
    }

    // Only upscale genuinely small snippets (avoid wasting Lanczos3 on wide banners >= 960px!)
    let upscale_factor: f32 = if orig_h < 140 && orig_w < 960 { 2.0 } else { 1.0 };
    let scaled: std::borrow::Cow<'_, RgbaImage> = if upscale_factor > 1.0 {
        let nw = ((orig_w as f32 * upscale_factor).round() as u32).max(1);
        let nh = ((orig_h as f32 * upscale_factor).round() as u32).max(1);
        std::borrow::Cow::Owned(image::imageops::resize(src, nw, nh, FilterType::Lanczos3))
    } else {
        std::borrow::Cow::Borrowed(src)
    };

    let border_bg = estimate_border_color(&scaled);
    let pad_px: u32 = 16;
    let work_w = scaled.width() + pad_px * 2;
    let work_h = scaled.height() + pad_px * 2;

    let mut working = RgbaImage::from_pixel(work_w, work_h, border_bg);
    image::imageops::overlay(&mut working, &*scaled, pad_px as i64, pad_px as i64);

    // Resize for DBNet: max side 1280 for sharper small UI fonts, dimensions multiples of 32
    let max_side = 1280.0_f32;
    let ratio = if work_w.max(work_h) as f32 > max_side {
        max_side / work_w.max(work_h) as f32
    } else {
        1.0
    };

    let target_w = (((work_w as f32 * ratio / 32.0).round() as usize).max(1)) * 32;
    let target_h = (((work_h as f32 * ratio / 32.0).round() as usize).max(1)) * 32;

    let resized = image::imageops::resize(
        &working,
        target_w as u32,
        target_h as u32,
        FilterType::Triangle,
    );

    // PaddleOCR DBNet normalization: BGR order, ImageNet mean/std
    let mean = [0.485_f32, 0.456_f32, 0.406_f32];
    let std = [0.229_f32, 0.224_f32, 0.225_f32];
    let plane = target_w * target_h;
    let mut data = vec![0.0_f32; 3 * plane];

    for y in 0..target_h {
        for x in 0..target_w {
            let [pr, pg, pb] = composite_rgba_over_white(resized.get_pixel(x as u32, y as u32).0);
            let b = (pb as f32 / 255.0 - mean[0]) / std[0];
            let g = (pg as f32 / 255.0 - mean[1]) / std[1];
            let r = (pr as f32 / 255.0 - mean[2]) / std[2];
            let idx = y * target_w + x;
            data[idx] = b;
            data[plane + idx] = g;
            data[2 * plane + idx] = r;
        }
    }

    DetPreprocessResult {
        tensor_data: data,
        tensor_w: target_w,
        tensor_h: target_h,
        pad_px,
        upscale_factor,
        working_image: working,
    }
}

/// Builds a PP-OCRv5 Recognition input tensor of shape `[1, 3, 48, W]` in BGR `[-1, 1]` range.
/// Preserves true aspect ratio even for thin 1-character crops (pads right instead of stretching).
pub fn prepare_recognition_crop(crop: &RgbaImage) -> (Vec<f32>, usize, usize) {
    let rec_h: usize = 48;
    let (cw, ch) = crop.dimensions();
    let ratio = (cw as f32 / ch.max(1) as f32).clamp(0.15, 45.0);
    let resized_w = ((rec_h as f32 * ratio).ceil() as usize).clamp(8, 2048);
    // Pad right up to >= 32 (multiple of 8) so thin glyphs like '1', 'I', '|' are never stretched 3x!
    let tensor_w = resized_w.max(32).div_ceil(8) * 8;

    let resized = image::imageops::resize(crop, resized_w as u32, rec_h as u32, FilterType::Lanczos3);

    let plane = rec_h * tensor_w;
    let mut data = vec![0.0_f32; 3 * plane]; // Right-padded with 0.0 (= mid-gray in [-1, 1])

    for y in 0..rec_h {
        for x in 0..resized_w {
            let [pr, pg, pb] = composite_rgba_over_white(resized.get_pixel(x as u32, y as u32).0);
            let b = (pb as f32 / 255.0 - 0.5) / 0.5;
            let g = (pg as f32 / 255.0 - 0.5) / 0.5;
            let r = (pr as f32 / 255.0 - 0.5) / 0.5;
            let idx = y * tensor_w + x;
            data[idx] = b;
            data[plane + idx] = g;
            data[2 * plane + idx] = r;
        }
    }

    (data, rec_h, tensor_w)
}

fn estimate_border_color(img: &RgbaImage) -> Rgba<u8> {
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return Rgba([10, 12, 18, 255]);
    }
    let mut sr: u64 = 0;
    let mut sg: u64 = 0;
    let mut sb: u64 = 0;
    let mut cnt: u64 = 0;

    for x in (0..w).step_by((w / 24).max(1) as usize) {
        for &y in &[0, h - 1] {
            let p = img.get_pixel(x, y).0;
            sr += p[0] as u64;
            sg += p[1] as u64;
            sb += p[2] as u64;
            cnt += 1;
        }
    }
    let c = cnt.max(1);
    Rgba([(sr / c) as u8, (sg / c) as u8, (sb / c) as u8, 255])
}
