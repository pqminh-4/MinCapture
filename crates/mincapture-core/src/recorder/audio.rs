use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::events::{emit_event, EventSink};

use crate::broadcast::output::{overlapped_connect_pipe, overlapped_write_all, PipeCancelEvent};
use crate::platform::HighResTimerGuard;

pub const MIX_SAMPLE_RATE: usize = 48_000;
pub const MIX_CHANNELS: usize = 2;

#[derive(Debug, Clone, serde::Serialize)]
pub struct AudioLevelsEvent {
    pub system: f32,
    pub mic: f32,
}

/// Smooth soft-clipping limiter above 0.85 prevents harsh digital clipping when system & mic peak together.
#[inline]
fn soft_limit_sample(x: f32) -> f32 {
    if !x.is_finite() {
        return 0.0;
    }
    let ax = x.abs();
    if ax <= 0.85 {
        x
    } else {
        let excess = (ax - 0.85) / 0.15;
        let shaped = 0.85 + 0.15 * excess.tanh();
        shaped.copysign(x).clamp(-1.0, 1.0)
    }
}

/// Mixes two f32 stereo buffers with soft-limiting and independent mute controls into `s16le` PCM.
pub fn mix_stereo_f32_to_s16le(
    sys_samples: &[f32],
    mic_samples: &[f32],
    sys_muted: bool,
    mic_muted: bool,
    frame_samples: usize,
) -> (Vec<u8>, f32, f32) {
    let mut pcm_bytes = Vec::with_capacity(frame_samples * 2);
    let mut sys_sq = 0.0_f64;
    let mut mic_sq = 0.0_f64;

    for i in 0..frame_samples {
        let s = if sys_muted {
            0.0
        } else {
            sys_samples.get(i).copied().unwrap_or(0.0)
        };
        let m = if mic_muted {
            0.0
        } else {
            mic_samples.get(i).copied().unwrap_or(0.0)
        };

        sys_sq += (s as f64) * (s as f64);
        mic_sq += (m as f64) * (m as f64);

        let mixed = soft_limit_sample(s + m);
        let q = (mixed * 32767.0).round().clamp(-32768.0, 32767.0) as i16;
        pcm_bytes.extend_from_slice(&q.to_le_bytes());
    }

    let denom = frame_samples.max(1) as f64;
    let sys_rms = ((sys_sq / denom).sqrt() as f32 * 2.8).min(1.0);
    let mic_rms = ((mic_sq / denom).sqrt() as f32 * 2.8).min(1.0);

    (pcm_bytes, sys_rms, mic_rms)
}

pub struct AudioMixerHandle {
    pub pipe_name: String,
    stop_flag: Arc<AtomicBool>,
    cancel_event: Arc<PipeCancelEvent>,
    pub system_muted: Arc<AtomicBool>,
    pub mic_muted: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
}

impl AudioMixerHandle {
    /// Signals overlapped pipe cancellation immediately (safe to call while FFmpeg is exiting/killed).
    pub fn signal_stop(&self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        self.cancel_event.signal();
    }

    pub fn stop(mut self) {
        self.stop_inner();
    }

    fn stop_inner(&mut self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        self.cancel_event.signal();
        for handle in self.threads.drain(..) {
            let _ = handle.join();
        }
    }
}

impl Drop for AudioMixerHandle {
    fn drop(&mut self) {
        self.stop_inner();
    }
}

#[cfg(target_os = "windows")]
fn resolve_wasapi_device(
    is_loopback: bool,
    device_name: Option<&str>,
) -> Option<wasapi::Device> {
    use wasapi::Direction;
    let dir = if is_loopback {
        Direction::Render
    } else {
        Direction::Capture
    };
    if let Some(wanted) = device_name.filter(|s| !s.trim().is_empty()) {
        if let Ok(col) = wasapi::DeviceCollection::new(&dir) {
            let wanted_l = wanted.to_lowercase();
            for i in 0..col.get_nbr_devices().unwrap_or(0) {
                if let Ok(dev) = col.get_device_at_index(i) {
                    if let Ok(name) = dev.get_friendlyname() {
                        if name == wanted || name.to_lowercase().contains(&wanted_l) {
                            return Some(dev);
                        }
                    }
                }
            }
        }
    }
    wasapi::get_default_device(&dir).ok()
}

#[cfg(target_os = "windows")]
fn spawn_wasapi_reader(
    is_loopback: bool,
    device_name: Option<String>,
    buf: Arc<Mutex<VecDeque<f32>>>,
    pipe_connected: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
) -> JoinHandle<()> {
    std::thread::spawn(move || {
        use wasapi::{Direction, SampleType, ShareMode, WaveFormat};

        let _timer = HighResTimerGuard::acquire();
        if wasapi::initialize_mta().is_err() {
            return;
        }

        let Some(device) = resolve_wasapi_device(is_loopback, device_name.as_deref()) else {
            tracing::warn!(
                "WASAPI quick-recorder device unavailable (loopback={is_loopback}, name={device_name:?})"
            );
            return;
        };
        let Ok(mut audio_client) = device.get_iaudioclient() else {
            return;
        };

        let desired = WaveFormat::new(
            32,
            32,
            &SampleType::Float,
            MIX_SAMPLE_RATE,
            MIX_CHANNELS,
            None,
        );

        let mut src_rate = MIX_SAMPLE_RATE;
        let mut src_ch = MIX_CHANNELS;
        let mut bits_per_sample = 32usize;
        let mut is_float = true;

        // Try 48kHz Stereo Float with auto-convert first; fall back to native device mix format
        // (fixes Bluetooth HFP 16kHz mono headsets and strict 44.1kHz USB DACs).
        let init_ok = audio_client
            .initialize_client(&desired, 400_000, &Direction::Capture, &ShareMode::Shared, true)
            .is_ok();

        if !init_ok {
            match audio_client.get_mixformat() {
                Ok(native_fmt) => {
                    src_rate = native_fmt.get_samplespersec() as usize;
                    src_ch = native_fmt.get_nchannels() as usize;
                    bits_per_sample = native_fmt.get_bitspersample() as usize;
                    is_float = matches!(native_fmt.get_subformat(), Ok(SampleType::Float));
                    if let Err(err) = audio_client.initialize_client(
                        &native_fmt,
                        400_000,
                        &Direction::Capture,
                        &ShareMode::Shared,
                        false,
                    ) {
                        tracing::warn!(
                            "WASAPI quick-recorder initialize_client failed even with native mixformat (loopback={is_loopback}): {err}"
                        );
                        return;
                    }
                }
                Err(err) => {
                    tracing::warn!(
                        "WASAPI quick-recorder get_mixformat failed (loopback={is_loopback}): {err}"
                    );
                    return;
                }
            }
        }

        // CRITICAL: wasapi 0.16 always sets AUDCLNT_STREAMFLAGS_EVENTCALLBACK — SetEventHandle MUST
        // be called before start_stream(), otherwise start_stream() fails with AUDCLNT_E_EVENTHANDLE_NOT_SET.
        let Ok(h_event) = audio_client.set_get_eventhandle() else {
            tracing::warn!(
                "WASAPI quick-recorder set_get_eventhandle failed (loopback={is_loopback})"
            );
            return;
        };

        let Ok(capture_client) = audio_client.get_audiocaptureclient() else {
            return;
        };
        if let Err(err) = audio_client.start_stream() {
            tracing::warn!(
                "WASAPI quick-recorder start_stream failed (loopback={is_loopback}): {err}"
            );
            return;
        }

        let mut raw_queue: VecDeque<u8> = VecDeque::with_capacity(65536);
        // Keep max backlog tight (~120ms = 11_520 stereo samples) to avoid progressive audio latency
        let max_samples = (MIX_SAMPLE_RATE / 8) * MIX_CHANNELS;
        let bytes_per_sample = (bits_per_sample / 8).max(1);
        let bytes_per_frame = bytes_per_sample * src_ch.max(1);
        let mut resample_pos: f64 = 0.0;
        let mut prev_l: f32 = 0.0;
        let mut prev_r: f32 = 0.0;

        while !stop.load(Ordering::Relaxed) {
            // Event-driven wait (short 15ms timeout ensures clean stop even during loopback silence)
            let _ = h_event.wait_for_event(15);
            if stop.load(Ordering::Relaxed) {
                break;
            }
            // Drain ALL queued WASAPI packets on every iteration instead of only 1
            loop {
                match capture_client.get_next_nbr_frames() {
                    Ok(Some(frames)) if frames > 0 => {
                        raw_queue.clear();
                        let flags = match capture_client.read_from_device_to_deque(&mut raw_queue) {
                            Ok(flags) => flags,
                            Err(_) => break,
                        };
                        // Do not accumulate stale pre-buffered audio before FFmpeg opens the pipe
                        if !pipe_connected.load(Ordering::Acquire) {
                            continue;
                        }
                        let total_frames = raw_queue.len() / bytes_per_frame.max(1);
                        if total_frames == 0 {
                            continue;
                        }
                        let bytes: Vec<u8> = raw_queue.drain(..total_frames * bytes_per_frame).collect();
                        let mut stereo_src = Vec::with_capacity(total_frames * 2);
                        if flags.silent {
                            stereo_src.resize(total_frames * 2, 0.0);
                        } else {
                            for f in 0..total_frames {
                                let base = f * bytes_per_frame;
                                let read_ch = |ch_idx: usize| -> f32 {
                                    let off = base + ch_idx * bytes_per_sample;
                                    if off + bytes_per_sample > bytes.len() {
                                        return 0.0;
                                    }
                                    if is_float && bytes_per_sample == 4 {
                                        let v = f32::from_le_bytes([
                                            bytes[off],
                                            bytes[off + 1],
                                            bytes[off + 2],
                                            bytes[off + 3],
                                        ]);
                                        if v.is_finite() { v } else { 0.0 }
                                    } else if !is_float && bytes_per_sample == 4 {
                                        i32::from_le_bytes([
                                            bytes[off],
                                            bytes[off + 1],
                                            bytes[off + 2],
                                            bytes[off + 3],
                                        ]) as f32
                                            / 2_147_483_648.0
                                    } else if bytes_per_sample == 3 {
                                        let raw24 = (bytes[off] as i32)
                                            | ((bytes[off + 1] as i32) << 8)
                                            | ((bytes[off + 2] as i8 as i32) << 16);
                                        raw24 as f32 / 8_388_608.0
                                    } else if bytes_per_sample == 2 {
                                        i16::from_le_bytes([bytes[off], bytes[off + 1]]) as f32
                                            / 32768.0
                                    } else if bytes_per_sample == 1 {
                                        (bytes[off] as f32 - 128.0) / 128.0
                                    } else {
                                        0.0
                                    }
                                };
                                let l = read_ch(0);
                                let r = if src_ch >= 2 { read_ch(1) } else { l };
                                stereo_src.push(l);
                                stereo_src.push(r);
                            }
                        }

                        let to_push: Vec<f32> = if src_rate == MIX_SAMPLE_RATE || src_rate == 0 {
                            stereo_src
                        } else {
                            let step = src_rate as f64 / MIX_SAMPLE_RATE as f64;
                            let est_out = ((total_frames as f64) / step).ceil() as usize + 2;
                            let mut resampled = Vec::with_capacity(est_out * 2);
                            let tf_f64 = total_frames as f64;
                            while resample_pos < tf_f64 {
                                let (l0, r0, l1, r1, frac) = if resample_pos < 0.0 {
                                    let f = (resample_pos + 1.0).clamp(0.0, 1.0) as f32;
                                    (prev_l, prev_r, stereo_src[0], stereo_src[1], f)
                                } else {
                                    let idx0 = resample_pos.floor() as usize;
                                    let f = (resample_pos - idx0 as f64) as f32;
                                    let idx1 = (idx0 + 1).min(total_frames - 1);
                                    (
                                        stereo_src[idx0 * 2],
                                        stereo_src[idx0 * 2 + 1],
                                        stereo_src[idx1 * 2],
                                        stereo_src[idx1 * 2 + 1],
                                        f,
                                    )
                                };
                                resampled.push(l0 + (l1 - l0) * frac);
                                resampled.push(r0 + (r1 - r0) * frac);
                                resample_pos += step;
                            }
                            resample_pos -= tf_f64;
                            prev_l = stereo_src[(total_frames - 1) * 2];
                            prev_r = stereo_src[(total_frames - 1) * 2 + 1];
                            resampled
                        };

                        if let Ok(mut guard) = buf.lock() {
                            guard.extend(to_push);
                            // Always drop stereo pairs (2 samples) so L/R channels never swap
                            while guard.len() > max_samples {
                                let _ = guard.pop_front();
                                let _ = guard.pop_front();
                            }
                        }
                    }
                    _ => break,
                }
            }
        }

        let _ = audio_client.stop_stream();
    })
}

/// Starts a non-blocking Overlapped Windows Named Pipe server streaming 48kHz stereo `s16le` PCM
/// mixed from WASAPI System Loopback and/or Microphone into FFmpeg, while emitting live 30Hz levels.
#[cfg(target_os = "windows")]
#[allow(clippy::too_many_arguments)]
pub fn start_wasapi_pipe_mixer(
    sink: EventSink,
    pipe_id: &str,
    capture_system: bool,
    capture_mic: bool,
    mic_device: Option<String>,
    system_muted: Arc<AtomicBool>,
    mic_muted: Arc<AtomicBool>,
) -> Result<AudioMixerHandle, String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
    use windows::Win32::Storage::FileSystem::{FILE_FLAG_OVERLAPPED, PIPE_ACCESS_OUTBOUND};
    use windows::Win32::System::Pipes::{
        CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE, PIPE_WAIT,
    };
    use windows::Win32::System::Threading::CreateEventW;

    let pipe_name = format!(r"\\.\pipe\mincapture_pcm_{pipe_id}");
    let wide_name: Vec<u16> = OsStr::new(&pipe_name)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    let pipe_handle = unsafe {
        CreateNamedPipeW(
            PCWSTR(wide_name.as_ptr()),
            PIPE_ACCESS_OUTBOUND | FILE_FLAG_OVERLAPPED,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
            1,
            131_072,
            131_072,
            0,
            None,
        )
    };
    if pipe_handle == INVALID_HANDLE_VALUE {
        return Err("Failed creating Windows Named Pipe for WASAPI audio mixer".to_string());
    }
    let raw_handle_usize = pipe_handle.0 as usize;

    let cancel_event = match PipeCancelEvent::new() {
        Ok(ev) => Arc::new(ev),
        Err(err) => {
            unsafe {
                let _ = CloseHandle(pipe_handle);
            }
            return Err(err);
        }
    };
    let cancel_writer = cancel_event.clone();
    let stop_flag = Arc::new(AtomicBool::new(false));
    let pipe_connected = Arc::new(AtomicBool::new(false));
    let sys_buf = Arc::new(Mutex::new(VecDeque::<f32>::with_capacity(32768)));
    let mic_buf = Arc::new(Mutex::new(VecDeque::<f32>::with_capacity(32768)));

    let mut threads = Vec::new();
    if capture_system {
        threads.push(spawn_wasapi_reader(
            true,
            None,
            sys_buf.clone(),
            pipe_connected.clone(),
            stop_flag.clone(),
        ));
    }
    if capture_mic {
        threads.push(spawn_wasapi_reader(
            false,
            mic_device,
            mic_buf.clone(),
            pipe_connected.clone(),
            stop_flag.clone(),
        ));
    }

    let stop_writer = stop_flag.clone();
    let connected_writer = pipe_connected.clone();
    let sys_m = system_muted.clone();
    let mic_m = mic_muted.clone();

    let writer_thread = std::thread::spawn(move || {
        let _timer = HighResTimerGuard::acquire();
        let handle = HANDLE(raw_handle_usize as *mut core::ffi::c_void);
        let Ok(io_ev) = (unsafe { CreateEventW(None, true, false, None) }) else {
            stop_writer.store(true, Ordering::SeqCst);
            unsafe {
                let _ = CloseHandle(handle);
            }
            return;
        };

        if overlapped_connect_pipe(handle, io_ev, cancel_writer.raw_handle()) {
            // Clear any pre-connection residue and enable WASAPI buffering exactly when FFmpeg attaches
            if let Ok(mut g) = sys_buf.lock() {
                g.clear();
            }
            if let Ok(mut g) = mic_buf.lock() {
                g.clear();
            }
            connected_writer.store(true, Ordering::Release);

            // 20ms pacing tick => 960 stereo frames => 1920 f32 samples => 3840 bytes s16le
            let tick_samples = (MIX_SAMPLE_RATE / 50) * MIX_CHANNELS;
            let tick_dur = Duration::from_millis(20);
            let mut next_tick = Instant::now();
            let mut last_emit = Instant::now();

            let mut sys_chunk = vec![0.0_f32; tick_samples];
            let mut mic_chunk = vec![0.0_f32; tick_samples];

            while !stop_writer.load(Ordering::Relaxed) {
                sys_chunk.fill(0.0);
                if let Ok(mut g) = sys_buf.lock() {
                    let take = g.len().min(tick_samples);
                    for slot in sys_chunk.iter_mut().take(take) {
                        if let Some(v) = g.pop_front() {
                            *slot = v;
                        }
                    }
                }

                mic_chunk.fill(0.0);
                if let Ok(mut g) = mic_buf.lock() {
                    let take = g.len().min(tick_samples);
                    for slot in mic_chunk.iter_mut().take(take) {
                        if let Some(v) = g.pop_front() {
                            *slot = v;
                        }
                    }
                }

                let (pcm, sys_lvl, mic_lvl) = mix_stereo_f32_to_s16le(
                    &sys_chunk,
                    &mic_chunk,
                    sys_m.load(Ordering::Relaxed),
                    mic_m.load(Ordering::Relaxed),
                    tick_samples,
                );

                // Full overlapped write loop: never drops partial s16le bytes and unblocks on stop
                if !overlapped_write_all(handle, &pcm, io_ev, cancel_writer.raw_handle()) {
                    break;
                }

                if last_emit.elapsed() >= Duration::from_millis(33) {
                    emit_event(
                        &sink,
                        "mincapture://audio-levels",
                        &AudioLevelsEvent {
                            system: sys_lvl,
                            mic: mic_lvl,
                        },
                    );
                    last_emit = Instant::now();
                }

                // Cumulative deadline pacing eliminates timer quantization drift
                next_tick += tick_dur;
                let now = Instant::now();
                if next_tick > now {
                    std::thread::sleep(next_tick - now);
                } else if now.duration_since(next_tick) > Duration::from_millis(200) {
                    next_tick = now;
                }
            }
        }

        stop_writer.store(true, Ordering::SeqCst);
        unsafe {
            let _ = CloseHandle(io_ev);
            let _ = CloseHandle(handle);
        }
    });

    threads.push(writer_thread);

    Ok(AudioMixerHandle {
        pipe_name,
        stop_flag,
        cancel_event,
        system_muted,
        mic_muted,
        threads,
    })
}

#[cfg(not(target_os = "windows"))]
#[allow(clippy::too_many_arguments)]
pub fn start_wasapi_pipe_mixer(
    _sink: EventSink,
    _pipe_id: &str,
    _capture_system: bool,
    _capture_mic: bool,
    _mic_device: Option<String>,
    _system_muted: Arc<AtomicBool>,
    _mic_muted: Arc<AtomicBool>,
) -> Result<AudioMixerHandle, String> {
    Err("WASAPI mixer is only available on Windows".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_mixer_soft_limits_peaks_and_respects_mute_flags() {
        let sys = vec![0.8_f32, -0.8, 0.5, -0.5];
        let mic = vec![0.7_f32, -0.7, 0.5, -0.5];

        let (pcm, sys_lvl, mic_lvl) = mix_stereo_f32_to_s16le(&sys, &mic, false, false, 4);
        assert_eq!(pcm.len(), 8);
        assert!(sys_lvl > 0.5 && mic_lvl > 0.5);

        // First sample: 0.8 + 0.7 = 1.5 -> smoothly soft-limited near full scale without overflow
        let first = i16::from_le_bytes([pcm[0], pcm[1]]);
        assert!(first >= 31_000, "soft-limited peak was {first}");

        // With system muted, only mic contributes linearly (0.7 <= 0.85 threshold)
        let (pcm_muted, sys_lvl_m, mic_lvl_m) = mix_stereo_f32_to_s16le(&sys, &mic, true, false, 4);
        assert_eq!(sys_lvl_m, 0.0);
        assert!(mic_lvl_m > 0.5);
        let first_m = i16::from_le_bytes([pcm_muted[0], pcm_muted[1]]);
        assert!((first_m - (0.7 * 32767.0) as i16).abs() <= 2);
    }
}
