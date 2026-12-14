use std::collections::VecDeque;

use nnnoiseless::DenoiseState;

use crate::broadcast::model::{AudioChannelConfig, ChannelMeterReading};

pub const BROADCAST_SAMPLE_RATE: usize = 48_000;
pub const BROADCAST_CHANNELS: usize = 2;
const RNNOISE_FRAME: usize = DenoiseState::FRAME_SIZE; // 480 samples @ 48kHz = 10ms

pub fn db_to_linear(db: f32) -> f32 {
    if !db.is_finite() || db <= -60.0 {
        0.0
    } else {
        // Strict clamp prevents f32::INFINITY overflow -> NaN poisoning in mixer
        let safe_db = db.clamp(-60.0, 36.0);
        10.0_f32.powf(safe_db / 20.0)
    }
}

pub fn linear_to_db(lin: f32) -> f32 {
    if !lin.is_finite() || lin <= 1e-4 {
        -60.0
    } else {
        (20.0 * lin.log10()).clamp(-60.0, 0.0)
    }
}

#[inline]
fn linear_to_db_unclamped(lin: f32) -> f32 {
    if !lin.is_finite() || lin <= 1e-4 {
        -60.0
    } else {
        (20.0 * lin.log10()).clamp(-60.0, 24.0)
    }
}

#[inline]
fn soft_limit_master(x: f32) -> f32 {
    if !x.is_finite() {
        return 0.0;
    }
    let ax = x.abs();
    if ax <= 0.88 {
        x
    } else {
        let excess = (ax - 0.88) / 0.12;
        (0.88 + 0.12 * excess.tanh()).copysign(x).clamp(-1.0, 1.0)
    }
}

pub struct ChannelDspState {
    rnnoise_l: Box<DenoiseState<'static>>,
    rnnoise_r: Box<DenoiseState<'static>>,
    in_buf_l: Vec<f32>,
    in_buf_r: Vec<f32>,
    out_buf_l: VecDeque<f32>,
    out_buf_r: VecDeque<f32>,
    gate_env: f32,
    gate_gain: f32,
    gate_hold_samples: usize,
    gate_is_open: bool,
    comp_env: f32,
    limiter_gain: f32,
    delay_line: VecDeque<f32>,
}

impl Default for ChannelDspState {
    fn default() -> Self {
        Self {
            rnnoise_l: DenoiseState::new(),
            rnnoise_r: DenoiseState::new(),
            in_buf_l: Vec::with_capacity(RNNOISE_FRAME * 2),
            in_buf_r: Vec::with_capacity(RNNOISE_FRAME * 2),
            out_buf_l: VecDeque::with_capacity(RNNOISE_FRAME * 4),
            out_buf_r: VecDeque::with_capacity(RNNOISE_FRAME * 4),
            gate_env: 0.0,
            gate_gain: 0.0,
            gate_hold_samples: 0,
            gate_is_open: false,
            comp_env: 0.0,
            limiter_gain: 1.0,
            delay_line: VecDeque::with_capacity(BROADCAST_SAMPLE_RATE * 2),
        }
    }
}

impl ChannelDspState {
    /// Processes interleaved stereo `f32` samples in-place through:
    /// Mono sum -> RNNoise AI -> Noise Gate -> Compressor -> Relative Sync Delay -> Gain -> Envelope Limiter.
    /// `extra_compensation_ms` allows negative channel `sync_offset_ms` to be realized by delaying peer channels.
    pub fn process_interleaved_with_offset(
        &mut self,
        samples: &mut [f32],
        cfg: &AudioChannelConfig,
        extra_compensation_ms: i32,
    ) -> ChannelMeterReading {
        let frames = samples.len() / 2;
        if frames == 0 {
            return ChannelMeterReading {
                channel_id: cfg.id.clone(),
                peak_left_db: -60.0,
                peak_right_db: -60.0,
                rms_left_db: -60.0,
                rms_right_db: -60.0,
                muted: cfg.muted,
            };
        }

        // Sanitize incoming samples
        for s in samples.iter_mut() {
            if !s.is_finite() {
                *s = 0.0;
            }
        }

        // 1. Optional Mono downmix (useful for single-capsule USB/Headset mics)
        if cfg.mono {
            for f in 0..frames {
                let m = 0.5 * (samples[f * 2] + samples[f * 2 + 1]);
                samples[f * 2] = m;
                samples[f * 2 + 1] = m;
            }
        }

        // 2. Real-time AI Noise Suppression (RNNoise / nnnoiseless)
        if cfg.dsp.rnnoise_enabled {
            for f in 0..frames {
                self.in_buf_l.push(samples[f * 2] * 32767.0);
                self.in_buf_r.push(samples[f * 2 + 1] * 32767.0);
            }
            while self.in_buf_l.len() >= RNNOISE_FRAME {
                let mut out_l = [0.0_f32; RNNOISE_FRAME];
                let mut out_r = [0.0_f32; RNNOISE_FRAME];
                self.rnnoise_l
                    .process_frame(&mut out_l, &self.in_buf_l[..RNNOISE_FRAME]);
                if cfg.mono {
                    out_r = out_l;
                } else {
                    self.rnnoise_r
                        .process_frame(&mut out_r, &self.in_buf_r[..RNNOISE_FRAME]);
                }
                self.in_buf_l.drain(..RNNOISE_FRAME);
                self.in_buf_r.drain(..RNNOISE_FRAME);
                for i in 0..RNNOISE_FRAME {
                    self.out_buf_l.push_back((out_l[i] / 32767.0).clamp(-1.0, 1.0));
                    self.out_buf_r.push_back((out_r[i] / 32767.0).clamp(-1.0, 1.0));
                }
            }
            for f in 0..frames {
                samples[f * 2] = self.out_buf_l.pop_front().unwrap_or(0.0);
                samples[f * 2 + 1] = self.out_buf_r.pop_front().unwrap_or(0.0);
            }
        } else if !self.in_buf_l.is_empty() || !self.out_buf_l.is_empty() {
            self.in_buf_l.clear();
            self.in_buf_r.clear();
            self.out_buf_l.clear();
            self.out_buf_r.clear();
        }

        // 3. Noise Gate (Envelope-smoothed Hysteresis Open/Close + Attack/Hold/Release)
        if cfg.dsp.noise_gate_enabled {
            let open_lin = db_to_linear(cfg.dsp.gate_open_db.clamp(-60.0, 0.0));
            let close_lin = db_to_linear(
                cfg.dsp
                    .gate_close_db
                    .min(cfg.dsp.gate_open_db - 1.0)
                    .clamp(-60.0, 0.0),
            );
            let attack_step =
                1.0 / ((cfg.dsp.gate_attack_ms.clamp(1.0, 500.0) / 1000.0) * BROADCAST_SAMPLE_RATE as f32);
            let release_step =
                1.0 / ((cfg.dsp.gate_release_ms.clamp(1.0, 1000.0) / 1000.0) * BROADCAST_SAMPLE_RATE as f32);
            let hold_max =
                ((cfg.dsp.gate_hold_ms.clamp(0.0, 1000.0) / 1000.0) * BROADCAST_SAMPLE_RATE as f32) as usize;
            // Fast 2ms attack / 25ms release detector envelope avoids chattering on AC zero-crossings
            let env_att = (-1.0 / (0.002 * BROADCAST_SAMPLE_RATE as f32)).exp();
            let env_rel = (-1.0 / (0.025 * BROADCAST_SAMPLE_RATE as f32)).exp();

            for f in 0..frames {
                let raw_peak = samples[f * 2].abs().max(samples[f * 2 + 1].abs());
                let c = if raw_peak > self.gate_env { env_att } else { env_rel };
                self.gate_env = c * self.gate_env + (1.0 - c) * raw_peak;

                if self.gate_env >= open_lin {
                    self.gate_is_open = true;
                    self.gate_hold_samples = hold_max;
                } else if self.gate_env < close_lin {
                    if self.gate_hold_samples > 0 {
                        self.gate_hold_samples -= 1;
                    } else {
                        self.gate_is_open = false;
                    }
                }

                if self.gate_is_open {
                    self.gate_gain = (self.gate_gain + attack_step).min(1.0);
                } else {
                    self.gate_gain = (self.gate_gain - release_step).max(0.0);
                }
                samples[f * 2] *= self.gate_gain;
                samples[f * 2 + 1] *= self.gate_gain;
            }
        }

        // 4. Dynamic Range Compressor
        if cfg.dsp.compressor_enabled {
            let thresh_db = cfg.dsp.comp_threshold_db.clamp(-60.0, 0.0);
            let ratio = cfg.dsp.comp_ratio.clamp(1.0, 32.0);
            let makeup = db_to_linear(cfg.dsp.comp_makeup_db.clamp(0.0, 24.0));
            let att = (-1.0
                / ((cfg.dsp.comp_attack_ms.clamp(1.0, 500.0) / 1000.0) * BROADCAST_SAMPLE_RATE as f32))
                .exp();
            let rel = (-1.0
                / ((cfg.dsp.comp_release_ms.clamp(5.0, 1000.0) / 1000.0) * BROADCAST_SAMPLE_RATE as f32))
                .exp();

            for f in 0..frames {
                let peak = samples[f * 2].abs().max(samples[f * 2 + 1].abs());
                let coeff = if peak > self.comp_env { att } else { rel };
                self.comp_env = coeff * self.comp_env + (1.0 - coeff) * peak;

                // Use unclamped dB so >0 dBFS float signals continue to compress smoothly
                let env_db = linear_to_db_unclamped(self.comp_env);
                let gain_db = if env_db > thresh_db {
                    let over = env_db - thresh_db;
                    -(over - over / ratio)
                } else {
                    0.0
                };
                let g = db_to_linear(gain_db) * makeup;
                samples[f * 2] *= g;
                samples[f * 2 + 1] *= g;
            }
        }

        // 5. Sync Offset Delay (supports both positive and relative negative offsets cleanly, exact trim!)
        let effective_delay_ms = (cfg.sync_offset_ms.clamp(-500, 500) + extra_compensation_ms)
            .clamp(0, 1000) as usize;
        if effective_delay_ms > 0 {
            let delay_samples =
                (effective_delay_ms * BROADCAST_SAMPLE_RATE / 1000) * BROADCAST_CHANNELS;
            // Immediately trim stale excess latency when offset is reduced
            while self.delay_line.len() > delay_samples {
                self.delay_line.pop_front();
            }
            while self.delay_line.len() < delay_samples {
                self.delay_line.push_back(0.0);
            }
            for s in samples.iter_mut() {
                self.delay_line.push_back(*s);
                *s = self.delay_line.pop_front().unwrap_or(0.0);
            }
        } else if !self.delay_line.is_empty() {
            self.delay_line.clear();
        }

        // 6. Channel Fader Gain + True Gain-Reduction Brickwall Limiter + Stereo Metering
        let gain = if cfg.muted {
            0.0
        } else {
            db_to_linear(cfg.gain_db.clamp(-60.0, 24.0))
        };
        let ceiling = if cfg.dsp.limiter_enabled {
            db_to_linear(cfg.dsp.limiter_ceiling_db.clamp(-20.0, 0.0)).clamp(0.1, 1.0)
        } else {
            1.0
        };
        // Smooth 40ms release envelope for gain-reduction limiting (avoids hard-clipping distortion)
        let lim_rel = (-1.0 / (0.040 * BROADCAST_SAMPLE_RATE as f32)).exp();

        let mut peak_l = 0.0_f32;
        let mut peak_r = 0.0_f32;
        let mut sq_l = 0.0_f64;
        let mut sq_r = 0.0_f64;

        for f in 0..frames {
            let mut l = samples[f * 2] * gain;
            let mut r = samples[f * 2 + 1] * gain;
            if !l.is_finite() {
                l = 0.0;
            }
            if !r.is_finite() {
                r = 0.0;
            }

            if cfg.dsp.limiter_enabled {
                let stereo_peak = l.abs().max(r.abs());
                let target_g = if stereo_peak > ceiling {
                    ceiling / stereo_peak
                } else {
                    1.0
                };
                if target_g < self.limiter_gain {
                    // Instant peak catch prevents overs
                    self.limiter_gain = target_g;
                } else {
                    self.limiter_gain =
                        lim_rel * self.limiter_gain + (1.0 - lim_rel) * target_g;
                }
                l = (l * self.limiter_gain).clamp(-ceiling, ceiling);
                r = (r * self.limiter_gain).clamp(-ceiling, ceiling);
            } else {
                l = l.clamp(-1.0, 1.0);
                r = r.clamp(-1.0, 1.0);
            }

            samples[f * 2] = l;
            samples[f * 2 + 1] = r;

            peak_l = peak_l.max(l.abs());
            peak_r = peak_r.max(r.abs());
            sq_l += (l as f64) * (l as f64);
            sq_r += (r as f64) * (r as f64);
        }

        let rms_l = (sq_l / frames as f64).sqrt() as f32;
        let rms_r = (sq_r / frames as f64).sqrt() as f32;

        ChannelMeterReading {
            channel_id: cfg.id.clone(),
            peak_left_db: linear_to_db(peak_l),
            peak_right_db: linear_to_db(peak_r),
            rms_left_db: linear_to_db(rms_l),
            rms_right_db: linear_to_db(rms_r),
            muted: cfg.muted,
        }
    }

    pub fn process_interleaved(
        &mut self,
        samples: &mut [f32],
        cfg: &AudioChannelConfig,
    ) -> ChannelMeterReading {
        self.process_interleaved_with_offset(samples, cfg, 0)
    }
}

/// Mixes N processed stereo channels + optional Media Source audio streams according to each
/// channel's 4-track routing matrix into 4 independent `s16le` PCM byte buffers.
pub fn route_channels_to_four_tracks(
    processed: &[(&AudioChannelConfig, &[f32])],
    sample_count: usize,
) -> [Vec<u8>; 4] {
    route_channels_and_media_to_four_tracks(processed, &[], sample_count)
}

pub fn route_channels_and_media_to_four_tracks(
    processed: &[(&AudioChannelConfig, &[f32])],
    media_chunks: &[&[f32]],
    sample_count: usize,
) -> [Vec<u8>; 4] {
    let mut track_f32 = [
        vec![0.0_f32; sample_count],
        vec![0.0_f32; sample_count],
        vec![0.0_f32; sample_count],
        vec![0.0_f32; sample_count],
    ];

    for (cfg, buf) in processed {
        if cfg.muted {
            continue;
        }
        let n = buf.len().min(sample_count);
        for (t_idx, enabled) in cfg.tracks.iter().enumerate() {
            if *enabled {
                let dst = &mut track_f32[t_idx];
                for i in 0..n {
                    let v = buf[i];
                    if v.is_finite() {
                        dst[i] += v;
                    }
                }
            }
        }
    }

    // Mix active MP4/WebM Media Source audio onto Track 1 (Master) & Track 4 (Media/Alerts)
    for m_buf in media_chunks {
        let n = m_buf.len().min(sample_count);
        for t_idx in [0usize, 3usize] {
            let dst = &mut track_f32[t_idx];
            for i in 0..n {
                let v = m_buf[i];
                if v.is_finite() {
                    dst[i] += v;
                }
            }
        }
    }

    let mut out = [
        Vec::with_capacity(sample_count * 2),
        Vec::with_capacity(sample_count * 2),
        Vec::with_capacity(sample_count * 2),
        Vec::with_capacity(sample_count * 2),
    ];

    for t in 0..4 {
        for &s in &track_f32[t] {
            let limited = soft_limit_master(s);
            let q = (limited * 32767.0).round().clamp(-32768.0, 32767.0) as i16;
            out[t].extend_from_slice(&q.to_le_bytes());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::broadcast::model::AudioDspConfig;

    #[test]
    fn dsp_rnnoise_gate_compressor_and_limiter_behave_cleanly() {
        let mut dsp = ChannelDspState::default();
        let cfg = AudioChannelConfig {
            id: "mic".into(),
            name: "Mic".into(),
            kind: "mic_input".into(),
            device_name: None,
            gain_db: 0.0,
            muted: false,
            mono: true,
            sync_offset_ms: 0,
            tracks: [true, false, true, false],
            dsp: AudioDspConfig {
                rnnoise_enabled: true,
                noise_gate_enabled: true,
                gate_close_db: -45.0,
                gate_open_db: -35.0,
                gate_attack_ms: 5.0,
                gate_hold_ms: 0.0,
                gate_release_ms: 5.0,
                compressor_enabled: true,
                comp_threshold_db: -18.0,
                comp_ratio: 4.0,
                comp_attack_ms: 5.0,
                comp_release_ms: 40.0,
                comp_makeup_db: 2.0,
                limiter_enabled: true,
                limiter_ceiling_db: -1.0,
            },
        };

        // Feed 960 stereo frames (20ms) of loud 440Hz sine
        let mut samples = vec![0.0_f32; 960 * 2];
        for i in 0..960 {
            let v = (2.0 * std::f32::consts::PI * 440.0 * i as f32 / 48000.0).sin() * 0.95;
            samples[i * 2] = v;
            samples[i * 2 + 1] = v;
        }

        let meter = dsp.process_interleaved(&mut samples, &cfg);
        assert!(meter.peak_left_db <= -0.95, "Limiter ceiling respected");
        assert!(samples.iter().all(|s| s.is_finite()));
    }

    #[test]
    fn dsp_extreme_gain_never_produces_nan_or_infinity() {
        let mut dsp = ChannelDspState::default();
        let cfg = AudioChannelConfig {
            id: "mic".into(),
            name: "Mic".into(),
            kind: "mic_input".into(),
            device_name: None,
            gain_db: 9999.0, // Previously overflowed to INFINITY and poisoned Track 1 with NaN!
            muted: false,
            mono: false,
            sync_offset_ms: 0,
            tracks: [true, false, false, false],
            dsp: AudioDspConfig::default(),
        };
        let mut samples = vec![0.0_f32, 0.25, -0.5, 0.0];
        let meter = dsp.process_interleaved(&mut samples, &cfg);
        assert!(samples.iter().all(|s| s.is_finite()));
        assert!(meter.peak_left_db.is_finite() && meter.rms_left_db.is_finite());
    }

    #[test]
    fn multitrack_routing_isolates_desktop_and_mic_tracks() {
        let ch_desk = AudioChannelConfig {
            id: "d".into(),
            name: "Desktop".into(),
            kind: "desktop_loopback".into(),
            device_name: None,
            gain_db: 0.0,
            muted: false,
            mono: false,
            sync_offset_ms: 0,
            tracks: [true, true, false, false],
            dsp: AudioDspConfig::default(),
        };
        let ch_mic = AudioChannelConfig {
            id: "m".into(),
            name: "Mic".into(),
            kind: "mic_input".into(),
            device_name: None,
            gain_db: 0.0,
            muted: false,
            mono: true,
            sync_offset_ms: 0,
            tracks: [true, false, true, false],
            dsp: AudioDspConfig::default(),
        };
        let desk_buf = vec![0.25_f32; 4];
        let mic_buf = vec![0.50_f32; 4];
        let tracks = route_channels_to_four_tracks(
            &[(&ch_desk, &desk_buf), (&ch_mic, &mic_buf)],
            4,
        );

        let s = |b: &[u8]| i16::from_le_bytes([b[0], b[1]]);
        // Track 1 = 0.25 + 0.50 = 0.75; Track 2 = 0.25; Track 3 = 0.50; Track 4 = 0.0
        assert!((s(&tracks[0]) - (0.75 * 32767.0) as i16).abs() <= 2);
        assert!((s(&tracks[1]) - (0.25 * 32767.0) as i16).abs() <= 2);
        assert!((s(&tracks[2]) - (0.50 * 32767.0) as i16).abs() <= 2);
        assert_eq!(s(&tracks[3]), 0);
    }
}
