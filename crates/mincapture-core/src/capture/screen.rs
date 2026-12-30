use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use chrono::Local;
use image::codecs::png::{CompressionType, FilterType as PngFilterType, PngEncoder};
use image::{imageops::FilterType, ColorType, ImageEncoder, ImageFormat, RgbaImage};
use uuid::Uuid;

use crate::platform::windows_info::{enumerate_visible_windows, get_virtual_desktop_bounds};
use crate::state::{CachedCaptureSession, MonitorInfo};
use crate::storage::db::CaptureRecord;

/// Encodes an RGBA8 image into an uncompressed 32-bit BGRA BMP buffer (top-down) in milliseconds.
/// Zero compression overhead makes `mincapture://session/{id}/frame.bmp` load nearly instantaneously.
pub fn encode_fast_bmp_rgba(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let Some(pixel_bytes) = (width as usize)
        .checked_mul(height as usize)
        .and_then(|p| p.checked_mul(4))
    else {
        return Vec::new();
    };
    if width == 0 || height == 0 || rgba.len() < pixel_bytes {
        return Vec::new();
    }
    let file_size = 54 + pixel_bytes;
    let mut out = Vec::with_capacity(file_size);

    // BITMAPFILEHEADER (14 bytes)
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(file_size as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&54u32.to_le_bytes());

    // BITMAPINFOHEADER (40 bytes) — negative height means top-down scanlines
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(width as i32).to_le_bytes());
    out.extend_from_slice(&(height as i32).wrapping_neg().to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // planes
    out.extend_from_slice(&32u16.to_le_bytes()); // bpp
    out.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    out.extend_from_slice(&(pixel_bytes as u32).to_le_bytes());
    out.extend_from_slice(&2835i32.to_le_bytes());
    out.extend_from_slice(&2835i32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());

    // Convert RGBA -> BGRA
    for chunk in rgba[..pixel_bytes].as_chunks::<4>().0 {
        out.push(chunk[2]);
        out.push(chunk[1]);
        out.push(chunk[0]);
        out.push(255);
    }

    out
}

pub fn capture_virtual_desktop(mode: &str) -> Result<CachedCaptureSession, String> {
    let xcap_monitors =
        xcap::Monitor::all().map_err(|e| format!("Monitor enumeration failed: {e}"))?;
    if xcap_monitors.is_empty() {
        return Err("No display monitors detected".to_string());
    }

    let mut captured_parts: Vec<(MonitorInfo, RgbaImage)> = Vec::with_capacity(xcap_monitors.len());
    let mut min_x = i32::MAX;
    let mut min_y = i32::MAX;
    let mut max_x = i32::MIN;
    let mut max_y = i32::MIN;

    for mon in xcap_monitors {
        let img = mon
            .capture_image()
            .map_err(|e| format!("Failed capturing monitor: {e}"))?;
        let mx = mon.x().unwrap_or(0);
        let my = mon.y().unwrap_or(0);
        let mw = img.width();
        let mh = img.height();

        min_x = min_x.min(mx);
        min_y = min_y.min(my);
        max_x = max_x.max(mx + mw as i32);
        max_y = max_y.max(my + mh as i32);

        let info = MonitorInfo {
            id: mon.id().unwrap_or(0),
            name: mon.name().unwrap_or_else(|_| "Display".to_string()),
            x: mx,
            y: my,
            width: mw,
            height: mh,
            scale_factor: mon.scale_factor().unwrap_or(1.0),
            is_primary: mon.is_primary().unwrap_or(false),
        };
        captured_parts.push((info, img));
    }

    let (vx, vy, vw, vh) = get_virtual_desktop_bounds();
    let origin_x = min_x.min(vx);
    let origin_y = min_y.min(vy);
    let right_x = max_x.max(vx + vw);
    let bottom_y = max_y.max(vy + vh);
    let total_w = (right_x - origin_x).max(1) as u32;
    let total_h = (bottom_y - origin_y).max(1) as u32;

    let mut composite = RgbaImage::from_pixel(total_w, total_h, image::Rgba([6, 7, 10, 255]));
    let mut monitors = Vec::with_capacity(captured_parts.len());

    for (info, img) in captured_parts {
        let dst_x = (info.x - origin_x).max(0) as u32;
        let dst_y = (info.y - origin_y).max(0) as u32;
        let copy_w = img.width().min(total_w.saturating_sub(dst_x));
        let copy_h = img.height().min(total_h.saturating_sub(dst_y));
        if copy_w > 0 && copy_h > 0 {
            let src_raw = img.as_raw();
            let dst_raw = composite.as_mut();
            let src_stride = (img.width() * 4) as usize;
            let dst_stride = (total_w * 4) as usize;
            let row_bytes = (copy_w * 4) as usize;

            for row in 0..copy_h as usize {
                let s_off = row * src_stride;
                let d_off = ((dst_y as usize + row) * dst_stride) + (dst_x as usize * 4);
                dst_raw[d_off..d_off + row_bytes]
                    .copy_from_slice(&src_raw[s_off..s_off + row_bytes]);
            }
        }

        monitors.push(info);
    }

    let windows = enumerate_visible_windows();
    let rgba_vec = composite.into_raw();
    let bmp_bytes = encode_fast_bmp_rgba(total_w, total_h, &rgba_vec);

    Ok(CachedCaptureSession {
        id: Uuid::new_v4().to_string(),
        mode: mode.to_string(),
        virtual_x: origin_x,
        virtual_y: origin_y,
        width: total_w,
        height: total_h,
        rgba: Arc::new(rgba_vec),
        bmp_bytes: Arc::new(bmp_bytes),
        monitors,
        windows,
    })
}

/// Fast region-only capture for Scroll Capture: captures ONLY the monitor(s) intersecting
/// `(abs_x, abs_y, width, height)` with ZERO `EnumWindows` or BMP encoding overhead.
pub fn capture_region_fast(
    abs_x: i32,
    abs_y: i32,
    width: u32,
    height: u32,
) -> Result<RgbaImage, String> {
    if width == 0 || height == 0 {
        return Err("Invalid capture region".to_string());
    }
    let monitors = xcap::Monitor::all().map_err(|e| format!("Monitor enum failed: {e}"))?;
    let rx2 = abs_x + width as i32;
    let ry2 = abs_y + height as i32;

    let mut out = RgbaImage::from_pixel(width, height, image::Rgba([6, 7, 10, 255]));
    let mut hit_any = false;

    for mon in monitors {
        let mx = mon.x().unwrap_or(0);
        let my = mon.y().unwrap_or(0);
        let mw = mon.width().unwrap_or(0) as i32;
        let mh = mon.height().unwrap_or(0) as i32;
        if mw <= 0 || mh <= 0 {
            continue;
        }
        let ix1 = abs_x.max(mx);
        let iy1 = abs_y.max(my);
        let ix2 = rx2.min(mx + mw);
        let iy2 = ry2.min(my + mh);
        if ix2 <= ix1 || iy2 <= iy1 {
            continue;
        }

        let cw = (ix2 - ix1) as u32;
        let ch = (iy2 - iy1) as u32;
        let sx = (ix1 - mx) as u32;
        let sy = (iy1 - my) as u32;
        let dx = (ix1 - abs_x) as u32;
        let dy = (iy1 - abs_y) as u32;

        // Capture ONLY the intersecting sub-region via xcap::Monitor::capture_region (falls back cleanly)
        let (img, src_x, src_y) = match mon.capture_region(sx, sy, cw, ch) {
            Ok(sub) => (sub, 0u32, 0u32),
            Err(_) => {
                let full = mon
                    .capture_image()
                    .map_err(|e| format!("Failed capturing monitor region: {e}"))?;
                (full, sx, sy)
            }
        };

        let copy_w = cw
            .min(img.width().saturating_sub(src_x))
            .min(width.saturating_sub(dx));
        let copy_h = ch
            .min(img.height().saturating_sub(src_y))
            .min(height.saturating_sub(dy));
        if copy_w == 0 || copy_h == 0 {
            continue;
        }
        let src_raw = img.as_raw();
        let dst_raw = out.as_mut();
        let src_stride = (img.width() * 4) as usize;
        let dst_stride = (width * 4) as usize;
        let row_bytes = (copy_w * 4) as usize;

        for row in 0..copy_h as usize {
            let s_off = (src_y as usize + row) * src_stride + (src_x as usize * 4);
            let d_off = (dy as usize + row) * dst_stride + (dx as usize * 4);
            dst_raw[d_off..d_off + row_bytes].copy_from_slice(&src_raw[s_off..s_off + row_bytes]);
        }
        hit_any = true;
    }

    if !hit_any {
        return Err("Capture region outside all displays".to_string());
    }
    Ok(out)
}

pub fn list_monitors_info() -> Result<Vec<MonitorInfo>, String> {
    let xcap_monitors =
        xcap::Monitor::all().map_err(|e| format!("Monitor enumeration failed: {e}"))?;
    let mut list: Vec<MonitorInfo> = xcap_monitors
        .into_iter()
        .map(|mon| MonitorInfo {
            id: mon.id().unwrap_or(0),
            name: mon.name().unwrap_or_else(|_| "Display".to_string()),
            x: mon.x().unwrap_or(0),
            y: mon.y().unwrap_or(0),
            width: mon.width().unwrap_or(0),
            height: mon.height().unwrap_or(0),
            scale_factor: mon.scale_factor().unwrap_or(1.0),
            is_primary: mon.is_primary().unwrap_or(false),
        })
        .collect();

    list.sort_by_key(|m| (m.x, m.y, !m.is_primary));
    Ok(list)
}

pub fn capture_monitor_target(
    monitor_id: Option<u32>,
    capture_all: bool,
) -> Result<(RgbaImage, String), String> {
    let monitors = xcap::Monitor::all().map_err(|e| format!("Monitor enumeration failed: {e}"))?;
    if monitors.is_empty() {
        return Err("No display monitors detected".to_string());
    }

    if capture_all && monitors.len() > 1 {
        let mut parts: Vec<(i32, i32, RgbaImage)> = Vec::with_capacity(monitors.len());
        let mut min_x = i32::MAX;
        let mut min_y = i32::MAX;
        let mut max_x = i32::MIN;
        let mut max_y = i32::MIN;

        for mon in monitors {
            let img = mon
                .capture_image()
                .map_err(|e| format!("Failed capturing monitor: {e}"))?;
            let mx = mon.x().unwrap_or(0);
            let my = mon.y().unwrap_or(0);
            min_x = min_x.min(mx);
            min_y = min_y.min(my);
            max_x = max_x.max(mx + img.width() as i32);
            max_y = max_y.max(my + img.height() as i32);
            parts.push((mx, my, img));
        }

        let total_w = (max_x - min_x).max(1) as u32;
        let total_h = (max_y - min_y).max(1) as u32;
        let mut composite = RgbaImage::from_pixel(total_w, total_h, image::Rgba([6, 7, 10, 255]));
        let count = parts.len();

        for (mx, my, img) in parts {
            let dst_x = (mx - min_x).max(0) as u32;
            let dst_y = (my - min_y).max(0) as u32;
            let copy_w = img.width().min(total_w.saturating_sub(dst_x));
            let copy_h = img.height().min(total_h.saturating_sub(dst_y));

            let src_raw = img.as_raw();
            let dst_raw = composite.as_mut();
            let src_stride = (img.width() * 4) as usize;
            let dst_stride = (total_w * 4) as usize;
            let row_bytes = (copy_w * 4) as usize;

            for row in 0..copy_h as usize {
                let s_off = row * src_stride;
                let d_off = ((dst_y as usize + row) * dst_stride) + (dst_x as usize * 4);
                dst_raw[d_off..d_off + row_bytes]
                    .copy_from_slice(&src_raw[s_off..s_off + row_bytes]);
            }
        }

        return Ok((composite, format!("All Displays ({count})")));
    }

    if let Some(target_id) = monitor_id {
        if let Some(found) = monitors
            .iter()
            .find(|m| m.id().map(|id| id == target_id).unwrap_or(false))
        {
            let img = found
                .capture_image()
                .map_err(|e| format!("Monitor capture failed: {e}"))?;
            let label = found
                .name()
                .unwrap_or_else(|_| format!("Display {target_id}"));
            return Ok((img, label));
        }
    }

    let primary_idx = monitors
        .iter()
        .position(|m| m.is_primary().unwrap_or(false))
        .unwrap_or(0);
    let primary = &monitors[primary_idx];

    let label = primary
        .name()
        .unwrap_or_else(|_| "Primary Display".to_string());
    let img = primary
        .capture_image()
        .map_err(|e| format!("Primary capture failed: {e}"))?;
    Ok((img, label))
}

/// Crops an RGBA8 buffer accurately, clipping negative overhang properly (instead of shifting)
/// and validating buffer length to guarantee zero out-of-bounds panics.
pub fn crop_rgba_buffer(
    src_rgba: &[u8],
    src_w: u32,
    src_h: u32,
    x: i32,
    y: i32,
    w: u32,
    h: u32,
) -> Result<RgbaImage, String> {
    if src_w == 0 || src_h == 0 || w == 0 || h == 0 {
        return Err("Invalid crop dimensions".to_string());
    }
    let expected_len = (src_w as usize)
        .checked_mul(src_h as usize)
        .and_then(|p| p.checked_mul(4))
        .ok_or_else(|| "Source image dimensions overflow".to_string())?;
    if src_rgba.len() < expected_len {
        return Err("Source RGBA buffer shorter than declared dimensions".to_string());
    }

    // Properly clip negative origin overhang by intersecting [x..x+w] with [0..src_w]
    let x1 = (x as i64).max(0);
    let y1 = (y as i64).max(0);
    let x2 = (x as i64 + w as i64).min(src_w as i64).max(x1);
    let y2 = (y as i64 + h as i64).min(src_h as i64).max(y1);
    if x2 <= x1 || y2 <= y1 {
        return Err("Crop rectangle lies outside source image".to_string());
    }

    let sx = x1 as u32;
    let sy = y1 as u32;
    let cw = (x2 - x1) as u32;
    let ch = (y2 - y1) as u32;

    let mut out = vec![0u8; (cw as usize) * (ch as usize) * 4];
    let src_stride = (src_w * 4) as usize;
    let dst_stride = (cw * 4) as usize;

    for row in 0..ch as usize {
        let s_off = (sy as usize + row) * src_stride + (sx as usize * 4);
        let d_off = row * dst_stride;
        out[d_off..d_off + dst_stride].copy_from_slice(&src_rgba[s_off..s_off + dst_stride]);
    }

    RgbaImage::from_raw(cw, ch, out).ok_or_else(|| "Failed creating cropped RGBA buffer".to_string())
}

pub fn format_capture_filename(template: &str, ext: &str) -> String {
    let now = Local::now();
    let raw_stem = template
        .replace("{YYYY}", &now.format("%Y").to_string())
        .replace("{MM}", &now.format("%m").to_string())
        .replace("{DD}", &now.format("%d").to_string())
        .replace("{HH}", &now.format("%H").to_string())
        .replace("{mm}", &now.format("%M").to_string())
        .replace("{ss}", &now.format("%S").to_string());
    // Strip characters disallowed in Windows filenames/paths
    let safe_stem: String = raw_stem
        .chars()
        .map(|c| {
            if matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control()
            {
                '_'
            } else {
                c
            }
        })
        .collect();
    let stem = safe_stem.trim().trim_matches('.');
    let stem = if stem.is_empty() { "MinCapture" } else { stem };
    // Cap stem length for Windows MAX_PATH safety and use 8 hex chars (32-bit entropy)
    let stem_clipped: String = stem.chars().take(96).collect();
    let suffix = &Uuid::new_v4().simple().to_string()[..8];
    format!("{stem_clipped}_{suffix}.{ext}")
}

pub fn write_fast_png(path: &Path, img: &RgbaImage) -> Result<(), String> {
    let file = File::create(path).map_err(|e| format!("Failed creating PNG file: {e}"))?;
    let writer = BufWriter::with_capacity(256 * 1024, file);
    let encoder = PngEncoder::new_with_quality(writer, CompressionType::Fast, PngFilterType::Sub);
    encoder
        .write_image(img.as_raw(), img.width(), img.height(), ColorType::Rgba8.into())
        .map_err(|e| format!("Fast PNG encode failed: {e}"))
}

pub fn prepare_capture_record(
    img: &RgbaImage,
    save_dir: &Path,
    thumbs_dir: &Path,
    template: &str,
    image_format: &str,
    kind: &str,
    source_app: Option<String>,
) -> Result<(CaptureRecord, String), String> {
    std::fs::create_dir_all(save_dir).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(thumbs_dir).map_err(|e| e.to_string())?;

    let ext = match image_format.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" => "jpg",
        "webp" => "webp",
        _ => "png",
    };

    let filename = format_capture_filename(template, ext);
    let file_path: PathBuf = save_dir.join(&filename);
    let id = Uuid::new_v4().to_string();
    let thumb_path = thumbs_dir.join(format!("{id}.png"));
    let (w, h) = img.dimensions();
    let title = filename
        .strip_suffix(&format!(".{ext}"))
        .unwrap_or(&filename)
        .to_string();

    let record = CaptureRecord {
        id,
        kind: kind.to_string(),
        title,
        file_path: file_path.to_string_lossy().to_string(),
        thumb_path: Some(thumb_path.to_string_lossy().to_string()),
        width: w,
        height: h,
        duration_ms: None,
        file_size_bytes: 0,
        source_app,
        ocr_text: String::new(),
        ocr_blocks_json: None,
        tags: String::new(),
        is_favorite: false,
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    Ok((record, ext.to_string()))
}

fn replace_file_atomic(tmp_path: &Path, dest_path: &Path) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows::core::PCWSTR;
        use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_REPLACE_EXISTING};
        let src_w: Vec<u16> = tmp_path.as_os_str().encode_wide().chain(Some(0)).collect();
        let dst_w: Vec<u16> = dest_path.as_os_str().encode_wide().chain(Some(0)).collect();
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
    if std::fs::rename(tmp_path, dest_path).is_ok() {
        return Ok(());
    }
    let res = std::fs::copy(tmp_path, dest_path).map_err(|e| e.to_string());
    let _ = std::fs::remove_file(tmp_path);
    res.map(|_| ())
}

pub fn persist_primary_image_atomic(
    img: &RgbaImage,
    file_path: &Path,
    ext: &str,
) -> Result<u64, String> {
    let unique = &Uuid::new_v4().simple().to_string()[..8];
    let tmp_path = file_path.with_extension(format!("{ext}.{unique}.tmp"));
    let write_res = match ext {
        "jpg" | "jpeg" => {
            let (w, h) = img.dimensions();
            let mut rgb_raw = Vec::with_capacity((w as usize) * (h as usize) * 3);
            for px in img.pixels() {
                rgb_raw.push(px.0[0]);
                rgb_raw.push(px.0[1]);
                rgb_raw.push(px.0[2]);
            }
            image::RgbImage::from_raw(w, h, rgb_raw)
                .ok_or_else(|| "Failed converting RGBA to RGB for JPEG".to_string())
                .and_then(|rgb| {
                    rgb.save_with_format(&tmp_path, ImageFormat::Jpeg)
                        .map_err(|e| e.to_string())
                })
        }
        "webp" => img
            .save_with_format(&tmp_path, ImageFormat::WebP)
            .map_err(|e| e.to_string()),
        _ => write_fast_png(&tmp_path, img),
    };
    if let Err(err) = write_res {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err);
    }
    if let Err(err) = replace_file_atomic(&tmp_path, file_path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err);
    }
    Ok(std::fs::metadata(file_path).map(|m| m.len()).unwrap_or(0))
}

pub fn persist_thumbnail_atomic(img: &RgbaImage, tp: &Path) {
    let unique = &Uuid::new_v4().simple().to_string()[..8];
    let (w, h) = img.dimensions();
    let thumb_cow: std::borrow::Cow<'_, RgbaImage> = if w > 480 || h > 360 {
        let scale = (480.0 / w as f32).min(360.0 / h as f32);
        let tw = ((w as f32 * scale).round() as u32).max(1);
        let th = ((h as f32 * scale).round() as u32).max(1);
        std::borrow::Cow::Owned(image::imageops::resize(img, tw, th, FilterType::Triangle))
    } else {
        std::borrow::Cow::Borrowed(img)
    };
    let tmp_thumb = tp.with_extension(format!("png.{unique}.tmp"));
    if write_fast_png(&tmp_thumb, &thumb_cow).is_ok() {
        let _ = replace_file_atomic(&tmp_thumb, tp);
    } else {
        let _ = std::fs::remove_file(&tmp_thumb);
    }
}

pub fn persist_capture_files_atomic(
    img: &RgbaImage,
    file_path: &Path,
    thumb_path: Option<&Path>,
    ext: &str,
) -> Result<u64, String> {
    let size = persist_primary_image_atomic(img, file_path, ext)?;
    if let Some(tp) = thumb_path {
        persist_thumbnail_atomic(img, tp);
    }
    Ok(size)
}

pub fn save_rgba_as_capture(
    img: &RgbaImage,
    save_dir: &Path,
    thumbs_dir: &Path,
    template: &str,
    image_format: &str,
    kind: &str,
    source_app: Option<String>,
) -> Result<CaptureRecord, String> {
    let (mut record, ext) = prepare_capture_record(
        img,
        save_dir,
        thumbs_dir,
        template,
        image_format,
        kind,
        source_app,
    )?;

    let file_size = persist_capture_files_atomic(
        img,
        Path::new(&record.file_path),
        record.thumb_path.as_deref().map(Path::new),
        &ext,
    )?;
    record.file_size_bytes = file_size;
    Ok(record)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crop_and_fast_bmp_work_accurately() {
        let mut rgba = Vec::with_capacity(4 * 4 * 4);
        for y in 0..4u8 {
            for x in 0..4u8 {
                rgba.extend_from_slice(&[x * 40, y * 50, 200, 255]);
            }
        }
        let cropped = crop_rgba_buffer(&rgba, 4, 4, 1, 2, 2, 2).expect("crop");
        assert_eq!(cropped.dimensions(), (2, 2));
        assert_eq!(cropped.get_pixel(0, 0).0, [40, 100, 200, 255]);
        assert_eq!(cropped.get_pixel(1, 1).0, [80, 150, 200, 255]);

        // Negative origin clips overhang properly instead of shifting right
        let clipped = crop_rgba_buffer(&rgba, 4, 4, -1, 0, 3, 2).expect("neg clip");
        assert_eq!(clipped.dimensions(), (2, 2));
        assert_eq!(clipped.get_pixel(0, 0).0, [0, 0, 200, 255]);

        let bmp = encode_fast_bmp_rgba(2, 2, cropped.as_raw());
        assert_eq!(&bmp[0..2], b"BM");
        assert_eq!(bmp.len(), 54 + 2 * 2 * 4);
        assert_eq!(&bmp[54..58], &[200, 100, 40, 255]);
    }
}
