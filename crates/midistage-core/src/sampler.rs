use serde::{Deserialize, Serialize};

use crate::error::MidistageError;
use crate::model::{DRUM_CHANNEL, MIDI_CHANNEL_COUNT};

const SAMPLER_MAX_VOICES: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SampleLoopMode {
    #[default]
    None,
    Continuous,
    SustainLoop,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SampleZoneConfig {
    #[serde(default = "default_root_pitch")]
    pub root_pitch: u8,
    #[serde(default)]
    pub fine_tune_cents: i16,
    #[serde(default)]
    pub key_lo: u8,
    #[serde(default = "default_key_hi")]
    pub key_hi: u8,
    #[serde(default)]
    pub vel_lo: u8,
    #[serde(default = "default_vel_hi")]
    pub vel_hi: u8,
    #[serde(default)]
    pub loop_mode: SampleLoopMode,
    #[serde(default)]
    pub loop_start: u32,
    #[serde(default)]
    pub loop_end: u32,
    #[serde(default = "default_attack_sec")]
    pub attack_sec: f32,
    #[serde(default = "default_decay_sec")]
    pub decay_sec: f32,
    #[serde(default = "default_sustain_level")]
    pub sustain_level: f32,
    #[serde(default = "default_release_sec")]
    pub release_sec: f32,
    #[serde(default = "default_gain")]
    pub gain: f32,
    #[serde(default)]
    pub pan: f32,
    #[serde(default)]
    pub is_one_shot: bool,
    #[serde(default = "default_should_track_pitch")]
    pub should_track_pitch: bool,
}

fn default_root_pitch() -> u8 {
    60
}
fn default_key_hi() -> u8 {
    127
}
fn default_vel_hi() -> u8 {
    127
}
fn default_attack_sec() -> f32 {
    0.004
}
fn default_decay_sec() -> f32 {
    0.12
}
fn default_sustain_level() -> f32 {
    0.85
}
fn default_release_sec() -> f32 {
    0.25
}
fn default_gain() -> f32 {
    1.0
}
fn default_should_track_pitch() -> bool {
    true
}

impl Default for SampleZoneConfig {
    fn default() -> Self {
        Self {
            root_pitch: default_root_pitch(),
            fine_tune_cents: 0,
            key_lo: 0,
            key_hi: default_key_hi(),
            vel_lo: 0,
            vel_hi: default_vel_hi(),
            loop_mode: SampleLoopMode::None,
            loop_start: 0,
            loop_end: 0,
            attack_sec: default_attack_sec(),
            decay_sec: default_decay_sec(),
            sustain_level: default_sustain_level(),
            release_sec: default_release_sec(),
            gain: default_gain(),
            pan: 0.0,
            is_one_shot: false,
            should_track_pitch: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SampleZone {
    pub samples_l: Vec<i16>,
    pub samples_r: Option<Vec<i16>>,
    pub sample_rate: u32,
    pub config: SampleZoneConfig,
}

impl SampleZone {
    pub fn from_interleaved_i16(
        pcm: &[i16],
        channels: u16,
        sample_rate: u32,
        mut config: SampleZoneConfig,
    ) -> Result<Self, MidistageError> {
        if pcm.is_empty() {
            return Err(MidistageError::EmptyInput);
        }
        if !(8_000..=384_000).contains(&sample_rate) {
            return Err(MidistageError::InvalidSampleRate(sample_rate));
        }
        let ch = usize::from(channels.max(1));
        let frames = pcm.len() / ch;
        if frames == 0 {
            return Err(MidistageError::EmptyInput);
        }

        let (samples_l, samples_r) = if ch == 1 {
            (pcm[..frames].to_vec(), None)
        } else {
            let mut left = Vec::with_capacity(frames);
            let mut right = Vec::with_capacity(frames);
            for frame_idx in 0..frames {
                let base = frame_idx * ch;
                left.push(pcm[base]);
                right.push(pcm[base + 1]);
            }
            (left, Some(right))
        };

        sanitize_zone_config(&mut config, frames as u32);
        Ok(Self {
            samples_l,
            samples_r,
            sample_rate,
            config,
        })
    }

    pub fn from_wav_bytes(
        wav_bytes: &[u8],
        mut config: SampleZoneConfig,
    ) -> Result<Self, MidistageError> {
        let decoded = parse_wav_pcm(wav_bytes)?;
        let frames = decoded.samples_l.len() as u32;
        sanitize_zone_config(&mut config, frames);
        Ok(Self {
            samples_l: decoded.samples_l,
            samples_r: decoded.samples_r,
            sample_rate: decoded.sample_rate,
            config,
        })
    }

    pub fn matches(&self, key: u8, velocity: u8) -> bool {
        key >= self.config.key_lo
            && key <= self.config.key_hi
            && velocity >= self.config.vel_lo
            && velocity <= self.config.vel_hi
    }

    pub fn frame_count(&self) -> usize {
        self.samples_l.len()
    }
}

fn sanitize_zone_config(config: &mut SampleZoneConfig, frames: u32) {
    config.root_pitch = config.root_pitch.min(127);
    config.key_lo = config.key_lo.min(127);
    config.key_hi = config.key_hi.min(127).max(config.key_lo);
    config.vel_lo = config.vel_lo.min(127);
    config.vel_hi = config.vel_hi.min(127).max(config.vel_lo);
    config.fine_tune_cents = config.fine_tune_cents.clamp(-1200, 1200);
    config.attack_sec = if config.attack_sec.is_finite() {
        config.attack_sec.clamp(0.0005, 10.0)
    } else {
        default_attack_sec()
    };
    config.decay_sec = if config.decay_sec.is_finite() {
        config.decay_sec.clamp(0.001, 20.0)
    } else {
        default_decay_sec()
    };
    config.sustain_level = if config.sustain_level.is_finite() {
        config.sustain_level.clamp(0.0, 1.0)
    } else {
        default_sustain_level()
    };
    config.release_sec = if config.release_sec.is_finite() {
        config.release_sec.clamp(0.002, 20.0)
    } else {
        default_release_sec()
    };
    config.gain = if config.gain.is_finite() {
        config.gain.clamp(0.0, 4.0)
    } else {
        1.0
    };
    config.pan = if config.pan.is_finite() {
        config.pan.clamp(-1.0, 1.0)
    } else {
        0.0
    };

    if config.loop_mode != SampleLoopMode::None {
        let clamped_end = if config.loop_end == 0 {
            frames
        } else {
            config.loop_end.min(frames)
        };
        let clamped_start = config.loop_start.min(clamped_end.saturating_sub(1));
        if clamped_end <= clamped_start + 1 {
            config.loop_mode = SampleLoopMode::None;
            config.loop_start = 0;
            config.loop_end = 0;
        } else {
            config.loop_start = clamped_start;
            config.loop_end = clamped_end;
        }
    }
}

#[derive(Debug, Clone)]
pub struct DecodedWav {
    pub sample_rate: u32,
    pub samples_l: Vec<i16>,
    pub samples_r: Option<Vec<i16>>,
}

/// Pure-Rust RIFF/WAVE decoder supporting PCM 8/16/24/32-bit and IEEE Float 32-bit, mono or stereo.
pub fn parse_wav_pcm(bytes: &[u8]) -> Result<DecodedWav, MidistageError> {
    if bytes.is_empty() {
        return Err(MidistageError::EmptyInput);
    }
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(MidistageError::InvalidSample(
            "expected RIFF/WAVE header".to_owned(),
        ));
    }

    let mut audio_format = 0_u16;
    let mut num_channels = 0_u16;
    let mut sample_rate = 0_u32;
    let mut bits_per_sample = 0_u16;
    let mut fmt_found = false;
    let mut data_slice: Option<&[u8]> = None;

    let mut cursor = 12_usize;
    while cursor + 8 <= bytes.len() {
        let id = &bytes[cursor..cursor + 4];
        let size = u32::from_le_bytes([
            bytes[cursor + 4],
            bytes[cursor + 5],
            bytes[cursor + 6],
            bytes[cursor + 7],
        ]) as usize;
        let payload_start = cursor + 8;
        let payload_end = payload_start.saturating_add(size).min(bytes.len());
        let payload = &bytes[payload_start..payload_end];

        if id == b"fmt " {
            if payload.len() < 16 {
                return Err(MidistageError::InvalidSample(
                    "WAV fmt chunk too short".to_owned(),
                ));
            }
            audio_format = u16::from_le_bytes([payload[0], payload[1]]);
            num_channels = u16::from_le_bytes([payload[2], payload[3]]);
            sample_rate = u32::from_le_bytes([payload[4], payload[5], payload[6], payload[7]]);
            bits_per_sample = u16::from_le_bytes([payload[14], payload[15]]);
            // Handle WAVE_FORMAT_EXTENSIBLE (0xFFFE) by inspecting the SubFormat GUID first 2 bytes.
            if audio_format == 0xFFFE && payload.len() >= 26 {
                audio_format = u16::from_le_bytes([payload[24], payload[25]]);
            }
            fmt_found = true;
        } else if id == b"data" {
            data_slice = Some(payload);
        }

        cursor = payload_end + (size & 1);
    }

    if !fmt_found {
        return Err(MidistageError::InvalidSample(
            "missing WAV fmt chunk".to_owned(),
        ));
    }
    let data = data_slice
        .ok_or_else(|| MidistageError::InvalidSample("missing WAV data chunk".to_owned()))?;
    if num_channels == 0 {
        return Err(MidistageError::InvalidSample(
            "WAV channel count must be > 0".to_owned(),
        ));
    }
    if !(8_000..=384_000).contains(&sample_rate) {
        return Err(MidistageError::InvalidSampleRate(sample_rate));
    }

    let bytes_per_sample = usize::from(bits_per_sample / 8);
    if bytes_per_sample == 0 {
        return Err(MidistageError::InvalidSample(format!(
            "unsupported WAV bit depth: {bits_per_sample}"
        )));
    }
    let ch = usize::from(num_channels);
    let frame_bytes = bytes_per_sample.saturating_mul(ch);
    let total_frames = data.len() / frame_bytes;
    if total_frames == 0 {
        return Err(MidistageError::EmptyInput);
    }

    let mut samples_l = Vec::with_capacity(total_frames);
    let mut samples_r = if ch >= 2 {
        Some(Vec::with_capacity(total_frames))
    } else {
        None
    };

    for frame_idx in 0..total_frames {
        let frame_base = frame_idx * frame_bytes;
        let left = decode_wav_sample(
            audio_format,
            bits_per_sample,
            &data[frame_base..frame_base + bytes_per_sample],
        )?;
        samples_l.push(left);
        if let Some(ref mut right_vec) = samples_r {
            let r_base = frame_base + bytes_per_sample;
            let right = decode_wav_sample(
                audio_format,
                bits_per_sample,
                &data[r_base..r_base + bytes_per_sample],
            )?;
            right_vec.push(right);
        }
    }

    Ok(DecodedWav {
        sample_rate,
        samples_l,
        samples_r,
    })
}

fn decode_wav_sample(
    audio_format: u16,
    bits_per_sample: u16,
    raw: &[u8],
) -> Result<i16, MidistageError> {
    match (audio_format, bits_per_sample) {
        (1, 8) => {
            // 8-bit WAV PCM is unsigned [0..255], center at 128.
            let centered = i16::from(raw[0]) - 128;
            Ok(centered << 8)
        }
        (1, 16) => Ok(i16::from_le_bytes([raw[0], raw[1]])),
        (1, 24) => {
            // Take top 16 bits of 24-bit signed little-endian sample.
            Ok(i16::from_le_bytes([raw[1], raw[2]]))
        }
        (1, 32) => {
            let v = i32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
            Ok((v >> 16) as i16)
        }
        (3, 32) => {
            let f = f32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
            let safe = if f.is_finite() {
                f.clamp(-1.0, 1.0)
            } else {
                0.0
            };
            Ok((safe * f32::from(i16::MAX)) as i16)
        }
        _ => Err(MidistageError::InvalidSample(format!(
            "unsupported WAV format={audio_format}, bits={bits_per_sample}"
        ))),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SamplerEnvStage {
    Idle,
    Attack,
    Decay,
    Sustain,
    Release,
}

#[derive(Debug, Clone, Copy)]
struct SamplerVoice {
    active: bool,
    zone_index: usize,
    channel: u8,
    key: u8,
    position: f64,
    base_step: f64,
    should_track_pitch: bool,
    is_one_shot: bool,
    velocity_gain: f32,
    zone_gain: f32,
    zone_pan: f32,
    stage: SamplerEnvStage,
    env: f32,
    sustained: bool,
    released: bool,
    age: u64,
}

impl Default for SamplerVoice {
    fn default() -> Self {
        Self {
            active: false,
            zone_index: 0,
            channel: 0,
            key: 0,
            position: 0.0,
            base_step: 1.0,
            should_track_pitch: true,
            is_one_shot: false,
            velocity_gain: 0.0,
            zone_gain: 1.0,
            zone_pan: 0.0,
            stage: SamplerEnvStage::Idle,
            env: 0.0,
            sustained: false,
            released: false,
            age: 0,
        }
    }
}

/// Multi-zone polyphonic sampler instrument bound to a single `(bank, program)` slot.
pub struct SamplerInstrument {
    output_sample_rate: f64,
    zones: Vec<SampleZone>,
    voices: [SamplerVoice; SAMPLER_MAX_VOICES],
    channel_volume: [f32; MIDI_CHANNEL_COUNT],
    channel_expression: [f32; MIDI_CHANNEL_COUNT],
    channel_pan: [f32; MIDI_CHANNEL_COUNT],
    channel_sustain: [bool; MIDI_CHANNEL_COUNT],
    channel_bend_ratio: [f64; MIDI_CHANNEL_COUNT],
    age_counter: u64,
}

impl SamplerInstrument {
    pub fn new(output_sample_rate: u32, zones: Vec<SampleZone>) -> Self {
        Self {
            output_sample_rate: f64::from(output_sample_rate.max(8_000)),
            zones,
            voices: [SamplerVoice::default(); SAMPLER_MAX_VOICES],
            channel_volume: [100.0 / 127.0; MIDI_CHANNEL_COUNT],
            channel_expression: [1.0; MIDI_CHANNEL_COUNT],
            channel_pan: [0.5; MIDI_CHANNEL_COUNT],
            channel_sustain: [false; MIDI_CHANNEL_COUNT],
            channel_bend_ratio: [1.0; MIDI_CHANNEL_COUNT],
            age_counter: 0,
        }
    }

    pub fn add_zone(&mut self, zone: SampleZone) {
        self.zones.push(zone);
    }

    pub fn zone_count(&self) -> usize {
        self.zones.len()
    }

    pub fn note_on(&mut self, channel: u8, key: u8, velocity: u8) {
        if velocity == 0 {
            self.note_off(channel, key);
            return;
        }
        let ch = channel & 0x0F;
        let is_drum_ch = ch == DRUM_CHANNEL;

        // Trigger every matching zone (supports multi-layer & multi-key/drum kit mapping).
        for zone_index in 0..self.zones.len() {
            let zone = &self.zones[zone_index];
            if !zone.matches(key, velocity) {
                continue;
            }
            let slot_idx = self.allocate_voice_slot();
            self.age_counter = self.age_counter.saturating_add(1);

            let should_track = zone.config.should_track_pitch && !is_drum_ch;
            let semitones = if should_track {
                f64::from(i16::from(key) - i16::from(zone.config.root_pitch))
                    + f64::from(zone.config.fine_tune_cents) / 100.0
            } else {
                f64::from(zone.config.fine_tune_cents) / 100.0
            };
            let pitch_ratio = 2.0_f64.powf(semitones / 12.0);
            let base_step = (f64::from(zone.sample_rate) / self.output_sample_rate) * pitch_ratio;
            let vel_norm = (f32::from(velocity) / 127.0).clamp(0.0, 1.0);
            let velocity_gain = vel_norm * vel_norm;

            self.voices[slot_idx] = SamplerVoice {
                active: true,
                zone_index,
                channel: ch,
                key,
                position: 0.0,
                base_step,
                should_track_pitch: should_track,
                is_one_shot: zone.config.is_one_shot,
                velocity_gain,
                zone_gain: zone.config.gain,
                zone_pan: zone.config.pan,
                stage: SamplerEnvStage::Attack,
                env: 0.0,
                sustained: false,
                released: false,
                age: self.age_counter,
            };
        }
    }

    pub fn note_off(&mut self, channel: u8, key: u8) {
        let ch = channel & 0x0F;
        let sustain_down = self.channel_sustain[usize::from(ch)];
        for voice in &mut self.voices {
            if voice.active
                && voice.channel == ch
                && voice.key == key
                && !voice.is_one_shot
                && voice.stage != SamplerEnvStage::Release
            {
                if sustain_down {
                    voice.sustained = true;
                } else {
                    voice.released = true;
                    voice.stage = SamplerEnvStage::Release;
                }
            }
        }
    }

    pub fn control_change(&mut self, channel: u8, controller: u8, value: u8) {
        let ch = usize::from(channel & 0x0F);
        match controller {
            7 => self.channel_volume[ch] = f32::from(value) / 127.0,
            10 => self.channel_pan[ch] = f32::from(value) / 127.0,
            11 => self.channel_expression[ch] = f32::from(value) / 127.0,
            64 => {
                let is_down = value >= 64;
                let was_down = self.channel_sustain[ch];
                self.channel_sustain[ch] = is_down;
                if was_down && !is_down {
                    for voice in &mut self.voices {
                        if voice.active && usize::from(voice.channel) == ch && voice.sustained {
                            voice.sustained = false;
                            voice.released = true;
                            voice.stage = SamplerEnvStage::Release;
                        }
                    }
                }
            }
            120 | 123 => {
                let immediate = controller == 120;
                for voice in &mut self.voices {
                    if voice.active && usize::from(voice.channel) == ch {
                        if immediate {
                            voice.active = false;
                            voice.stage = SamplerEnvStage::Idle;
                        } else {
                            voice.sustained = false;
                            voice.released = true;
                            voice.stage = SamplerEnvStage::Release;
                        }
                    }
                }
            }
            121 => {
                self.channel_expression[ch] = 1.0;
                self.channel_sustain[ch] = false;
                self.channel_bend_ratio[ch] = 1.0;
            }
            _ => {}
        }
    }

    pub fn pitch_bend(&mut self, channel: u8, value_14bit: u16) {
        let ch = usize::from(channel & 0x0F);
        let norm = (f64::from(value_14bit) - 8192.0) / 8192.0;
        self.channel_bend_ratio[ch] = 2.0_f64.powf((norm * 2.0) / 12.0);
    }

    pub fn all_notes_off(&mut self, immediate: bool) {
        self.channel_sustain = [false; MIDI_CHANNEL_COUNT];
        for voice in &mut self.voices {
            if voice.active {
                if immediate {
                    voice.active = false;
                    voice.stage = SamplerEnvStage::Idle;
                } else {
                    voice.sustained = false;
                    voice.released = true;
                    voice.stage = SamplerEnvStage::Release;
                }
            }
        }
    }

    pub fn active_voice_count(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
    }

    pub fn render_add(&mut self, left: &mut [f32], right: &mut [f32]) {
        let frames = left.len().min(right.len());
        if frames == 0 {
            return;
        }
        let inv_sr = (1.0 / self.output_sample_rate) as f32;

        for voice in &mut self.voices {
            if !voice.active {
                continue;
            }
            let Some(zone) = self.zones.get(voice.zone_index) else {
                voice.active = false;
                continue;
            };
            let zone_len = zone.samples_l.len();
            if zone_len == 0 {
                voice.active = false;
                continue;
            }

            let ch = usize::from(voice.channel);
            let ch_gain =
                voice.velocity_gain * voice.zone_gain * self.channel_volume[ch] * self.channel_expression[ch];
            let pan = (self.channel_pan[ch] + voice.zone_pan * 0.5).clamp(0.0, 1.0);
            let gain_l = ch_gain * (1.0 - pan).sqrt();
            let gain_r = ch_gain * pan.sqrt();
            let step = if voice.should_track_pitch {
                voice.base_step * self.channel_bend_ratio[ch]
            } else {
                voice.base_step
            };

            let attack_step = inv_sr / zone.config.attack_sec;
            let decay_step = inv_sr / zone.config.decay_sec;
            let sustain_level = zone.config.sustain_level;
            let release_step = inv_sr / zone.config.release_sec;
            let loop_mode = zone.config.loop_mode;
            let loop_start_f = f64::from(zone.config.loop_start);
            let loop_end_f = f64::from(zone.config.loop_end);
            let loop_len_f = (loop_end_f - loop_start_f).max(1.0);
            let end_limit = zone_len as f64;

            for frame_idx in 0..frames {
                match voice.stage {
                    SamplerEnvStage::Idle => {
                        voice.active = false;
                        break;
                    }
                    SamplerEnvStage::Attack => {
                        voice.env += attack_step;
                        if voice.env >= 1.0 {
                            voice.env = 1.0;
                            voice.stage = SamplerEnvStage::Decay;
                        }
                    }
                    SamplerEnvStage::Decay => {
                        if voice.is_one_shot {
                            voice.stage = SamplerEnvStage::Sustain;
                        } else {
                            voice.env -= decay_step * (1.0 - sustain_level);
                            if voice.env <= sustain_level {
                                voice.env = sustain_level;
                                voice.stage = SamplerEnvStage::Sustain;
                            }
                        }
                    }
                    SamplerEnvStage::Sustain => {}
                    SamplerEnvStage::Release => {
                        voice.env -= release_step;
                        if voice.env <= 0.0005 {
                            voice.env = 0.0;
                            voice.active = false;
                            voice.stage = SamplerEnvStage::Idle;
                            break;
                        }
                    }
                }

                let should_loop = match loop_mode {
                    SampleLoopMode::None => false,
                    SampleLoopMode::Continuous => true,
                    SampleLoopMode::SustainLoop => !voice.released,
                };

                if should_loop && voice.position >= loop_end_f {
                    voice.position = loop_start_f + ((voice.position - loop_start_f) % loop_len_f);
                }

                if voice.position >= end_limit {
                    voice.active = false;
                    voice.stage = SamplerEnvStage::Idle;
                    break;
                }

                let sample_l = hermite_sample(&zone.samples_l, voice.position);
                let sample_r = match zone.samples_r.as_ref() {
                    Some(r_buf) => hermite_sample(r_buf, voice.position),
                    None => sample_l,
                };

                left[frame_idx] += sample_l * voice.env * gain_l;
                right[frame_idx] += sample_r * voice.env * gain_r;
                voice.position += step;
            }
        }
    }

    fn allocate_voice_slot(&self) -> usize {
        if let Some(pos) = self.voices.iter().position(|v| !v.active) {
            return pos;
        }
        let mut best_idx = 0_usize;
        let mut best_score = (1_u8, u64::MAX);
        for (idx, v) in self.voices.iter().enumerate() {
            let release_prio = if v.stage == SamplerEnvStage::Release {
                0
            } else {
                1
            };
            let score = (release_prio, v.age);
            if score < best_score {
                best_score = score;
                best_idx = idx;
            }
        }
        best_idx
    }
}

/// 4-point cubic Hermite interpolation over compact `i16` PCM samples (normalized to `-1.0..=1.0`).
#[inline]
fn hermite_sample(samples: &[i16], pos: f64) -> f32 {
    let len = samples.len();
    if len == 0 {
        return 0.0;
    }
    let idx = (pos.floor() as usize).min(len - 1);
    let frac = (pos - idx as f64) as f32;

    const INV_I16: f32 = 1.0 / 32768.0;
    let y0 = f32::from(samples[idx.saturating_sub(1)]) * INV_I16;
    let y1 = f32::from(samples[idx]) * INV_I16;
    let y2 = f32::from(samples[(idx + 1).min(len - 1)]) * INV_I16;
    let y3 = f32::from(samples[(idx + 2).min(len - 1)]) * INV_I16;

    let c0 = y1;
    let c1 = 0.5 * (y2 - y0);
    let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
    let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);

    ((c3 * frac + c2) * frac + c1) * frac + c0
}

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;

    use super::*;

    fn build_test_wav_i16(sample_rate: u32, freq_hz: f32, frames: usize) -> Vec<u8> {
        let mut pcm_bytes = Vec::with_capacity(frames * 2);
        for i in 0..frames {
            let s = ((i as f32 * freq_hz / sample_rate as f32) * TAU).sin() * 0.8;
            let v = (s * f32::from(i16::MAX)) as i16;
            pcm_bytes.extend_from_slice(&v.to_le_bytes());
        }
        let data_len = pcm_bytes.len() as u32;
        let riff_len = 36 + data_len;
        let mut wav = Vec::with_capacity(44 + pcm_bytes.len());
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&riff_len.to_le_bytes());
        wav.extend_from_slice(b"WAVE");
        wav.extend_from_slice(b"fmt ");
        wav.extend_from_slice(&16_u32.to_le_bytes());
        wav.extend_from_slice(&1_u16.to_le_bytes()); // PCM
        wav.extend_from_slice(&1_u16.to_le_bytes()); // mono
        wav.extend_from_slice(&sample_rate.to_le_bytes());
        wav.extend_from_slice(&(sample_rate * 2).to_le_bytes());
        wav.extend_from_slice(&2_u16.to_le_bytes());
        wav.extend_from_slice(&16_u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_len.to_le_bytes());
        wav.extend_from_slice(&pcm_bytes);
        wav
    }

    #[test]
    fn decodes_wav_and_pitch_shifts_octave_accurately() {
        let wav = build_test_wav_i16(48_000, 440.0, 4800);
        let zone = SampleZone::from_wav_bytes(
            &wav,
            SampleZoneConfig {
                root_pitch: 69, // A4 = 440 Hz
                loop_mode: SampleLoopMode::SustainLoop,
                loop_start: 100,
                loop_end: 4700,
                attack_sec: 0.001,
                ..SampleZoneConfig::default()
            },
        )
        .unwrap();

        let mut inst = SamplerInstrument::new(48_000, vec![zone]);
        // Trigger A5 (MIDI 81 = +12 semitones -> 880 Hz).
        inst.note_on(0, 81, 110);

        let mut left = vec![0.0_f32; 2400];
        let mut right = vec![0.0_f32; 2400];
        inst.render_add(&mut left, &mut right);

        // Count rising zero crossings in steady state (samples 400..2400 = 2000 samples = 1/24 s).
        // At 880 Hz, 1/24 s should contain ~36.7 cycles (between 35 and 38).
        let mut crossings = 0_usize;
        for i in 401..2400 {
            if left[i - 1] <= 0.0 && left[i] > 0.0 {
                crossings += 1;
            }
        }
        assert!(
            (35..=38).contains(&crossings),
            "expected ~36-37 cycles at 880 Hz, got {crossings}"
        );
    }

    #[test]
    fn multi_zone_drum_kit_routes_keys_without_pitch_tracking() {
        let kick_wav = build_test_wav_i16(48_000, 80.0, 1200);
        let hihat_wav = build_test_wav_i16(48_000, 3000.0, 600);

        let kick_zone = SampleZone::from_wav_bytes(
            &kick_wav,
            SampleZoneConfig {
                root_pitch: 36,
                key_lo: 36,
                key_hi: 36,
                is_one_shot: true,
                should_track_pitch: false,
                ..SampleZoneConfig::default()
            },
        )
        .unwrap();
        let hihat_zone = SampleZone::from_wav_bytes(
            &hihat_wav,
            SampleZoneConfig {
                root_pitch: 42,
                key_lo: 42,
                key_hi: 42,
                is_one_shot: true,
                should_track_pitch: false,
                ..SampleZoneConfig::default()
            },
        )
        .unwrap();

        let mut kit = SamplerInstrument::new(48_000, vec![kick_zone]);
        kit.add_zone(hihat_zone);

        // Key 40 is unmapped -> 0 active voices.
        kit.note_on(9, 40, 100);
        assert_eq!(kit.active_voice_count(), 0);

        // Key 36 triggers kick one-shot even after immediate NoteOff.
        kit.note_on(9, 36, 120);
        kit.note_off(9, 36);
        assert_eq!(kit.active_voice_count(), 1);

        let mut left = vec![0.0_f32; 512];
        let mut right = vec![0.0_f32; 512];
        kit.render_add(&mut left, &mut right);
        let peak = left.iter().fold(0.0_f32, |a, &b| a.max(b.abs()));
        assert!(peak > 0.05);
    }
}
