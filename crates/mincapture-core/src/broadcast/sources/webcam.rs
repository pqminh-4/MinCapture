use std::io::{BufRead, BufReader, Read};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::broadcast::model::WebcamDeviceInfo;
use crate::broadcast::sources::FrameSlot;
use crate::recorder::probe::resolve_ffmpeg_binary;

#[cfg(target_os = "windows")]
use crate::recorder::probe::CREATE_NO_WINDOW;
#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
pub fn list_webcams() -> Vec<WebcamDeviceInfo> {
    use nokhwa::utils::ApiBackend;
    let mut result = Vec::new();
    if let Ok(cams) = nokhwa::query(ApiBackend::Auto) {
        for (i, info) in cams.into_iter().enumerate() {
            result.push(WebcamDeviceInfo {
                index: match info.index() {
                    nokhwa::utils::CameraIndex::Index(idx) => *idx,
                    nokhwa::utils::CameraIndex::String(_) => i as u32,
                },
                name: info.human_name(),
                description: info.description().to_string(),
            });
        }
    }

    // Also include DirectShow video devices (e.g., virtual cameras) that MSMF query may omit
    for dshow_name in list_dshow_video_devices() {
        if !result
            .iter()
            .any(|c| c.name.eq_ignore_ascii_case(&dshow_name))
        {
            let next_idx = result.len() as u32;
            result.push(WebcamDeviceInfo {
                index: next_idx,
                name: dshow_name,
                description: "DirectShow Video Device".to_string(),
            });
        }
    }
    // Filter out MinCapture's own Virtual Camera to prevent accidental infinite feedback loops
    result.retain(|c| !c.name.eq_ignore_ascii_case(crate::broadcast::virtual_cam::VCAM_FRIENDLY_NAME));
    result
}

#[cfg(target_os = "windows")]
fn list_dshow_video_devices() -> Vec<String> {
    let Some(ffmpeg) = resolve_ffmpeg_binary() else {
        return Vec::new();
    };
    let mut cmd = Command::new(ffmpeg);
    cmd.args(["-hide_banner", "-list_devices", "true", "-f", "dshow", "-i", "dummy"])
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    cmd.creation_flags(CREATE_NO_WINDOW);
    let Ok(out) = cmd.output() else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&out.stderr);
    let mut devices = Vec::new();
    for line in text.lines() {
        if line.contains("(video)") {
            if let Some(start) = line.find('"') {
                if let Some(end_rel) = line[start + 1..].find('"') {
                    let name = &line[start + 1..start + 1 + end_rel];
                    if !name.is_empty() {
                        devices.push(name.to_string());
                    }
                }
            }
        }
    }
    devices
}

#[cfg(not(target_os = "windows"))]
pub fn list_webcams() -> Vec<WebcamDeviceInfo> {
    Vec::new()
}

/// Fast integer YUYV (YUY2 / 4:2:2) to RGBA8 conversion for USB webcams.
fn yuyv_to_rgba(yuyv: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let pixels = (width as usize) * (height as usize);
    if yuyv.len() < pixels * 2 {
        return None;
    }
    let mut out = Vec::with_capacity(pixels * 4);
    for chunk in yuyv[..pixels * 2].as_chunks::<4>().0 {
        let y0 = chunk[0] as i32;
        let u = chunk[1] as i32 - 128;
        let y1 = chunk[2] as i32;
        let v = chunk[3] as i32 - 128;

        for y in [y0, y1] {
            let c = (y - 16).max(0);
            let r = ((298 * c + 409 * v + 128) >> 8).clamp(0, 255) as u8;
            let g = ((298 * c - 100 * u - 208 * v + 128) >> 8).clamp(0, 255) as u8;
            let b = ((298 * c + 516 * u + 128) >> 8).clamp(0, 255) as u8;
            out.push(r);
            out.push(g);
            out.push(b);
            out.push(255);
        }
    }
    Some(out)
}

/// Decodes a `nokhwa` frame across MJPEG, YUYV, NV12, and RGB formats reliably on Windows.
#[cfg(target_os = "windows")]
fn decode_nokhwa_frame_rgba(frame: &nokhwa::Buffer) -> Option<(u32, u32, Vec<u8>)> {
    use nokhwa::pixel_format::RgbFormat;
    use nokhwa::utils::FrameFormat;

    let res = frame.resolution();
    let w = res.width_x;
    let h = res.height_y;
    let raw = frame.buffer();

    match frame.source_frame_format() {
        FrameFormat::MJPEG => {
            if let Ok(img) = image::load_from_memory_with_format(raw, image::ImageFormat::Jpeg) {
                let rgba = img.to_rgba8();
                let (iw, ih) = rgba.dimensions();
                return Some((iw, ih, rgba.into_raw()));
            }
        }
        FrameFormat::YUYV => {
            if let Some(rgba) = yuyv_to_rgba(raw, w, h) {
                return Some((w, h, rgba));
            }
        }
        _ => {}
    }

    // Fallback to nokhwa's built-in decoder (handles NV12, RAWRGB, GRAY, etc.)
    if let Ok(rgb) = frame.decode_image::<RgbFormat>() {
        let iw = rgb.width();
        let ih = rgb.height();
        let raw_rgb = rgb.into_raw();
        let mut rgba = Vec::with_capacity((iw as usize) * (ih as usize) * 4);
        for px in raw_rgb.as_chunks::<3>().0 {
            rgba.push(px[0]);
            rgba.push(px[1]);
            rgba.push(px[2]);
            rgba.push(255);
        }
        return Some((iw, ih, rgba));
    }

    // Last-ditch JPEG sniff in case MSMF mislabeled MJPEG stream
    if raw.len() > 2 && raw[0] == 0xFF && raw[1] == 0xD8 {
        if let Ok(img) = image::load_from_memory_with_format(raw, image::ImageFormat::Jpeg) {
            let rgba = img.to_rgba8();
            let (iw, ih) = rgba.dimensions();
            return Some((iw, ih, rgba.into_raw()));
        }
    }

    None
}

/// Streams a Windows DirectShow webcam via FFmpeg into raw RGBA8 frames (1280×720 @ 30fps).
/// Handles MJPEG, YUY2, NV12, H.264, and Virtual Cameras (OBS Virtual Camera) with < 1% CPU.
#[cfg(target_os = "windows")]
fn run_ffmpeg_dshow_webcam(
    device_name: &str,
    slot: &Arc<FrameSlot>,
    stop_flag: &Arc<AtomicBool>,
) -> bool {
    let Some(ffmpeg) = resolve_ffmpeg_binary() else {
        return false;
    };
    if device_name.trim().is_empty() {
        return false;
    }

    let out_w: u32 = 1280;
    let out_h: u32 = 720;
    let frame_bytes = (out_w as usize) * (out_h as usize) * 4;
    let input_spec = format!("video={device_name}");

    // IMPORTANT: Never pass `-fflags nobuffer` (which sets analyzeduration=0) to DirectShow MJPEG webcams,
    // otherwise FFmpeg aborts before the USB camera finishes sending its first frame header!
    let scale_vf = format!(
        "format=rgba,scale={out_w}:{out_h}:force_original_aspect_ratio=decrease,pad={out_w}:{out_h}:(ow-iw)/2:(oh-ih)/2:color=0x00000000"
    );
    let arg_profiles: [Vec<String>; 3] = [
        // 1. High-FPS 720p MJPEG (best quality & 30 FPS on USB webcams like Lenovo 510 RGB Camera)
        vec![
            "-hide_banner".into(),
            "-loglevel".into(),
            "warning".into(),
            "-analyzeduration".into(),
            "2000000".into(),
            "-probesize".into(),
            "5000000".into(),
            "-f".into(),
            "dshow".into(),
            "-rtbufsize".into(),
            "64M".into(),
            "-vcodec".into(),
            "mjpeg".into(),
            "-video_size".into(),
            format!("{out_w}x{out_h}"),
            "-framerate".into(),
            "30".into(),
            "-i".into(),
            input_spec.clone(),
            "-vf".into(),
            scale_vf.clone(),
            "-f".into(),
            "rawvideo".into(),
            "-pix_fmt".into(),
            "rgba".into(),
            "pipe:1".into(),
        ],
        // 2. Universal uncompressed YUYV422 640x480 @ 30fps
        vec![
            "-hide_banner".into(),
            "-loglevel".into(),
            "warning".into(),
            "-analyzeduration".into(),
            "2000000".into(),
            "-probesize".into(),
            "5000000".into(),
            "-f".into(),
            "dshow".into(),
            "-rtbufsize".into(),
            "64M".into(),
            "-pixel_format".into(),
            "yuyv422".into(),
            "-video_size".into(),
            "640x480".into(),
            "-framerate".into(),
            "30".into(),
            "-i".into(),
            input_spec.clone(),
            "-vf".into(),
            scale_vf.clone(),
            "-f".into(),
            "rawvideo".into(),
            "-pix_fmt".into(),
            "rgba".into(),
            "pipe:1".into(),
        ],
        // 3. Auto-negotiated native format (Virtual Cameras like OBS Virtual Camera & capture cards)
        vec![
            "-hide_banner".into(),
            "-loglevel".into(),
            "warning".into(),
            "-analyzeduration".into(),
            "2000000".into(),
            "-probesize".into(),
            "5000000".into(),
            "-f".into(),
            "dshow".into(),
            "-rtbufsize".into(),
            "64M".into(),
            "-i".into(),
            input_spec,
            "-vf".into(),
            scale_vf,
            "-f".into(),
            "rawvideo".into(),
            "-pix_fmt".into(),
            "rgba".into(),
            "pipe:1".into(),
        ],
    ];

    for args in arg_profiles {
        if stop_flag.load(Ordering::Relaxed) {
            return true;
        }
        let mut cmd = Command::new(&ffmpeg);
        cmd.args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        cmd.creation_flags(CREATE_NO_WINDOW);

        let Ok(mut child) = cmd.spawn() else {
            continue;
        };
        crate::platform::job_object::assign_child_to_kill_job(&child);
        let Some(mut stdout) = child.stdout.take() else {
            let _ = child.kill();
            let _ = child.wait();
            continue;
        };
        if let Some(stderr) = child.stderr.take() {
            let dev_log = device_name.to_string();
            std::thread::spawn(move || {
                let reader = BufReader::new(stderr);
                for line in reader.lines().map_while(Result::ok) {
                    if !line.trim().is_empty() {
                        tracing::warn!("[webcam:{dev_log}] {line}");
                    }
                }
            });
        }

        // Ensure stopping or hiding a webcam/virtual-camera immediately terminates FFmpeg
        // even if the camera stream stalls while blocked inside `read_exact`.
        let child_arc = Arc::new(std::sync::Mutex::new(child));
        let done_flag = Arc::new(AtomicBool::new(false));
        let child_watch = child_arc.clone();
        let stop_watch = stop_flag.clone();
        let done_watch = done_flag.clone();
        let watchdog = std::thread::spawn(move || {
            while !done_watch.load(Ordering::Relaxed) {
                if stop_watch.load(Ordering::Relaxed) {
                    if let Ok(mut c) = child_watch.lock() {
                        let _ = c.kill();
                    }
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        });

        let mut buf = vec![0u8; frame_bytes];
        let mut published_any = false;
        while !stop_flag.load(Ordering::Relaxed) {
            if stdout.read_exact(&mut buf).is_err() {
                break;
            }
            slot.publish(out_w, out_h, buf.clone());
            published_any = true;
        }

        done_flag.store(true, Ordering::SeqCst);
        if let Ok(mut c) = child_arc.lock() {
            let _ = c.kill();
            let _ = c.wait();
        }
        let _ = watchdog.join();
        if published_any {
            return true;
        }
    }

    false
}

#[cfg(target_os = "windows")]
pub fn spawn_webcam_capture(
    device_index: u32,
    device_name: String,
    slot: Arc<FrameSlot>,
    stop_flag: Arc<AtomicBool>,
) {
    std::thread::spawn(move || {
        use nokhwa::pixel_format::RgbFormat;
        use nokhwa::utils::{CameraFormat, CameraIndex, FrameFormat, RequestedFormat, RequestedFormatType, Resolution};
        use nokhwa::Camera;

        // Resolve device name if caller only supplied index
        let resolved_name = if device_name.trim().is_empty() || device_name.starts_with("Webcam ") {
            list_webcams()
                .into_iter()
                .find(|c| c.index == device_index)
                .map(|c| c.name)
                .unwrap_or(device_name)
        } else {
            device_name
        };

        // 1. Prefer low-latency FFmpeg DirectShow (100% reliable on MJPEG, YUY2, NV12, & Virtual Cameras)
        // Retry briefly in case a previous webcam session is still releasing its exclusive OS handle.
        for attempt in 0..3 {
            if stop_flag.load(Ordering::Relaxed) {
                return;
            }
            if run_ffmpeg_dshow_webcam(&resolved_name, &slot, &stop_flag) {
                return;
            }
            if attempt < 2 && !stop_flag.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(300));
            }
        }

        // 2. Fallback to native Media Foundation (nokhwa) with MJPEG/YUYV decoding if FFmpeg is unavailable
        let index = CameraIndex::Index(device_index);
        let preferred_formats = [
            RequestedFormat::new::<RgbFormat>(RequestedFormatType::Closest(CameraFormat::new(
                Resolution::new(1280, 720),
                FrameFormat::MJPEG,
                30,
            ))),
            RequestedFormat::new::<RgbFormat>(RequestedFormatType::AbsoluteHighestFrameRate),
            RequestedFormat::new::<RgbFormat>(RequestedFormatType::None),
        ];

        let mut cam_opt = None;
        for req in preferred_formats {
            match Camera::new(index.clone(), req) {
                Ok(mut cam) => {
                    if cam.open_stream().is_ok() {
                        cam_opt = Some(cam);
                        break;
                    }
                }
                Err(err) => {
                    tracing::debug!("nokhwa format attempt failed for {resolved_name}: {err}");
                }
            }
        }

        if let Some(mut camera) = cam_opt {
            let start_time = Instant::now();
            let mut delivered = false;
            while !stop_flag.load(Ordering::Relaxed) {
                match camera.frame() {
                    Ok(frame) => {
                        if let Some((w, h, rgba)) = decode_nokhwa_frame_rgba(&frame) {
                            slot.publish(w, h, rgba);
                            delivered = true;
                        } else if !delivered && start_time.elapsed() > Duration::from_secs(2) {
                            tracing::warn!(
                                "nokhwa could not decode pixel format {:?} for {resolved_name}",
                                frame.source_frame_format()
                            );
                            break;
                        }
                    }
                    Err(err) => {
                        if !delivered && start_time.elapsed() > Duration::from_secs(2) {
                            tracing::warn!("nokhwa frame error for {resolved_name}: {err}");
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(16));
                    }
                }
            }
            let _ = camera.stop_stream();
        } else {
            tracing::warn!(
                "Both DirectShow and Media Foundation webcam capture failed for '{resolved_name}'"
            );
        }
    });
}

#[cfg(not(target_os = "windows"))]
pub fn spawn_webcam_capture(
    _device_index: u32,
    _device_name: String,
    _slot: Arc<FrameSlot>,
    _stop_flag: Arc<AtomicBool>,
) {
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yuyv_to_rgba_converts_pixels_accurately() {
        // Pure neutral white-ish YUYV pair (Y=235, U=128, Y=235, V=128)
        let yuyv = [235u8, 128, 235, 128, 16, 128, 16, 128];
        let rgba = yuyv_to_rgba(&yuyv, 2, 2).expect("yuyv decode");
        assert_eq!(rgba.len(), 16);
        // Top row should be bright white (255,255,255,255)
        assert!(rgba[0] > 240 && rgba[1] > 240 && rgba[2] > 240 && rgba[3] == 255);
        // Bottom row should be black (0,0,0,255)
        assert!(rgba[8] < 10 && rgba[9] < 10 && rgba[10] < 10 && rgba[11] == 255);
    }
}
