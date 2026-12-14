use image::RgbaImage;
use crate::events::{emit_event, EventSink};

use crate::capture::screen::capture_region_fast;

const MAX_STITCHED_HEIGHT: u32 = 24_000;

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ScrollProgressEvent {
    step: usize,
    max_frames: usize,
    total_height: u32,
}

/// Computes vertical overlap between `prev` and `next` using textured strip template matching,
/// scanning from smallest advance upward so uniform/blank regions NEVER over-advance.
/// Returns `Some(advance_y)` where `advance_y` is the number of new content rows revealed by `next`.
pub fn detect_vertical_advance(prev: &RgbaImage, next: &RgbaImage) -> Option<u32> {
    let (w, h) = prev.dimensions();
    if next.dimensions() != (w, h) || w < 32 || h < 48 {
        return None;
    }

    // Horizontal sampling margins (skip rightmost 24px scrollbar if wide enough)
    let x_start = (w as f32 * 0.06) as u32;
    let x_end = w.saturating_sub(if w > 120 { 24 } else { 4 }).max(x_start + 8);
    let x_step = ((x_end - x_start) / 96).max(1);

    let strip_h = (h / 6).clamp(20, 64);
    let footer_margin = (h as f32 * 0.08) as u32;
    let header_margin = (h as f32 * 0.08) as u32;
    let max_template_y = h.saturating_sub(footer_margin + strip_h);
    if max_template_y <= header_margin + 4 {
        return None;
    }

    let prev_raw = prev.as_raw();
    let next_raw = next.as_raw();
    let stride = (w * 4) as usize;

    let luma_at = |buf: &[u8], x: u32, y: u32| -> i32 {
        let i = (y as usize) * stride + (x as usize) * 4;
        (77 * buf[i] as i32 + 150 * buf[i + 1] as i32 + 29 * buf[i + 2] as i32) >> 8
    };

    // 1. Check if frames are virtually identical (reached bottom of scrollable container)
    let mut same_diff: u64 = 0;
    let mut same_cnt: u64 = 0;
    for y in (header_margin..h - footer_margin).step_by(4) {
        for x in (x_start..x_end).step_by(x_step as usize) {
            same_diff += (luma_at(prev_raw, x, y) - luma_at(next_raw, x, y)).unsigned_abs() as u64;
            same_cnt += 1;
        }
    }
    if same_cnt > 0 && (same_diff as f64 / same_cnt as f64) < 1.2 {
        return Some(0);
    }

    // 2. Pick a textured template strip starting near bottom (`max_template_y`), stepping upward
    //    if the bottom strip is a solid uniform background (fixes blank-band over-advance bug!).
    let strip_variance = |y0: u32| -> f64 {
        let mut sum: f64 = 0.0;
        let mut sq: f64 = 0.0;
        let mut cnt: u32 = 0;
        for dy in (0..strip_h).step_by(2) {
            for x in (x_start..x_end).step_by(x_step as usize) {
                let v = luma_at(prev_raw, x, y0 + dy) as f64;
                sum += v;
                sq += v * v;
                cnt += 1;
            }
        }
        if cnt == 0 {
            return 0.0;
        }
        let mean = sum / cnt as f64;
        (sq / cnt as f64 - mean * mean).max(0.0).sqrt()
    };

    let mut template_y = max_template_y;
    let mut chosen_std = strip_variance(template_y);
    // Keep at least 25% of viewport height above `template_y` so scroll offsets never fall out of range
    let min_probe_y = (header_margin + (h / 4).max(strip_h)).min(max_template_y);
    if chosen_std < 3.5 {
        // Search upward for a strip with real content/text variance
        let mut probe_y = max_template_y;
        while probe_y > min_probe_y {
            probe_y = probe_y.saturating_sub(strip_h / 2).max(min_probe_y);
            let s = strip_variance(probe_y);
            if s > chosen_std {
                chosen_std = s;
                template_y = probe_y;
            }
            if chosen_std >= 8.0 {
                break;
            }
        }
    }

    // If entire viewport is flat/uniform, cannot reliably match scroll offset
    if chosen_std < 1.5 {
        return None;
    }

    // 3. Scan from SMALLEST advance (cand_y = template_y - 1) down toward header_margin so ties
    //    always prefer the conservative smaller advance rather than jumping to max advance!
    let mut best_y = template_y;
    let mut best_mad = f64::MAX;

    for cand_y in (header_margin..template_y).rev() {
        let mut diff: u64 = 0;
        let mut cnt: u64 = 0;
        for dy in (0..strip_h).step_by(2) {
            let py = template_y + dy;
            let ny = cand_y + dy;
            for x in (x_start..x_end).step_by(x_step as usize) {
                diff += (luma_at(prev_raw, x, py) - luma_at(next_raw, x, ny)).unsigned_abs() as u64;
                cnt += 1;
            }
        }
        let mad = diff as f64 / cnt.max(1) as f64;
        if mad + 0.05 < best_mad {
            best_mad = mad;
            best_y = cand_y;
        }
    }

    if best_mad > 18.0 {
        return None;
    }

    let advance = template_y.saturating_sub(best_y);
    if advance == 0 {
        return Some(0);
    }
    Some(advance)
}

/// Checks if the bottom `footer_h` rows stayed fixed across two frames (sticky footer/status bar).
fn has_sticky_footer(prev: &RgbaImage, next: &RgbaImage, footer_h: u32) -> bool {
    let (w, h) = prev.dimensions();
    if footer_h < 4 || h <= footer_h * 2 {
        return false;
    }
    let stride = (w * 4) as usize;
    let p = prev.as_raw();
    let n = next.as_raw();
    let mut diff: u64 = 0;
    let mut cnt: u64 = 0;
    for y in (h - footer_h)..h {
        for x in (0..w).step_by(8) {
            let i = (y as usize) * stride + (x as usize) * 4;
            diff += (p[i] as i32 - n[i] as i32).unsigned_abs() as u64
                + (p[i + 1] as i32 - n[i + 1] as i32).unsigned_abs() as u64
                + (p[i + 2] as i32 - n[i + 2] as i32).unsigned_abs() as u64;
            cnt += 3;
        }
    }
    cnt > 0 && (diff as f64 / cnt as f64) < 2.0
}

/// Vertically stitches a sequence of equal-width viewport frames into one seamless tall RGBA image,
/// deduplicating sticky footers when detected and capping maximum output height.
pub fn stitch_frames_vertical(frames: &[RgbaImage]) -> Result<RgbaImage, String> {
    if frames.is_empty() {
        return Err("No frames to stitch".to_string());
    }
    if frames.len() == 1 {
        return Ok(frames[0].clone());
    }

    let (w, h) = frames[0].dimensions();
    let mut segments: Vec<(usize, u32)> = Vec::new();
    let mut total_h = h;
    let mut prev_idx = 0usize;

    for i in 1..frames.len() {
        if let Some(advance) = detect_vertical_advance(&frames[prev_idx], &frames[i]) {
            if advance > 0 && total_h.saturating_add(advance) <= MAX_STITCHED_HEIGHT {
                segments.push((i, advance));
                total_h += advance;
                prev_idx = i;
            }
        }
    }

    if segments.is_empty() {
        return Ok(frames[0].clone());
    }

    let footer_probe_h = (h as f32 * 0.08) as u32;
    let sticky_footer = has_sticky_footer(&frames[0], &frames[segments[0].0], footer_probe_h);
    let footer_skip = if sticky_footer { footer_probe_h } else { 0 };

    let mut out = RgbaImage::new(w, total_h);
    let stride = (w * 4) as usize;

    // Copy base frame 0
    out.as_mut()[..h as usize * stride].copy_from_slice(frames[0].as_raw());
    let mut cursor_y = h.saturating_sub(footer_skip);

    for (seg_pos, &(idx, advance)) in segments.iter().enumerate() {
        let frame = &frames[idx];
        let is_last = seg_pos + 1 == segments.len();
        let copy_rows = if is_last {
            advance + footer_skip
        } else {
            advance
        };
        let src_start_y = h.saturating_sub(advance + footer_skip);
        let feather = 6u32.min(advance).min(src_start_y);

        if feather > 0 && cursor_y >= feather {
            for f in 0..feather {
                let alpha = (f as f32 + 1.0) / (feather as f32 + 1.0);
                let out_y = cursor_y - feather + f;
                let src_y = src_start_y - feather + f;
                for x in 0..w {
                    let p_old = out.get_pixel(x, out_y).0;
                    let p_new = frame.get_pixel(x, src_y).0;
                    let blended = [
                        (p_old[0] as f32 * (1.0 - alpha) + p_new[0] as f32 * alpha).round() as u8,
                        (p_old[1] as f32 * (1.0 - alpha) + p_new[1] as f32 * alpha).round() as u8,
                        (p_old[2] as f32 * (1.0 - alpha) + p_new[2] as f32 * alpha).round() as u8,
                        255,
                    ];
                    out.put_pixel(x, out_y, image::Rgba(blended));
                }
            }
        }

        let out_raw = out.as_mut();
        let src_raw = frame.as_raw();
        let max_rows = copy_rows
            .min(h.saturating_sub(src_start_y))
            .min(total_h.saturating_sub(cursor_y));
        for row in 0..max_rows as usize {
            let s_off = (src_start_y as usize + row) * stride;
            let d_off = (cursor_y as usize + row) * stride;
            out_raw[d_off..d_off + stride].copy_from_slice(&src_raw[s_off..s_off + stride]);
        }
        cursor_y += advance;
    }

    Ok(out)
}

#[cfg(target_os = "windows")]
fn get_cursor_pos() -> Option<(i32, i32)> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut pt = POINT::default();
    if unsafe { GetCursorPos(&mut pt) }.is_ok() {
        Some((pt.x, pt.y))
    } else {
        None
    }
}

#[cfg(target_os = "windows")]
fn restore_cursor_pos(pos: Option<(i32, i32)>) {
    use windows::Win32::UI::WindowsAndMessaging::SetCursorPos;
    if let Some((x, y)) = pos {
        unsafe {
            let _ = SetCursorPos(x, y);
        }
    }
}

#[cfg(target_os = "windows")]
fn is_escape_pressed() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    unsafe { (GetAsyncKeyState(0x1B) as u16 & 0x8000) != 0 }
}

#[cfg(not(target_os = "windows"))]
fn get_cursor_pos() -> Option<(i32, i32)> {
    None
}
#[cfg(not(target_os = "windows"))]
fn restore_cursor_pos(_pos: Option<(i32, i32)>) {}
#[cfg(not(target_os = "windows"))]
fn is_escape_pressed() -> bool {
    false
}

#[cfg(target_os = "windows")]
fn send_scroll_wheel_at(abs_x: i32, abs_y: i32, notches: i32) -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_WHEEL, MOUSEINPUT,
    };
    use windows::Win32::UI::WindowsAndMessaging::SetCursorPos;

    unsafe {
        if SetCursorPos(abs_x, abs_y).is_err() {
            return false;
        }
        let input = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: 0,
                    dy: 0,
                    mouseData: (notches * 120) as u32,
                    dwFlags: MOUSEEVENTF_WHEEL,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        SendInput(&[input], std::mem::size_of::<INPUT>() as i32) == 1
    }
}

#[cfg(not(target_os = "windows"))]
fn send_scroll_wheel_at(_abs_x: i32, _abs_y: i32, _notches: i32) -> bool {
    false
}

struct CursorRestoreGuard(Option<(i32, i32)>);
impl Drop for CursorRestoreGuard {
    fn drop(&mut self) {
        restore_cursor_pos(self.0);
    }
}

#[allow(clippy::too_many_arguments)]
pub fn capture_scrolling_region(
    sink: Option<&EventSink>,
    abs_x: i32,
    abs_y: i32,
    width: u32,
    height: u32,
    max_frames: usize,
    step_delay_ms: u64,
) -> Result<RgbaImage, String> {
    let _cursor_guard = CursorRestoreGuard(get_cursor_pos());
    let limit = max_frames.clamp(2, 40);
    let mut frames: Vec<RgbaImage> = Vec::with_capacity(limit);
    // Park scroll cursor slightly away from center text/menus (near right-inner margin) to avoid hover tooltips
    let scroll_x = abs_x + ((width as f32 * 0.85) as i32).clamp(4, (width as i32).saturating_sub(28).max(4));
    let scroll_y = abs_y + (height as i32 / 2);
    // Scale wheel notches to capture height so short viewports (< 350px) keep overlap across frames
    let wheel_notches = if height < 320 {
        -1
    } else if height < 560 {
        -2
    } else {
        -3
    };
    let delay_ms = step_delay_ms.clamp(120, 800);
    let mut estimated_h = height;

    for step in 0..limit {
        if step > 0 && is_escape_pressed() {
            break;
        }

        let cropped = capture_region_fast(abs_x, abs_y, width, height)?;

        if let Some(prev) = frames.last() {
            match detect_vertical_advance(prev, &cropped) {
                Some(0) => break, // Reached bottom of scrollable container
                Some(adv) => {
                    estimated_h = estimated_h.saturating_add(adv);
                    frames.push(cropped);
                    if estimated_h >= MAX_STITCHED_HEIGHT {
                        break;
                    }
                }
                None => {
                    // Stop cleanly rather than corrupting the frame chain
                    break;
                }
            }
        } else {
            frames.push(cropped);
        }

        if let Some(s) = sink {
            emit_event(
                s,
                "mincapture://scroll-progress",
                &ScrollProgressEvent {
                    step: step + 1,
                    max_frames: limit,
                    total_height: estimated_h,
                },
            );
        }

        // Skip trailing scroll + sleep after the final frame
        if step + 1 >= limit {
            break;
        }

        if !send_scroll_wheel_at(scroll_x, scroll_y, wheel_notches) {
            tracing::warn!("Scroll wheel injection blocked (target window may be elevated/Admin)");
            break;
        }
        // Sleep in short slices so pressing Esc cancels promptly instead of waiting 800ms
        let mut waited = 0u64;
        while waited < delay_ms {
            if is_escape_pressed() {
                break;
            }
            let slice = (delay_ms - waited).min(40);
            std::thread::sleep(std::time::Duration::from_millis(slice));
            waited += slice;
        }
    }

    stitch_frames_vertical(&frames)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_long_canvas(w: u32, h: u32) -> RgbaImage {
        let mut img = RgbaImage::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let r = ((y * 7 + x * 3) % 251) as u8;
                let g = ((y * 13 + (x ^ y) * 5) % 241) as u8;
                let b = ((y * 19 + x * 11) % 239) as u8;
                img.put_pixel(x, y, image::Rgba([r, g, b, 255]));
            }
        }
        img
    }

    fn slice_view(long: &RgbaImage, top: u32, view_h: u32) -> RgbaImage {
        let w = long.width();
        let mut out = RgbaImage::new(w, view_h);
        for y in 0..view_h {
            for x in 0..w {
                out.put_pixel(x, y, *long.get_pixel(x, top + y));
            }
        }
        out
    }

    #[test]
    fn stitches_three_overlapping_frames_with_exact_height() {
        let long = make_long_canvas(160, 420);
        let f0 = slice_view(&long, 0, 200);
        let f1 = slice_view(&long, 60, 200);
        let f2 = slice_view(&long, 115, 200);

        let stitched = stitch_frames_vertical(&[f0, f1, f2]).expect("stitch");
        assert_eq!(stitched.width(), 160);
        assert_eq!(stitched.height(), 315); // 200 + 60 + 55
    }

    #[test]
    fn blank_uniform_frame_does_not_over_advance() {
        let blank1 = RgbaImage::from_pixel(160, 200, image::Rgba([20, 24, 32, 255]));
        let blank2 = RgbaImage::from_pixel(160, 200, image::Rgba([20, 24, 32, 255]));
        assert_eq!(detect_vertical_advance(&blank1, &blank2), Some(0));
    }
}
