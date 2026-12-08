use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};
use uuid::Uuid;

use crate::capture::screen::format_capture_filename;
use crate::recorder::probe::resolve_ffmpeg_binary;
use crate::storage::db::CaptureRecord;

#[cfg(target_os = "windows")]
use crate::recorder::probe::CREATE_NO_WINDOW;
#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportProgressEvent {
    pub format: String,
    pub stage: String, // "running" | "done" | "cancelled" | "error"
    pub percent: f32,
}

/// Probes actual `(width, height)` of an exported media file (GIF/WebP via `image`, MP4 via `ffmpeg -i`).
fn probe_output_dimensions(ffmpeg: &Path, path: &Path, fallback_w: u32, fallback_h: u32) -> (u32, u32) {
    if let Ok((w, h)) = image::image_dimensions(path) {
        if w > 0 && h > 0 {
            return (w, h);
        }
    }
    let mut c = Command::new(ffmpeg);
    c.args(["-hide_banner", "-i", &path.to_string_lossy()]);
    #[cfg(target_os = "windows")]
    c.creation_flags(CREATE_NO_WINDOW);
    if let Ok(out) = c.output() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        for line in stderr.lines() {
            if line.contains("Video:") {
                for token in line.split(|ch: char| ch == ',' || ch.is_whitespace()) {
                    if let Some((ws, hs)) = token.split_once('x') {
                        let hs_clean = hs.split('[').next().unwrap_or(hs);
                        if let (Ok(w), Ok(h)) = (ws.parse::<u32>(), hs_clean.parse::<u32>()) {
                            if w >= 16 && h >= 16 {
                                return (w, h);
                            }
                        }
                    }
                }
            }
        }
    }
    (fallback_w.max(16), fallback_h.max(16))
}

fn run_ffmpeg_with_progress(
    ffmpeg: &Path,
    args: &[String],
    total_dur_sec: f64,
    progress_offset: f32,
    progress_span: f32,
    format: &str,
    app: &AppHandle,
    cancel: &Arc<AtomicBool>,
) -> Result<(), String> {
    let mut full_args = vec![
        "-hide_banner".to_string(),
        "-loglevel".to_string(),
        "error".to_string(),
        "-progress".to_string(),
        "pipe:1".to_string(),
        "-nostats".to_string(),
    ];
    full_args.extend_from_slice(args);

    let mut cmd = Command::new(ffmpeg);
    cmd.args(&full_args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let mut child = cmd.spawn().map_err(|e| format!("FFmpeg spawn error: {e}"))?;

    let stderr_handle = child.stderr.take().map(|stderr| {
        std::thread::spawn(move || {
            let mut s = String::new();
            let mut r = BufReader::new(stderr);
            let _ = std::io::Read::read_to_string(&mut r, &mut s);
            s
        })
    });

    let total_us = (total_dur_sec.max(0.1) * 1_000_000.0) as f64;
    if let Some(stdout) = child.stdout.take() {
        let reader = BufReader::new(stdout);
        let mut last_pct: i32 = -1;
        for line in reader.lines().map_while(Result::ok) {
            if cancel.load(Ordering::Relaxed) {
                let _ = child.kill();
                let _ = child.wait();
                let _ = app.emit(
                    "mincapture://export-progress",
                    ExportProgressEvent {
                        format: format.to_string(),
                        stage: "cancelled".to_string(),
                        percent: 0.0,
                    },
                );
                return Err("Export cancelled by user".to_string());
            }
            if let Some(us_str) = line.strip_prefix("out_time_us=") {
                if let Ok(us) = us_str.trim().parse::<f64>() {
                    let frac = (us / total_us).clamp(0.0, 1.0) as f32;
                    let pct = (progress_offset + frac * progress_span).clamp(0.0, 99.0);
                    let pct_i = pct as i32;
                    if pct_i != last_pct {
                        last_pct = pct_i;
                        let _ = app.emit(
                            "mincapture://export-progress",
                            ExportProgressEvent {
                                format: format.to_string(),
                                stage: "running".to_string(),
                                percent: pct,
                            },
                        );
                    }
                }
            }
        }
    }

    let status = child.wait().map_err(|e| format!("FFmpeg wait error: {e}"))?;
    let stderr_text = stderr_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();

    if cancel.load(Ordering::Relaxed) {
        return Err("Export cancelled by user".to_string());
    }
    if !status.success() {
        return Err(format!("FFmpeg export error: {stderr_text}"));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub fn export_trimmed_media(
    app: &AppHandle,
    cancel: &Arc<AtomicBool>,
    input_path: &Path,
    source_w: u32,
    source_h: u32,
    save_dir: &Path,
    thumbs_dir: &Path,
    template: &str,
    start_sec: f64,
    end_sec: f64,
    format: &str,
    gif_fps: u32,
    gif_width: u32,
) -> Result<CaptureRecord, String> {
    cancel.store(false, Ordering::SeqCst);

    let ffmpeg = resolve_ffmpeg_binary()
        .ok_or_else(|| "FFmpeg not found on system PATH".to_string())?;

    std::fs::create_dir_all(save_dir).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(thumbs_dir).map_err(|e| e.to_string())?;

    let start = start_sec.max(0.0);
    let dur = (end_sec - start).max(0.2);

    let ext = match format {
        "gif" => "gif",
        "webp" => "webp",
        _ => "mp4",
    };
    let filename = format_capture_filename(template, ext);
    let out_path = save_dir.join(&filename);
    let id = Uuid::new_v4().to_string();
    let thumb_path = thumbs_dir.join(format!("{id}.png"));

    let _ = app.emit(
        "mincapture://export-progress",
        ExportProgressEvent {
            format: ext.to_string(),
            stage: "running".to_string(),
            percent: 2.0,
        },
    );

    let input_str = input_path.to_string_lossy().to_string();
    let out_str = out_path.to_string_lossy().to_string();
    let max_w = gif_width.clamp(320, 1920);
    let clamped_fps = gif_fps.clamp(5, 30);

    // Never upscale small region recordings; enforce even height (-2)
    let scale_expr = format!("fps={clamped_fps},scale='min(iw,{max_w})':-2:flags=lanczos");

    let export_res = if ext == "gif" {
        let palette_path = std::env::temp_dir().join(format!("mincapture_pal_{id}.png"));
        let pal_str = palette_path.to_string_lossy().to_string();

        let p1 = run_ffmpeg_with_progress(
            &ffmpeg,
            &[
                "-y".into(),
                "-ss".into(),
                format!("{start:.3}"),
                "-i".into(),
                input_str.clone(),
                "-t".into(),
                format!("{dur:.3}"),
                "-vf".into(),
                format!("{scale_expr},palettegen=stats_mode=diff"),
                pal_str.clone(),
            ],
            dur,
            2.0,
            40.0,
            ext,
            app,
            cancel,
        );

        let p2 = match p1 {
            Ok(()) => run_ffmpeg_with_progress(
                &ffmpeg,
                &[
                    "-y".into(),
                    "-ss".into(),
                    format!("{start:.3}"),
                    "-i".into(),
                    input_str.clone(),
                    "-i".into(),
                    pal_str.clone(),
                    "-t".into(),
                    format!("{dur:.3}"),
                    "-lavfi".into(),
                    format!("{scale_expr}[x];[x][1:v]paletteuse=dither=bayer:bayer_scale=3:diff_mode=rectangle"),
                    out_str.clone(),
                ],
                dur,
                42.0,
                55.0,
                ext,
                app,
                cancel,
            ),
            Err(e) => Err(e),
        };
        let _ = std::fs::remove_file(&palette_path);
        p2
    } else if ext == "webp" {
        run_ffmpeg_with_progress(
            &ffmpeg,
            &[
                "-y".into(),
                "-ss".into(),
                format!("{start:.3}"),
                "-i".into(),
                input_str.clone(),
                "-t".into(),
                format!("{dur:.3}"),
                "-vf".into(),
                scale_expr,
                "-vcodec".into(),
                "libwebp_anim".into(),
                "-loop".into(),
                "0".into(),
                "-quality".into(),
                "82".into(),
                out_str.clone(),
            ],
            dur,
            2.0,
            95.0,
            ext,
            app,
            cancel,
        )
    } else {
        // Frame-accurate trimmed MP4 (places -t AFTER -i for exact duration)
        run_ffmpeg_with_progress(
            &ffmpeg,
            &[
                "-y".into(),
                "-ss".into(),
                format!("{start:.3}"),
                "-i".into(),
                input_str.clone(),
                "-t".into(),
                format!("{dur:.3}"),
                "-c:v".into(),
                "libx264".into(),
                "-preset".into(),
                "fast".into(),
                "-crf".into(),
                "18".into(),
                "-pix_fmt".into(),
                "yuv420p".into(),
                "-c:a".into(),
                "aac".into(),
                "-b:a".into(),
                "192k".into(),
                "-movflags".into(),
                "+faststart".into(),
                out_str.clone(),
            ],
            dur,
            2.0,
            95.0,
            ext,
            app,
            cancel,
        )
    };

    if let Err(err) = export_res {
        let _ = std::fs::remove_file(&out_path);
        let _ = app.emit(
            "mincapture://export-progress",
            ExportProgressEvent {
                format: ext.to_string(),
                stage: if cancel.load(Ordering::Relaxed) {
                    "cancelled".to_string()
                } else {
                    "error".to_string()
                },
                percent: 0.0,
            },
        );
        return Err(err);
    }

    // Generate preview thumbnail from the exported file (guaranteed valid at 0.0s even if start was near EOF)
    let mut th = Command::new(&ffmpeg);
    th.args([
        "-y",
        "-ss",
        if dur >= 0.4 { "0.15" } else { "0.0" },
        "-i",
        &out_str,
        "-frames:v",
        "1",
        "-vf",
        "scale=480:-1",
        &thumb_path.to_string_lossy(),
    ]);
    #[cfg(target_os = "windows")]
    th.creation_flags(CREATE_NO_WINDOW);
    let _ = th.output();

    let (real_w, real_h) = probe_output_dimensions(&ffmpeg, &out_path, source_w, source_h);
    let file_size = std::fs::metadata(&out_path).map(|m| m.len()).unwrap_or(0);
    let title = filename
        .strip_suffix(&format!(".{ext}"))
        .unwrap_or(&filename)
        .to_string();

    let _ = app.emit(
        "mincapture://export-progress",
        ExportProgressEvent {
            format: ext.to_string(),
            stage: "done".to_string(),
            percent: 100.0,
        },
    );

    Ok(CaptureRecord {
        id,
        kind: if ext == "mp4" { "recording" } else { "gif" }.to_string(),
        title,
        file_path: out_str,
        thumb_path: if thumb_path.exists() {
            Some(thumb_path.to_string_lossy().to_string())
        } else {
            None
        },
        width: real_w,
        height: real_h,
        duration_ms: Some((dur * 1000.0).round() as u64),
        file_size_bytes: file_size,
        source_app: Some("MinCapture Export".to_string()),
        ocr_text: String::new(),
        ocr_blocks_json: None,
        tags: ext.to_string(),
        is_favorite: false,
        created_at: chrono::Utc::now().to_rfc3339(),
    })
}
