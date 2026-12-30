use std::collections::VecDeque;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use chrono::Local;

use crate::broadcast::dsp::{BROADCAST_CHANNELS, BROADCAST_SAMPLE_RATE};
use crate::broadcast::model::parse_hex_rgb;
use crate::broadcast::sources::FrameSlot;
use crate::recorder::probe::resolve_ffmpeg_binary;

#[cfg(target_os = "windows")]
use crate::recorder::probe::CREATE_NO_WINDOW;
#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

static BOLD_FONT_CACHE: OnceLock<Option<Vec<u8>>> = OnceLock::new();
static REGULAR_FONT_CACHE: OnceLock<Option<Vec<u8>>> = OnceLock::new();

pub fn load_image_rgba(path: &str) -> Option<(u32, u32, Vec<u8>)> {
    let img = image::open(path).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    Some((w, h, img.into_raw()))
}

/// Decodes static images asynchronously so large PNG/JPG files never stall the 60 FPS GPU compositor.
pub fn spawn_image_loader(path: String, slot: Arc<FrameSlot>, stop_flag: Arc<AtomicBool>) {
    std::thread::spawn(move || {
        if stop_flag.load(Ordering::Relaxed) {
            return;
        }
        if let Some((w, h, rgba)) = load_image_rgba(&path) {
            if !stop_flag.load(Ordering::Relaxed) {
                slot.publish(w, h, rgba);
            }
        }
    });
}

pub fn render_gradient_rgba(color_a: &str, color_b: &str, angle_deg: f32) -> (u32, u32, Vec<u8>) {
    let w = 256u32;
    let h = 256u32;
    let a = parse_hex_rgb(color_a);
    let b = parse_hex_rgb(color_b);
    let rad = angle_deg.to_radians();
    let dx = rad.cos();
    let dy = rad.sin();

    let mut buf = vec![0u8; (w as usize) * (h as usize) * 4];
    for y in 0..h {
        let ny = y as f32 / (h - 1) as f32 - 0.5;
        for x in 0..w {
            let nx = x as f32 / (w - 1) as f32 - 0.5;
            let t = (nx * dx + ny * dy + 0.5).clamp(0.0, 1.0);
            let r = ((a[0] * (1.0 - t) + b[0] * t) * 255.0).round() as u8;
            let g = ((a[1] * (1.0 - t) + b[1] * t) * 255.0).round() as u8;
            let bl = ((a[2] * (1.0 - t) + b[2] * t) * 255.0).round() as u8;
            let idx = ((y * w + x) * 4) as usize;
            buf[idx] = r;
            buf[idx + 1] = g;
            buf[idx + 2] = bl;
            buf[idx + 3] = 255;
        }
    }
    (w, h, buf)
}

fn load_system_font_bytes(bold: bool) -> Option<&'static [u8]> {
    let cell = if bold {
        &BOLD_FONT_CACHE
    } else {
        &REGULAR_FONT_CACHE
    };
    cell.get_or_init(|| {
        let sys_root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string());
        let fonts_dir = std::path::PathBuf::from(sys_root).join("Fonts");
        let candidates: &[&str] = if bold {
            &["segoeuib.ttf", "arialbd.ttf", "segoeui.ttf"]
        } else {
            &["segoeui.ttf", "arial.ttf", "consola.ttf"]
        };
        for file in candidates {
            if let Ok(bytes) = std::fs::read(fonts_dir.join(file)) {
                return Some(bytes);
            }
        }
        None
    })
    .as_deref()
}

/// Renders crisp multi-line Unicode (Vietnamese + English + live `{TIME}` / `{REC_TIMER}`) text
/// into an RGBA texture with cached TTF bytes and tabular digit spacing (zero horizontal jitter).
pub fn render_text_rgba(
    content: &str,
    font_size: f32,
    color_hex: &str,
    bg_hex: &str,
    bg_opacity: f32,
    bold: bool,
    rec_elapsed_ms: u64,
) -> Option<(u32, u32, Vec<u8>)> {
    let now_str = Local::now().format("%H:%M:%S").to_string();
    let rec_secs = rec_elapsed_ms / 1000;
    let rec_str = format!(
        "{:02}:{:02}:{:02}",
        rec_secs / 3600,
        (rec_secs % 3600) / 60,
        rec_secs % 60
    );
    let expanded = content
        .replace("{TIME}", &now_str)
        .replace("{REC_TIMER}", &rec_str);

    let font_bytes = load_system_font_bytes(bold)?;
    let font = FontRef::try_from_slice(font_bytes).ok()?;
    let scale = PxScale::from(font_size.clamp(16.0, 140.0));
    let scaled = font.as_scaled(scale);

    // Tabular digit advance ensures live clocks & REC timers never jitter or resize GPU textures
    let max_digit_adv = ('0'..='9')
        .map(|d| scaled.h_advance(font.glyph_id(d)))
        .fold(0.0_f32, f32::max);

    let lines: Vec<&str> = expanded.split('\n').collect();
    let line_height = (scaled.ascent() - scaled.descent()).ceil() as u32;
    let line_gap = ((font_size * 0.22).round() as u32).max(4);

    let measure_line = |line: &str| -> f32 {
        let mut pen_x = 0.0_f32;
        let mut prev_gid = None;
        for ch in line.chars() {
            let gid = font.glyph_id(ch);
            if ch.is_ascii_digit() {
                pen_x += max_digit_adv;
                prev_gid = None;
            } else {
                if let Some(prev) = prev_gid {
                    pen_x += scaled.kern(prev, gid);
                }
                pen_x += scaled.h_advance(gid);
                prev_gid = Some(gid);
            }
        }
        pen_x
    };

    let max_line_w = lines
        .iter()
        .map(|l| measure_line(l))
        .fold(0.0_f32, f32::max);

    let pad_x = 28u32;
    let pad_y = 18u32;
    let w = (max_line_w.ceil() as u32 + pad_x * 2).clamp(120, 2048);
    let total_text_h = line_height * (lines.len().max(1) as u32)
        + line_gap * (lines.len().saturating_sub(1) as u32);
    let h = (total_text_h + pad_y * 2).clamp(48, 1024);

    let bg_rgb = parse_hex_rgb(bg_hex);
    let bg_a = (bg_opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
    let bg_px = [
        (bg_rgb[0] * 255.0) as u8,
        (bg_rgb[1] * 255.0) as u8,
        (bg_rgb[2] * 255.0) as u8,
        bg_a,
    ];

    let mut rgba = vec![0u8; (w as usize) * (h as usize) * 4];
    for px in rgba.as_chunks_mut::<4>().0 {
        px.copy_from_slice(&bg_px);
    }

    let fg_rgb = parse_hex_rgb(color_hex);
    let fg = [
        (fg_rgb[0] * 255.0) as u8,
        (fg_rgb[1] * 255.0) as u8,
        (fg_rgb[2] * 255.0) as u8,
    ];

    for (line_idx, line) in lines.iter().enumerate() {
        let baseline_y =
            pad_y as f32 + scaled.ascent() + (line_idx as u32 * (line_height + line_gap)) as f32;
        let mut caret_x = pad_x as f32;
        let mut prev_id = None;

        for ch in line.chars() {
            let gid = font.glyph_id(ch);
            let adv = if ch.is_ascii_digit() {
                prev_id = None;
                max_digit_adv
            } else {
                if let Some(prev) = prev_id {
                    caret_x += scaled.kern(prev, gid);
                }
                prev_id = Some(gid);
                scaled.h_advance(gid)
            };

            let draw_x = if ch.is_ascii_digit() {
                caret_x + ((max_digit_adv - scaled.h_advance(gid)) * 0.5).max(0.0)
            } else {
                caret_x
            };

            let glyph = gid.with_scale_and_position(scale, ab_glyph::point(draw_x, baseline_y));
            if let Some(outlined) = font.outline_glyph(glyph) {
                let bounds = outlined.px_bounds();
                outlined.draw(|gx, gy, cov| {
                    let px = bounds.min.x as i32 + gx as i32;
                    let py = bounds.min.y as i32 + gy as i32;
                    if px >= 0 && py >= 0 && (px as u32) < w && (py as u32) < h {
                        let a = cov.clamp(0.0, 1.0);
                        if a > 0.01 {
                            let idx = ((py as u32 * w + px as u32) * 4) as usize;
                            let dst_a = rgba[idx + 3] as f32 / 255.0;
                            let out_a = a + dst_a * (1.0 - a);
                            if out_a > 0.001 {
                                for c in 0..3 {
                                    let src_c = fg[c] as f32;
                                    let dst_c = rgba[idx + c] as f32;
                                    rgba[idx + c] =
                                        ((src_c * a + dst_c * dst_a * (1.0 - a)) / out_a)
                                            .clamp(0.0, 255.0)
                                            as u8;
                                }
                                rgba[idx + 3] = (out_a * 255.0).clamp(0.0, 255.0) as u8;
                            }
                        }
                    }
                });
            }
            caret_x += adv;
        }
    }

    Some((w, h, rgba))
}

/// Validates that a media source path is a real local media file (rejecting FFmpeg protocol URIs
/// like `http://`, `concat:`, `subfile:`, `crypto:`, etc. to prevent SSRF / file-disclosure abuse).
pub fn validate_local_media_file(raw_path: &str) -> Result<std::path::PathBuf, String> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return Err("Media source path is empty".to_string());
    }
    let lower = trimmed.to_ascii_lowercase();
    for forbidden in [
        "://", "concat:", "subfile", "crypto:", "data:", "pipe:", "fd:", "file:", "tcp:", "udp:",
        "rtp:", "rtmp:", "rtsp:", "http:", "https:",
    ] {
        if lower.contains(forbidden) {
            return Err(format!("Unsupported URI/protocol in media source path: {forbidden}"));
        }
    }
    // Reject any colon except a single Windows drive letter prefix like `C:\...`
    let colon_positions: Vec<usize> = trimmed.match_indices(':').map(|(i, _)| i).collect();
    if colon_positions.len() > 1
        || (colon_positions.len() == 1
            && !(colon_positions[0] == 1 && trimmed.as_bytes()[0].is_ascii_alphabetic()))
    {
        return Err("Invalid colon/protocol syntax in media source path".to_string());
    }
    let path = Path::new(trimmed);
    if !path.is_file() {
        return Err(format!("Media file does not exist: {trimmed}"));
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if !matches!(
        ext.as_str(),
        "mp4" | "mkv" | "webm" | "mov" | "avi" | "m4v" | "gif" | "mp3" | "wav" | "m4a" | "ogg"
            | "flac"
    ) {
        return Err(format!("Unsupported media file extension: .{ext}"));
    }
    Ok(path.to_path_buf())
}

/// Streams a video or animated GIF media source into a live `FrameSlot` via FFmpeg raw RGBA pipe
/// (with `format=rgba` transparent padding and a kill watchdog), and simultaneously extracts any
/// embedded audio track into `BroadcastAudioEngine`'s media ring buffer.
pub fn spawn_media_capture(
    file_path: String,
    looping: bool,
    slot: Arc<FrameSlot>,
    audio_ring: Option<Arc<Mutex<VecDeque<f32>>>>,
    stop_flag: Arc<AtomicBool>,
) {
    let safe_path = match validate_local_media_file(&file_path) {
        Ok(p) => p.to_string_lossy().to_string(),
        Err(err) => {
            tracing::warn!("Rejected broadcast media source: {err}");
            return;
        }
    };
    let audio_path = safe_path.clone();
    let audio_stop = stop_flag.clone();

    // 1. Companion audio decoder thread for MP4/WebM/MKV/MOV media sources (skips silent GIFs)
    if let Some(ring) = audio_ring {
        let is_gif = Path::new(&audio_path)
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("gif"))
            .unwrap_or(false);
        if !is_gif {
            std::thread::spawn(move || {
                let Some(ffmpeg) = resolve_ffmpeg_binary() else {
                    return;
                };
                let mut args: Vec<String> = vec![
                    "-hide_banner".into(),
                    "-loglevel".into(),
                    "error".into(),
                    "-protocol_whitelist".into(),
                    "file".into(),
                ];
                if looping {
                    args.extend(["-stream_loop".into(), "-1".into()]);
                }
                args.extend([
                    "-re".into(),
                    "-i".into(),
                    audio_path,
                    "-vn".into(),
                    "-ac".into(),
                    BROADCAST_CHANNELS.to_string(),
                    "-ar".into(),
                    BROADCAST_SAMPLE_RATE.to_string(),
                    "-f".into(),
                    "f32le".into(),
                    "pipe:1".into(),
                ]);

                let mut cmd = Command::new(&ffmpeg);
                cmd.args(&args)
                    .stdin(Stdio::null())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null());
                #[cfg(target_os = "windows")]
                cmd.creation_flags(CREATE_NO_WINDOW);

                let Ok(mut child) = cmd.spawn() else {
                    return;
                };
                crate::platform::job_object::assign_child_to_kill_job(&child);
                let Some(mut stdout) = child.stdout.take() else {
                    let _ = child.kill();
                    let _ = child.wait();
                    return;
                };

                let child_arc = Arc::new(Mutex::new(child));
                let done_flag = Arc::new(AtomicBool::new(false));
                let cw = child_arc.clone();
                let sw = audio_stop.clone();
                let dw = done_flag.clone();
                let watchdog = std::thread::spawn(move || {
                    while !dw.load(Ordering::Relaxed) {
                        if sw.load(Ordering::Relaxed) {
                            if let Ok(mut c) = cw.lock() {
                                let _ = c.kill();
                            }
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(40));
                    }
                });

                // 20ms stereo f32le chunk = 1920 samples = 7680 bytes
                let chunk_samples = (BROADCAST_SAMPLE_RATE / 50) * BROADCAST_CHANNELS;
                let mut buf = vec![0u8; chunk_samples * 4];
                let max_samples = (BROADCAST_SAMPLE_RATE / 4) * BROADCAST_CHANNELS;

                while !audio_stop.load(Ordering::Relaxed) {
                    if stdout.read_exact(&mut buf).is_err() {
                        break;
                    }
                    if let Ok(mut g) = ring.lock() {
                        for b in buf.as_chunks::<4>().0 {
                            g.push_back(f32::from_le_bytes([b[0], b[1], b[2], b[3]]));
                        }
                        while g.len() > max_samples {
                            g.pop_front();
                        }
                    }
                }

                done_flag.store(true, Ordering::SeqCst);
                if let Ok(mut c) = child_arc.lock() {
                    let _ = c.kill();
                    let _ = c.wait();
                }
                let _ = watchdog.join();
            });
        }
    }

    // 2. Video RGBA decoder thread with transparent padding + stop watchdog
    std::thread::spawn(move || {
        let Some(ffmpeg) = resolve_ffmpeg_binary() else {
            return;
        };
        let target_w = 1280u32;
        let target_h = 720u32;

        let mut args: Vec<String> = vec![
            "-hide_banner".into(),
            "-loglevel".into(),
            "error".into(),
            "-protocol_whitelist".into(),
            "file".into(),
        ];
        if looping {
            args.extend(["-stream_loop".into(), "-1".into()]);
        }
        args.extend([
            "-re".into(),
            "-i".into(),
            safe_path,
            "-vf".into(),
            format!(
                "format=rgba,scale={target_w}:{target_h}:force_original_aspect_ratio=decrease,pad={target_w}:{target_h}:(ow-iw)/2:(oh-ih)/2:color=0x00000000"
            ),
            "-r".into(),
            "30".into(),
            "-f".into(),
            "rawvideo".into(),
            "-pix_fmt".into(),
            "rgba".into(),
            "pipe:1".into(),
        ]);

        let mut cmd = Command::new(&ffmpeg);
        cmd.args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(target_os = "windows")]
        cmd.creation_flags(CREATE_NO_WINDOW);

        let Ok(mut child) = cmd.spawn() else {
            return;
        };
        crate::platform::job_object::assign_child_to_kill_job(&child);
        let Some(mut stdout) = child.stdout.take() else {
            let _ = child.kill();
            let _ = child.wait();
            return;
        };

        let child_arc = Arc::new(Mutex::new(child));
        let done_flag = Arc::new(AtomicBool::new(false));
        let cw = child_arc.clone();
        let sw = stop_flag.clone();
        let dw = done_flag.clone();
        let watchdog = std::thread::spawn(move || {
            while !dw.load(Ordering::Relaxed) {
                if sw.load(Ordering::Relaxed) {
                    if let Ok(mut c) = cw.lock() {
                        let _ = c.kill();
                    }
                    break;
                }
                std::thread::sleep(Duration::from_millis(40));
            }
        });

        let frame_bytes = (target_w as usize) * (target_h as usize) * 4;
        let mut buf = vec![0u8; frame_bytes];
        let mut last = Instant::now();

        while !stop_flag.load(Ordering::Relaxed) {
            if stdout.read_exact(&mut buf).is_err() {
                break;
            }
            slot.publish(target_w, target_h, buf.clone());
            if last.elapsed() < Duration::from_millis(10) {
                std::thread::sleep(Duration::from_millis(5));
            }
            last = Instant::now();
        }

        done_flag.store(true, Ordering::SeqCst);
        if let Ok(mut c) = child_arc.lock() {
            let _ = c.kill();
            let _ = c.wait();
        }
        let _ = watchdog.join();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_source_rejects_ffmpeg_protocol_uris_and_missing_files() {
        assert!(validate_local_media_file("http://evil.example/a.mp4").is_err());
        assert!(validate_local_media_file("concat:a.mp4|b.mp4").is_err());
        assert!(validate_local_media_file("subfile,,start,0,end,10,,:secret.txt").is_err());
        assert!(validate_local_media_file("C:\\nonexistent\\video.mp4").is_err());

        let tmp = std::env::temp_dir().join(format!("mc_media_{}.mp4", uuid::Uuid::new_v4()));
        std::fs::write(&tmp, b"stub").unwrap();
        assert!(validate_local_media_file(&tmp.to_string_lossy()).is_ok());
        let _ = std::fs::remove_file(&tmp);
    }
}
