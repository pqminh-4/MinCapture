use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Mutex, RwLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::events::{emit_event, EventSink};

use crate::broadcast::dsp::{
    route_channels_and_media_to_four_tracks, ChannelDspState, BROADCAST_CHANNELS,
    BROADCAST_SAMPLE_RATE,
};
use crate::broadcast::model::AudioChannelConfig;
use crate::platform::HighResTimerGuard;

struct LiveAudioCapture {
    fingerprint: String,
    ring: Arc<Mutex<VecDeque<f32>>>,
    stop_flag: Arc<AtomicBool>,
    dsp: ChannelDspState,
}

/// Fan-out sink receiving 20ms stereo `s16le` PCM chunks for all 4 isolated tracks.
pub type TrackPacket = [Vec<u8>; 4];

struct AudioWorkerHandle {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

pub struct MediaAudioEntry {
    pub ring: Arc<Mutex<VecDeque<f32>>>,
    pub volume_bits: AtomicU32,
    pub muted: AtomicBool,
}

impl MediaAudioEntry {
    pub fn new(ring: Arc<Mutex<VecDeque<f32>>>, volume: f32, muted: bool) -> Self {
        Self {
            ring,
            volume_bits: AtomicU32::new(volume.clamp(0.0, 2.0).to_bits()),
            muted: AtomicBool::new(muted),
        }
    }

    pub fn set_gain(&self, volume: f32, muted: bool) {
        self.volume_bits
            .store(volume.clamp(0.0, 2.0).to_bits(), Ordering::Relaxed);
        self.muted.store(muted, Ordering::Relaxed);
    }

    pub fn gain(&self) -> f32 {
        if self.muted.load(Ordering::Relaxed) {
            0.0
        } else {
            f32::from_bits(self.volume_bits.load(Ordering::Relaxed)).clamp(0.0, 2.0)
        }
    }
}

pub type MediaRingMap = Arc<Mutex<HashMap<String, Arc<MediaAudioEntry>>>>;

pub struct BroadcastAudioEngine {
    configs: Arc<RwLock<Vec<AudioChannelConfig>>>,
    sinks: Arc<Mutex<HashMap<String, SyncSender<TrackPacket>>>>,
    media_rings: MediaRingMap,
    worker: Option<AudioWorkerHandle>,
}

impl Default for BroadcastAudioEngine {
    fn default() -> Self {
        Self {
            configs: Arc::new(RwLock::new(Vec::new())),
            sinks: Arc::new(Mutex::new(HashMap::new())),
            media_rings: Arc::new(Mutex::new(HashMap::new())),
            worker: None,
        }
    }
}

impl BroadcastAudioEngine {
    pub fn update_channels(&self, channels: Vec<AudioChannelConfig>) {
        if let Ok(mut g) = self.configs.write() {
            *g = channels;
        }
    }

    pub fn register_sink(&self, id: String, tx: SyncSender<TrackPacket>) {
        if let Ok(mut g) = self.sinks.lock() {
            g.insert(id, tx);
        }
    }

    pub fn unregister_sink(&self, id: &str) {
        if let Ok(mut g) = self.sinks.lock() {
            g.remove(id);
        }
    }

    pub fn register_media_ring(
        &self,
        source_id: String,
        ring: Arc<Mutex<VecDeque<f32>>>,
        volume: f32,
        muted: bool,
    ) {
        if let Ok(mut g) = self.media_rings.lock() {
            g.insert(source_id, Arc::new(MediaAudioEntry::new(ring, volume, muted)));
        }
    }

    pub fn set_media_ring_gain(&self, source_id: &str, volume: f32, muted: bool) {
        if let Ok(g) = self.media_rings.lock() {
            if let Some(entry) = g.get(source_id) {
                entry.set_gain(volume, muted);
            }
        }
    }

    pub fn unregister_media_ring(&self, source_id: &str) {
        if let Ok(mut g) = self.media_rings.lock() {
            g.remove(source_id);
        }
    }

    pub fn ensure_started(&mut self, sink: EventSink) {
        if let Some(ref w) = self.worker {
            if !w.stop.load(Ordering::SeqCst) {
                return;
            }
        }
        // Per-worker stop flag guarantees rapid stop()/ensure_started() (e.g. React StrictMode)
        // can NEVER resurrect an old thread or run two parallel WASAPI mixers.
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = stop.clone();

        let configs = self.configs.clone();
        let sinks = self.sinks.clone();
        let media_rings = self.media_rings.clone();

        let thread = std::thread::spawn(move || {
            let _timer = HighResTimerGuard::acquire();
            let mut active: HashMap<String, LiveAudioCapture> = HashMap::new();
            // 20ms pacing tick => 960 stereo frames => 1920 f32 samples
            let tick_samples = (BROADCAST_SAMPLE_RATE / 50) * BROADCAST_CHANNELS;
            let tick_dur = Duration::from_millis(20);
            let mut next_tick = Instant::now();
            let mut last_meter_emit = Instant::now();

            while !stop_thread.load(Ordering::Relaxed) {
                let desired = configs.read().map(|g| g.clone()).unwrap_or_default();

                // 1. Reconcile active WASAPI capture threads with user Audio Mixer channels
                let desired_ids: HashSet<String> = desired.iter().map(|c| c.id.clone()).collect();
                let stale: Vec<String> = active
                    .keys()
                    .filter(|id| !desired_ids.contains(*id))
                    .cloned()
                    .collect();
                for id in stale {
                    if let Some(old) = active.remove(&id) {
                        old.stop_flag.store(true, Ordering::SeqCst);
                    }
                }

                for ch in &desired {
                    let fp = format!("{}::{:?}", ch.kind, ch.device_name);
                    let need_spawn = match active.get(&ch.id) {
                        Some(existing) => existing.fingerprint != fp,
                        None => true,
                    };
                    if need_spawn {
                        if let Some(old) = active.remove(&ch.id) {
                            old.stop_flag.store(true, Ordering::SeqCst);
                        }
                        let ring = Arc::new(Mutex::new(VecDeque::<f32>::with_capacity(32768)));
                        let ch_stop = Arc::new(AtomicBool::new(false));
                        spawn_channel_wasapi_reader(
                            ch.kind == "desktop_loopback",
                            ch.device_name.clone(),
                            ring.clone(),
                            ch_stop.clone(),
                        );
                        active.insert(
                            ch.id.clone(),
                            LiveAudioCapture {
                                fingerprint: fp,
                                ring,
                                stop_flag: ch_stop,
                                dsp: ChannelDspState::default(),
                            },
                        );
                    }
                }

                // Compute global negative-offset compensation: if any channel has sync_offset_ms < 0
                // (e.g. -120ms), shift ALL channels by +120ms so that channel leads by 120ms!
                let min_neg_offset = desired
                    .iter()
                    .map(|c| c.sync_offset_ms.clamp(-500, 500))
                    .min()
                    .unwrap_or(0)
                    .min(0);
                let extra_comp_ms = -min_neg_offset;

                // 2. Pull 20ms audio per channel, run real-time DSP & gather Stereo Peak/RMS dB meters
                let mut processed_bufs: Vec<(AudioChannelConfig, Vec<f32>)> =
                    Vec::with_capacity(desired.len());
                let mut meter_readings = Vec::with_capacity(desired.len());

                for ch in &desired {
                    let mut chunk = vec![0.0_f32; tick_samples];
                    if let Some(live) = active.get_mut(&ch.id) {
                        if let Ok(mut g) = live.ring.lock() {
                            let take = g.len().min(tick_samples);
                            for slot in chunk.iter_mut().take(take) {
                                if let Some(v) = g.pop_front() {
                                    *slot = v;
                                }
                            }
                        }
                        let reading =
                            live.dsp
                                .process_interleaved_with_offset(&mut chunk, ch, extra_comp_ms);
                        meter_readings.push(reading);
                    }
                    processed_bufs.push((ch.clone(), chunk));
                }

                // 2b. Pull 20ms stereo audio from any active Media Sources (MP4/WebM) with per-source volume/mute
                let mut media_bufs: Vec<Vec<f32>> = Vec::new();
                if let Ok(mg) = media_rings.lock() {
                    for entry in mg.values() {
                        let gain = entry.gain();
                        let mut mchunk = vec![0.0_f32; tick_samples];
                        let mut has_data = false;
                        if let Ok(mut g) = entry.ring.lock() {
                            let take = g.len().min(tick_samples);
                            if take > 0 {
                                has_data = true;
                                for slot in mchunk.iter_mut().take(take) {
                                    if let Some(v) = g.pop_front() {
                                        *slot = v * gain;
                                    }
                                }
                            }
                        }
                        if has_data && gain > 0.0001 {
                            media_bufs.push(mchunk);
                        }
                    }
                }

                // 3. Emit 30Hz Stereo Peak/RMS dB meters to Obsidian Audio Mixer Dock
                if last_meter_emit.elapsed() >= Duration::from_millis(33) {
                    emit_event(&sink, "mincapture://broadcast-meters", &meter_readings);
                    last_meter_emit = Instant::now();
                }

                // 4. Route through 4-track Matrix & fan-out to active Recording/Replay/RTMP sinks
                let has_sinks = sinks.lock().map(|g| !g.is_empty()).unwrap_or(false);
                if has_sinks {
                    let refs: Vec<(&AudioChannelConfig, &[f32])> = processed_bufs
                        .iter()
                        .map(|(c, b)| (c, b.as_slice()))
                        .collect();
                    let media_refs: Vec<&[f32]> =
                        media_bufs.iter().map(|b| b.as_slice()).collect();
                    let tracks =
                        route_channels_and_media_to_four_tracks(&refs, &media_refs, tick_samples);

                    if let Ok(mut g) = sinks.lock() {
                        let mut dead = Vec::new();
                        for (id, tx) in g.iter() {
                            match tx.try_send(tracks.clone()) {
                                Ok(()) => {}
                                Err(std::sync::mpsc::TrySendError::Full(_)) => {}
                                Err(std::sync::mpsc::TrySendError::Disconnected(_)) => {
                                    dead.push(id.clone());
                                }
                            }
                        }
                        for id in dead {
                            g.remove(&id);
                        }
                    }
                }

                next_tick += tick_dur;
                let now = Instant::now();
                if next_tick > now {
                    std::thread::sleep(next_tick - now);
                } else if now.duration_since(next_tick) > Duration::from_millis(200) {
                    next_tick = now;
                }
            }

            for (_, cap) in active.drain() {
                cap.stop_flag.store(true, Ordering::SeqCst);
            }
        });

        self.worker = Some(AudioWorkerHandle {
            stop,
            thread: Some(thread),
        });
    }

    pub fn stop(&mut self) {
        if let Some(mut w) = self.worker.take() {
            w.stop.store(true, Ordering::SeqCst);
            if let Some(h) = w.thread.take() {
                let _ = h.join();
            }
        }
    }
}

impl Drop for BroadcastAudioEngine {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(target_os = "windows")]
fn spawn_channel_wasapi_reader(
    is_loopback: bool,
    device_name: Option<String>,
    ring: Arc<Mutex<VecDeque<f32>>>,
    stop: Arc<AtomicBool>,
) {
    std::thread::spawn(move || {
        use wasapi::{DeviceCollection, Direction, SampleType, ShareMode, WaveFormat};

        let _timer = HighResTimerGuard::acquire();
        if wasapi::initialize_mta().is_err() {
            return;
        }

        let dev_dir = if is_loopback {
            Direction::Render
        } else {
            Direction::Capture
        };

        let device = if let Some(ref name) = device_name {
            DeviceCollection::new(&dev_dir)
                .ok()
                .and_then(|c| c.get_device_with_name(name).ok())
                .or_else(|| wasapi::get_default_device(&dev_dir).ok())
        } else {
            wasapi::get_default_device(&dev_dir).ok()
        };

        let Some(dev) = device else {
            tracing::warn!("WASAPI broadcast audio device missing (loopback={is_loopback})");
            return;
        };
        let Ok(mut client) = dev.get_iaudioclient() else {
            return;
        };

        let desired = WaveFormat::new(
            32,
            32,
            &SampleType::Float,
            BROADCAST_SAMPLE_RATE,
            BROADCAST_CHANNELS,
            None,
        );

        let mut src_rate = BROADCAST_SAMPLE_RATE;
        let mut src_ch = BROADCAST_CHANNELS;
        let mut bits_per_sample = 32usize;
        let mut is_float = true;

        // Try 48kHz Stereo Float with auto-convert first; fall back to native device mix format if rejected
        let init_ok = client
            .initialize_client(&desired, 400_000, &Direction::Capture, &ShareMode::Shared, true)
            .is_ok();

        if !init_ok {
            match client.get_mixformat() {
                Ok(native_fmt) => {
                    src_rate = native_fmt.get_samplespersec() as usize;
                    src_ch = native_fmt.get_nchannels() as usize;
                    bits_per_sample = native_fmt.get_bitspersample() as usize;
                    is_float = matches!(native_fmt.get_subformat(), Ok(SampleType::Float));
                    if client
                        .initialize_client(
                            &native_fmt,
                            400_000,
                            &Direction::Capture,
                            &ShareMode::Shared,
                            false,
                        )
                        .is_err()
                    {
                        tracing::warn!(
                            "WASAPI broadcast initialize_client failed even with native mixformat (loopback={is_loopback})"
                        );
                        return;
                    }
                }
                Err(e) => {
                    tracing::warn!("WASAPI get_mixformat failed: {e}");
                    return;
                }
            }
        }

        // CRITICAL: wasapi 0.16 always sets AUDCLNT_STREAMFLAGS_EVENTCALLBACK — SetEventHandle MUST
        // be called before start_stream(), otherwise start_stream() fails with AUDCLNT_E_EVENTHANDLE_NOT_SET.
        let Ok(h_event) = client.set_get_eventhandle() else {
            tracing::warn!(
                "WASAPI broadcast set_get_eventhandle failed (loopback={is_loopback})"
            );
            return;
        };

        let Ok(capture) = client.get_audiocaptureclient() else {
            return;
        };
        if let Err(err) = client.start_stream() {
            tracing::warn!(
                "WASAPI broadcast start_stream failed (loopback={is_loopback}): {err}"
            );
            return;
        }

        let mut raw_q: VecDeque<u8> = VecDeque::with_capacity(65536);
        // Tight 120ms max ring keeps latency bounded and prevents multi-second audio lag
        let max_samples = (BROADCAST_SAMPLE_RATE / 8) * BROADCAST_CHANNELS;
        let bytes_per_sample = (bits_per_sample / 8).max(1);
        let bytes_per_frame = bytes_per_sample * src_ch.max(1);
        // Continuous resampler state across packets eliminates 100 Hz packet-boundary clicks
        let mut resample_pos: f64 = 0.0;
        let mut prev_l: f32 = 0.0;
        let mut prev_r: f32 = 0.0;

        while !stop.load(Ordering::Relaxed) {
            // Event-driven wait with 15ms timeout (eliminates 500 wakeups/sec busy-polling)
            let _ = h_event.wait_for_event(15);
            if stop.load(Ordering::Relaxed) {
                break;
            }
            // Drain ALL queued WASAPI packets per iteration
            loop {
                match capture.get_next_nbr_frames() {
                    Ok(Some(frames)) if frames > 0 => {
                        raw_q.clear();
                        let flags = match capture.read_from_device_to_deque(&mut raw_q) {
                            Ok(flags) => flags,
                            Err(_) => break,
                        };
                        let total_frames = raw_q.len() / bytes_per_frame.max(1);
                        if total_frames == 0 {
                            continue;
                        }
                        let raw_bytes: Vec<u8> = raw_q.drain(..total_frames * bytes_per_frame).collect();

                        // Decode to stereo f32 at src_rate (supports 32f, 32i, 24i packed, 16i, 8u & SILENT flag)
                        let mut stereo_src = Vec::with_capacity(total_frames * 2);
                        if flags.silent {
                            stereo_src.resize(total_frames * 2, 0.0);
                        } else {
                            for f in 0..total_frames {
                                let base = f * bytes_per_frame;
                                let read_ch = |ch_idx: usize| -> f32 {
                                    let off = base + ch_idx * bytes_per_sample;
                                    if off + bytes_per_sample > raw_bytes.len() {
                                        return 0.0;
                                    }
                                    if is_float && bytes_per_sample == 4 {
                                        let v = f32::from_le_bytes([
                                            raw_bytes[off],
                                            raw_bytes[off + 1],
                                            raw_bytes[off + 2],
                                            raw_bytes[off + 3],
                                        ]);
                                        if v.is_finite() { v } else { 0.0 }
                                    } else if !is_float && bytes_per_sample == 4 {
                                        i32::from_le_bytes([
                                            raw_bytes[off],
                                            raw_bytes[off + 1],
                                            raw_bytes[off + 2],
                                            raw_bytes[off + 3],
                                        ]) as f32
                                            / 2_147_483_648.0
                                    } else if bytes_per_sample == 3 {
                                        // 24-bit signed little-endian packed PCM
                                        let raw24 = (raw_bytes[off] as i32)
                                            | ((raw_bytes[off + 1] as i32) << 8)
                                            | ((raw_bytes[off + 2] as i8 as i32) << 16);
                                        raw24 as f32 / 8_388_608.0
                                    } else if bytes_per_sample == 2 {
                                        i16::from_le_bytes([raw_bytes[off], raw_bytes[off + 1]]) as f32
                                            / 32768.0
                                    } else if bytes_per_sample == 1 {
                                        (raw_bytes[off] as f32 - 128.0) / 128.0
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

                        // Continuous phase-accumulating linear resampler if native rate != 48kHz
                        let to_push: Vec<f32> = if src_rate == BROADCAST_SAMPLE_RATE || src_rate == 0 {
                            stereo_src
                        } else {
                            let step = src_rate as f64 / BROADCAST_SAMPLE_RATE as f64;
                            let est_out = ((total_frames as f64) / step).ceil() as usize + 2;
                            let mut resampled = Vec::with_capacity(est_out * 2);
                            let tf_f64 = total_frames as f64;
                            while resample_pos < tf_f64 {
                                let i1 = resample_pos.floor() as isize;
                                let frac = (resample_pos - i1 as f64) as f32;
                                let (l0, r0) = if i1 <= 0 {
                                    (prev_l, prev_r)
                                } else {
                                    let idx = ((i1 - 1) as usize).min(total_frames - 1);
                                    (stereo_src[idx * 2], stereo_src[idx * 2 + 1])
                                };
                                let idx1 = (i1.max(0) as usize).min(total_frames - 1);
                                let (l1, r1) = (stereo_src[idx1 * 2], stereo_src[idx1 * 2 + 1]);
                                resampled.push(l0 + (l1 - l0) * frac);
                                resampled.push(r0 + (r1 - r0) * frac);
                                resample_pos += step;
                            }
                            resample_pos -= tf_f64;
                            prev_l = stereo_src[(total_frames - 1) * 2];
                            prev_r = stereo_src[(total_frames - 1) * 2 + 1];
                            resampled
                        };

                        if let Ok(mut g) = ring.lock() {
                            g.extend(to_push);
                            // Drop stereo pairs so L/R never swap
                            while g.len() > max_samples {
                                let _ = g.pop_front();
                                let _ = g.pop_front();
                            }
                        }
                    }
                    _ => break,
                }
            }
        }
        let _ = client.stop_stream();
    });
}

#[cfg(not(target_os = "windows"))]
fn spawn_channel_wasapi_reader(
    _is_loopback: bool,
    _device_name: Option<String>,
    _ring: Arc<Mutex<VecDeque<f32>>>,
    _stop: Arc<AtomicBool>,
) {
}
