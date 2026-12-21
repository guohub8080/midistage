use std::f32::consts::TAU;

use serde::{Deserialize, Serialize};

use crate::error::MidistageError;
use crate::model::MIDI_CHANNEL_COUNT;

const MAX_ALGO_VOICES: usize = 32;
const PLUCK_DELAY_LEN: usize = 2048;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum WaveShape {
    Sine,
    Triangle,
    #[default]
    Saw,
    Pulse,
    Noise,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum FilterKind {
    #[default]
    Lowpass,
    Bandpass,
    Highpass,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum FmAlgorithm {
    /// 4 -> 3 -> 2 -> 1
    Stack,
    /// (4 -> 3) + (2 -> 1)
    #[default]
    DualPair,
    /// (4 + 3 + 2) -> 1
    Branch,
    /// 4 + 3 + 2 + 1
    Parallel,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdsrConfig {
    #[serde(default = "default_attack")]
    pub attack_sec: f32,
    #[serde(default = "default_decay")]
    pub decay_sec: f32,
    #[serde(default = "default_sustain")]
    pub sustain_level: f32,
    #[serde(default = "default_release")]
    pub release_sec: f32,
}

fn default_attack() -> f32 {
    0.008
}
fn default_decay() -> f32 {
    0.18
}
fn default_sustain() -> f32 {
    0.72
}
fn default_release() -> f32 {
    0.25
}

impl Default for AdsrConfig {
    fn default() -> Self {
        Self {
            attack_sec: default_attack(),
            decay_sec: default_decay(),
            sustain_level: default_sustain(),
            release_sec: default_release(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FmOperatorConfig {
    #[serde(default = "default_ratio")]
    pub ratio: f32,
    #[serde(default)]
    pub detune_cents: f32,
    #[serde(default = "default_op_level")]
    pub level: f32,
    #[serde(default = "default_vel_sens")]
    pub velocity_sens: f32,
    #[serde(default)]
    pub envelope: AdsrConfig,
}

fn default_ratio() -> f32 {
    1.0
}
fn default_op_level() -> f32 {
    1.0
}
fn default_vel_sens() -> f32 {
    0.5
}

impl Default for FmOperatorConfig {
    fn default() -> Self {
        Self {
            ratio: default_ratio(),
            detune_cents: 0.0,
            level: default_op_level(),
            velocity_sens: default_vel_sens(),
            envelope: AdsrConfig::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "engine", rename_all = "snake_case")]
pub enum SynthEngineConfig {
    Chiptune {
        #[serde(default = "default_chip_wave")]
        waveform: WaveShape,
        #[serde(default = "default_duty", rename = "dutyCycle")]
        duty_cycle: f32,
        #[serde(default, rename = "pwmDepth")]
        pwm_depth: f32,
        #[serde(default = "default_lfo_hz", rename = "pwmRateHz")]
        pwm_rate_hz: f32,
        #[serde(default, rename = "vibratoDepthCents")]
        vibrato_depth_cents: f32,
        #[serde(default = "default_vibrato_hz", rename = "vibratoRateHz")]
        vibrato_rate_hz: f32,
        #[serde(default, rename = "arpeggioSemitones")]
        arpeggio_semitones: Vec<i8>,
        #[serde(default = "default_arp_hz", rename = "arpeggioRateHz")]
        arpeggio_rate_hz: f32,
        #[serde(default = "default_chip_quantize", rename = "bitCrushSteps")]
        bit_crush_steps: u8,
        #[serde(default)]
        envelope: AdsrConfig,
    },
    Subtractive {
        #[serde(default = "default_va_wave1", rename = "osc1Wave")]
        osc1_wave: WaveShape,
        #[serde(default = "default_va_wave2", rename = "osc2Wave")]
        osc2_wave: WaveShape,
        #[serde(default, rename = "osc2Semitones")]
        osc2_semitones: i8,
        #[serde(default = "default_detune", rename = "osc2DetuneCents")]
        osc2_detune_cents: f32,
        #[serde(default = "default_osc2_mix", rename = "osc2Mix")]
        osc2_mix: f32,
        #[serde(default = "default_duty", rename = "pulseWidth")]
        pulse_width: f32,
        #[serde(default, rename = "subMix")]
        sub_mix: f32,
        #[serde(default, rename = "noiseMix")]
        noise_mix: f32,
        #[serde(default, rename = "filterKind")]
        filter_kind: FilterKind,
        #[serde(default = "default_cutoff", rename = "cutoffHz")]
        cutoff_hz: f32,
        #[serde(default = "default_resonance", rename = "resonance")]
        resonance: f32,
        #[serde(default = "default_filter_env_hz", rename = "filterEnvAmountHz")]
        filter_env_amount_hz: f32,
        #[serde(default = "default_key_track", rename = "keyTrack")]
        key_track: f32,
        #[serde(default = "default_filter_adsr", rename = "filterEnvelope")]
        filter_envelope: AdsrConfig,
        #[serde(default, rename = "lfoRateHz")]
        lfo_rate_hz: f32,
        #[serde(default, rename = "lfoPitchCents")]
        lfo_pitch_cents: f32,
        #[serde(default, rename = "lfoFilterHz")]
        lfo_filter_hz: f32,
        #[serde(default, rename = "lfoDelaySec")]
        lfo_delay_sec: f32,
        #[serde(default, rename = "bodyFormantHz")]
        body_formant_hz: f32,
        #[serde(default, rename = "bodyFormantMix")]
        body_formant_mix: f32,
        #[serde(default)]
        envelope: AdsrConfig,
    },
    Fm {
        #[serde(default)]
        algorithm: FmAlgorithm,
        #[serde(default)]
        feedback: f32,
        #[serde(default = "default_fm_index", rename = "modulationIndex")]
        modulation_index: f32,
        #[serde(default = "default_fm_ops")]
        operators: [FmOperatorConfig; 4],
    },
    Pluck {
        #[serde(default = "default_pick_pos", rename = "pickPosition")]
        pick_position: f32,
        #[serde(default = "default_pluck_damping")]
        damping: f32,
        #[serde(default = "default_pluck_decay")]
        decay: f32,
        #[serde(default = "default_pluck_brightness")]
        brightness: f32,
        #[serde(default = "default_pluck_noise", rename = "excitationNoise")]
        excitation_noise: f32,
        #[serde(default = "default_pluck_saw", rename = "excitationSaw")]
        excitation_saw: f32,
        #[serde(default = "default_body_hz", rename = "bodyResonanceHz")]
        body_resonance_hz: f32,
        #[serde(default = "default_body_mix", rename = "bodyResonanceMix")]
        body_resonance_mix: f32,
        #[serde(default, rename = "unisonDetuneCents")]
        unison_detune_cents: f32,
        #[serde(default, rename = "hammerSoftness")]
        hammer_softness: f32,
        #[serde(default = "default_pluck_release", rename = "releaseSec")]
        release_sec: f32,
    },
    DrumKit {
        #[serde(default = "default_drum_one")]
        punch: f32,
        #[serde(default = "default_drum_one")]
        tone: f32,
        #[serde(default = "default_drum_one", rename = "decayScale")]
        decay_scale: f32,
        #[serde(default = "default_drum_one", rename = "snareSnap")]
        snare_snap: f32,
        #[serde(default = "default_drum_one", rename = "hatBrightness")]
        hat_brightness: f32,
        #[serde(default = "default_drum_one", rename = "metallicMix")]
        metallic_mix: f32,
    },
}

fn default_chip_wave() -> WaveShape {
    WaveShape::Pulse
}
fn default_duty() -> f32 {
    0.5
}
fn default_lfo_hz() -> f32 {
    4.0
}
fn default_vibrato_hz() -> f32 {
    5.5
}
fn default_arp_hz() -> f32 {
    15.0
}
fn default_chip_quantize() -> u8 {
    0
}
fn default_va_wave1() -> WaveShape {
    WaveShape::Saw
}
fn default_va_wave2() -> WaveShape {
    WaveShape::Saw
}
fn default_detune() -> f32 {
    7.0
}
fn default_osc2_mix() -> f32 {
    0.5
}
fn default_cutoff() -> f32 {
    2400.0
}
fn default_resonance() -> f32 {
    0.25
}
fn default_filter_env_hz() -> f32 {
    1800.0
}
fn default_key_track() -> f32 {
    0.4
}
fn default_filter_adsr() -> AdsrConfig {
    AdsrConfig {
        attack_sec: 0.005,
        decay_sec: 0.25,
        sustain_level: 0.25,
        release_sec: 0.2,
    }
}
fn default_fm_index() -> f32 {
    2.5
}
fn default_fm_ops() -> [FmOperatorConfig; 4] {
    [
        FmOperatorConfig {
            ratio: 1.0,
            detune_cents: 0.0,
            level: 1.0,
            velocity_sens: 0.6,
            envelope: AdsrConfig {
                attack_sec: 0.004,
                decay_sec: 0.9,
                sustain_level: 0.25,
                release_sec: 0.35,
            },
        },
        FmOperatorConfig {
            ratio: 2.0,
            detune_cents: 0.0,
            level: 0.55,
            velocity_sens: 0.8,
            envelope: AdsrConfig {
                attack_sec: 0.002,
                decay_sec: 0.35,
                sustain_level: 0.05,
                release_sec: 0.2,
            },
        },
        FmOperatorConfig {
            ratio: 1.0,
            detune_cents: 4.0,
            level: 0.7,
            velocity_sens: 0.5,
            envelope: AdsrConfig {
                attack_sec: 0.005,
                decay_sec: 1.1,
                sustain_level: 0.2,
                release_sec: 0.4,
            },
        },
        FmOperatorConfig {
            ratio: 14.0,
            detune_cents: 0.0,
            level: 0.22,
            velocity_sens: 0.9,
            envelope: AdsrConfig {
                attack_sec: 0.001,
                decay_sec: 0.08,
                sustain_level: 0.0,
                release_sec: 0.06,
            },
        },
    ]
}
fn default_pick_pos() -> f32 {
    0.22
}
fn default_pluck_damping() -> f32 {
    0.25
}
fn default_pluck_decay() -> f32 {
    0.994
}
fn default_pluck_brightness() -> f32 {
    0.75
}
fn default_pluck_noise() -> f32 {
    0.85
}
fn default_pluck_saw() -> f32 {
    0.15
}
fn default_body_hz() -> f32 {
    280.0
}
fn default_body_mix() -> f32 {
    0.2
}
fn default_pluck_release() -> f32 {
    0.22
}
fn default_drum_one() -> f32 {
    1.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SynthPatch {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub name: String,
    #[serde(default = "default_gain")]
    pub gain: f32,
    #[serde(default = "default_polyphony")]
    pub polyphony: u8,
    #[serde(default = "default_pitch_bend")]
    pub pitch_bend_semitones: f32,
    #[serde(default = "default_stereo_spread")]
    pub stereo_spread: f32,
    #[serde(flatten)]
    pub engine: SynthEngineConfig,
}

fn default_version() -> u32 {
    1
}
fn default_gain() -> f32 {
    0.75
}
fn default_polyphony() -> u8 {
    16
}
fn default_pitch_bend() -> f32 {
    2.0
}
fn default_stereo_spread() -> f32 {
    0.15
}

impl SynthPatch {
    pub fn from_json_bytes(bytes: &[u8]) -> Result<Self, MidistageError> {
        if bytes.is_empty() {
            return Err(MidistageError::EmptyInput);
        }
        let patch: Self = serde_json::from_slice(bytes)
            .map_err(|err| MidistageError::InvalidSynthPatch(err.to_string()))?;
        patch.validate()?;
        Ok(patch)
    }

    pub fn validate(&self) -> Result<(), MidistageError> {
        if self.version != 1 {
            return Err(MidistageError::InvalidSynthPatch(format!(
                "unsupported synth patch version: {} (expected 1)",
                self.version
            )));
        }
        if !self.gain.is_finite() || self.gain <= 0.0 || self.gain > 4.0 {
            return Err(MidistageError::InvalidSynthPatch(format!(
                "gain must be finite and within (0, 4], got {}",
                self.gain
            )));
        }
        if !self.pitch_bend_semitones.is_finite()
            || self.pitch_bend_semitones < 0.0
            || self.pitch_bend_semitones > 48.0
        {
            return Err(MidistageError::InvalidSynthPatch(format!(
                "pitchBendSemitones out of range: {}",
                self.pitch_bend_semitones
            )));
        }
        if let SynthEngineConfig::Fm { operators, .. } = &self.engine {
            for (idx, op) in operators.iter().enumerate() {
                if !op.ratio.is_finite() || op.ratio <= 0.0 || op.ratio > 64.0 {
                    return Err(MidistageError::InvalidSynthPatch(format!(
                        "FM operator[{idx}].ratio must be in (0, 64], got {}",
                        op.ratio
                    )));
                }
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EnvStage {
    Idle,
    Attack,
    Decay,
    Sustain,
    Release,
}

#[derive(Debug, Clone, Copy)]
struct EnvState {
    stage: EnvStage,
    value: f32,
}

impl Default for EnvState {
    fn default() -> Self {
        Self {
            stage: EnvStage::Idle,
            value: 0.0,
        }
    }
}

impl EnvState {
    fn trigger(&mut self) {
        self.stage = EnvStage::Attack;
        self.value = 0.0;
    }

    fn release(&mut self) {
        if self.stage != EnvStage::Idle {
            self.stage = EnvStage::Release;
        }
    }

    fn is_idle(&self) -> bool {
        self.stage == EnvStage::Idle
    }

    #[inline]
    fn step(&mut self, cfg: AdsrConfig, inv_sr: f32) -> f32 {
        let atk = cfg.attack_sec.max(0.001);
        let dec = cfg.decay_sec.max(0.002);
        let sus = cfg.sustain_level.clamp(0.0, 1.0);
        let rel = cfg.release_sec.max(0.003);

        match self.stage {
            EnvStage::Idle => 0.0,
            EnvStage::Attack => {
                self.value += inv_sr / atk;
                if self.value >= 1.0 {
                    self.value = 1.0;
                    self.stage = EnvStage::Decay;
                }
                self.value
            }
            EnvStage::Decay => {
                let rate = inv_sr / dec;
                self.value -= (1.0 - sus) * rate;
                if self.value <= sus {
                    self.value = sus;
                    if sus <= 0.0001 {
                        self.stage = EnvStage::Idle;
                        self.value = 0.0;
                    } else {
                        self.stage = EnvStage::Sustain;
                    }
                }
                self.value
            }
            EnvStage::Sustain => sus,
            EnvStage::Release => {
                self.value -= self.value.max(0.05) * (inv_sr / rel) * 3.5;
                if self.value <= 0.0002 {
                    self.value = 0.0;
                    self.stage = EnvStage::Idle;
                }
                self.value
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct AlgoVoice {
    active: bool,
    channel: u8,
    key: u8,
    velocity_norm: f32,
    base_freq_hz: f32,
    sustained: bool,
    age: u64,
    pan_offset: f32,

    // Oscillators / LFO / Chip state
    phase1: f32,
    phase2: f32,
    sub_phase: f32,
    lfo_phase: f32,
    arp_phase: f32,
    lfsr: u16,
    noise_seed: u32,
    noise_hold: f32,

    // SVF filter state (for Subtractive & DrumKit)
    svf_low: f32,
    svf_band: f32,
    formant_low: f32,
    formant_band: f32,
    note_age_sec: f32,

    // Amp & Filter envelopes
    amp_env: EnvState,
    filter_env: EnvState,

    // 4-op FM & 6-osc metallic drum state
    fm_phase: [f32; 4],
    fm_env: [EnvState; 4],
    fm_op4_prev: f32,
    metal_phase: [f32; 6],
    drum_env1: f32,
    drum_env2: f32,
    drum_hp_prev_x: f32,
    drum_hp_prev_y: f32,

    // Karplus-Strong pluck state (delay memory stored externally to avoid bloat on non-pluck synths)
    pluck_write_idx: usize,
    pluck_delay_samples: f32,
    pluck_lp_prev: f32,
    pluck_lp_prev_b: f32,
    pluck_dc_x: f32,
    pluck_dc_y: f32,
    pluck_body_low: f32,
    pluck_body_band: f32,
    pluck_release_gain: f32,
    pluck_releasing: bool,
    pluck_energy_samples: u32,
}

impl Default for AlgoVoice {
    fn default() -> Self {
        Self {
            active: false,
            channel: 0,
            key: 60,
            velocity_norm: 0.0,
            base_freq_hz: 261.6256,
            sustained: false,
            age: 0,
            pan_offset: 0.0,
            phase1: 0.0,
            phase2: 0.0,
            sub_phase: 0.0,
            lfo_phase: 0.0,
            arp_phase: 0.0,
            lfsr: 0x7FFF,
            noise_seed: 0x1234_5678,
            noise_hold: 0.0,
            svf_low: 0.0,
            svf_band: 0.0,
            formant_low: 0.0,
            formant_band: 0.0,
            note_age_sec: 0.0,
            amp_env: EnvState::default(),
            filter_env: EnvState::default(),
            fm_phase: [0.0; 4],
            fm_env: [EnvState::default(); 4],
            fm_op4_prev: 0.0,
            metal_phase: [0.0; 6],
            drum_env1: 0.0,
            drum_env2: 0.0,
            drum_hp_prev_x: 0.0,
            drum_hp_prev_y: 0.0,
            pluck_write_idx: 0,
            pluck_delay_samples: 168.0,
            pluck_lp_prev: 0.0,
            pluck_lp_prev_b: 0.0,
            pluck_dc_x: 0.0,
            pluck_dc_y: 0.0,
            pluck_body_low: 0.0,
            pluck_body_band: 0.0,
            pluck_release_gain: 1.0,
            pluck_releasing: false,
            pluck_energy_samples: 0,
        }
    }
}

pub struct AlgoSynthInstrument {
    sample_rate: f32,
    patch: SynthPatch,
    max_voices: usize,
    voices: Vec<AlgoVoice>,
    /// Pre-allocated fixed-size delay buffers ONLY when `patch.engine` is `Pluck`.
    pluck_lines: Vec<Box<[f32; PLUCK_DELAY_LEN]>>,
    /// Secondary detuned unison string delay buffers ONLY when `Pluck.unison_detune_cents > 0.01`.
    pluck_lines_b: Vec<Box<[f32; PLUCK_DELAY_LEN]>>,
    next_age: u64,
    // Per-channel MIDI controller states
    channel_volume: [f32; MIDI_CHANNEL_COUNT],
    channel_expression: [f32; MIDI_CHANNEL_COUNT],
    channel_pan: [f32; MIDI_CHANNEL_COUNT],
    channel_sustain: [bool; MIDI_CHANNEL_COUNT],
    channel_bend_ratio: [f32; MIDI_CHANNEL_COUNT],
    channel_mod_wheel: [f32; MIDI_CHANNEL_COUNT],
    channel_cutoff_cc: [f32; MIDI_CHANNEL_COUNT],
    channel_resonance_cc: [f32; MIDI_CHANNEL_COUNT],
}

impl AlgoSynthInstrument {
    pub fn new(sample_rate: u32, patch: SynthPatch) -> Self {
        let max_voices = usize::from(patch.polyphony).clamp(1, MAX_ALGO_VOICES);
        let (is_pluck, has_unison) = match &patch.engine {
            SynthEngineConfig::Pluck {
                unison_detune_cents,
                ..
            } => (true, *unison_detune_cents > 0.01),
            _ => (false, false),
        };
        let mut pluck_lines = Vec::new();
        let mut pluck_lines_b = Vec::new();
        if is_pluck {
            pluck_lines.reserve_exact(max_voices);
            for _ in 0..max_voices {
                pluck_lines.push(Box::new([0.0_f32; PLUCK_DELAY_LEN]));
            }
            if has_unison {
                pluck_lines_b.reserve_exact(max_voices);
                for _ in 0..max_voices {
                    pluck_lines_b.push(Box::new([0.0_f32; PLUCK_DELAY_LEN]));
                }
            }
        }
        Self {
            sample_rate: (sample_rate as f32).max(8_000.0),
            patch,
            max_voices,
            voices: vec![AlgoVoice::default(); max_voices],
            pluck_lines,
            pluck_lines_b,
            next_age: 1,
            channel_volume: [100.0 / 127.0; MIDI_CHANNEL_COUNT],
            channel_expression: [1.0; MIDI_CHANNEL_COUNT],
            channel_pan: [0.0; MIDI_CHANNEL_COUNT],
            channel_sustain: [false; MIDI_CHANNEL_COUNT],
            channel_bend_ratio: [1.0; MIDI_CHANNEL_COUNT],
            channel_mod_wheel: [0.0; MIDI_CHANNEL_COUNT],
            channel_cutoff_cc: [0.5; MIDI_CHANNEL_COUNT],
            channel_resonance_cc: [0.5; MIDI_CHANNEL_COUNT],
        }
    }

    pub fn note_on(&mut self, channel: u8, key: u8, velocity: u8) {
        if velocity == 0 {
            self.note_off(channel, key);
            return;
        }
        let ch = channel & 0x0F;
        let k = key & 0x7F;
        let vel_norm = (f32::from(velocity & 0x7F) / 127.0).clamp(0.02, 1.0);
        let freq_hz = midi_key_to_hz(k);

        // Hi-Hat choke group for DrumKit: Closed (42) or Pedal (44) immediately chokes ringing Open Hat (46).
        if matches!(self.patch.engine, SynthEngineConfig::DrumKit { .. })
            && matches!(k, 42 | 44)
        {
            for v in &mut self.voices {
                if v.active && v.key == 46 {
                    v.drum_env1 *= 0.08;
                    v.drum_env2 *= 0.08;
                    v.active = false;
                }
            }
        }

        let slot = self.allocate_voice_index(ch, k);
        let age = self.next_age;
        self.next_age = self.next_age.wrapping_add(1);

        // Gentle deterministic stereo pan spread based on key & voice slot
        let spread = self.patch.stereo_spread.clamp(0.0, 1.0);
        let key_norm = ((f32::from(k) - 60.0) / 36.0).clamp(-1.0, 1.0);
        let slot_jitter = if slot % 2 == 0 { 0.25 } else { -0.25 };
        let pan_offset = ((key_norm * 0.65 + slot_jitter) * spread).clamp(-0.7, 0.7);

        let seed = 0x9E37_79B9_u32
            .wrapping_mul(age as u32 ^ 0xA5A5_1357)
            .wrapping_add(u32::from(k) * 7919)
            | 1;

        let voice = &mut self.voices[slot];
        *voice = AlgoVoice {
            active: true,
            channel: ch,
            key: k,
            velocity_norm: vel_norm,
            base_freq_hz: freq_hz,
            sustained: false,
            age,
            pan_offset,
            lfsr: ((seed & 0x7FFF) as u16).max(1),
            noise_seed: seed,
            ..AlgoVoice::default()
        };

        match &self.patch.engine {
            SynthEngineConfig::Chiptune { .. } => {
                voice.amp_env.trigger();
            }
            SynthEngineConfig::Subtractive { .. } => {
                voice.amp_env.trigger();
                voice.filter_env.trigger();
            }
            SynthEngineConfig::Fm { .. } => {
                for env in &mut voice.fm_env {
                    env.trigger();
                }
            }
            SynthEngineConfig::Pluck {
                pick_position,
                brightness,
                excitation_noise,
                excitation_saw,
                hammer_softness,
                ..
            } => {
                let raw_delay = (self.sample_rate / freq_hz.max(24.0))
                    .clamp(4.0, (PLUCK_DELAY_LEN - 4) as f32);
                let period_int = (raw_delay.ceil() as usize).clamp(4, PLUCK_DELAY_LEN - 2);
                voice.pluck_delay_samples = raw_delay;
                voice.pluck_write_idx = period_int;
                voice.pluck_release_gain = 1.0;
                voice.pluck_releasing = false;
                voice.pluck_energy_samples = 0;

                let hammer = hammer_softness.clamp(0.0, 1.0);
                let excite = |buf: &mut [f32; PLUCK_DELAY_LEN], mut rng: u32| {
                    buf.fill(0.0);
                    let pick_idx = ((period_int as f32) * pick_position.clamp(0.04, 0.5))
                        .round()
                        .max(1.0) as usize;
                    let lp_alpha = (0.14
                        + brightness.clamp(0.0, 1.0)
                            * (1.0 - hammer * 0.55)
                            * 0.80
                            * (0.45 + 0.55 * vel_norm))
                        .clamp(0.06, 0.98);
                    let mut lp = 0.0_f32;
                    let mut mean = 0.0_f32;
                    let n_mix = excitation_noise.clamp(0.0, 1.0);
                    let s_mix = excitation_saw.clamp(0.0, 1.0);
                    let norm_mix = (n_mix + s_mix).max(0.001);

                    for (i, slot_sample) in buf.iter_mut().enumerate().take(period_int) {
                        rng = xorshift32(rng);
                        let white = ((rng >> 9) as f32 / ((1_u32 << 23) as f32)) * 2.0 - 1.0;
                        let saw = (i as f32 / period_int as f32) * 2.0 - 1.0;
                        // Optional felt-hammer half-sine strike shaping for physical piano feel
                        let hammer_shape = if hammer > 0.01 {
                            let phase = i as f32 / period_int as f32;
                            let strike = (phase * std::f32::consts::PI).sin();
                            raw_blend(1.0, strike * 1.35, hammer)
                        } else {
                            1.0
                        };
                        let raw = ((white * n_mix + saw * s_mix) / norm_mix) * hammer_shape;
                        lp += lp_alpha * (raw - lp);
                        *slot_sample = lp;
                        mean += lp;
                    }
                    mean /= period_int.max(1) as f32;
                    for item in buf.iter_mut().take(period_int) {
                        *item -= mean;
                    }
                    // Extra felt-hammer smoothing pass when hammerSoftness > 0.25
                    if hammer > 0.25 {
                        let passes = if hammer > 0.65 { 3 } else { 2 };
                        for _ in 0..passes {
                            let mut prev = buf[0];
                            for item in buf.iter_mut().take(period_int) {
                                let cur = *item;
                                *item = 0.5 * (cur + prev);
                                prev = cur;
                            }
                        }
                    }
                    // Comb filter for pick/hammer strike position along the string
                    let comb_depth = 0.65 * (1.0 - hammer * 0.45);
                    for i in (pick_idx..period_int).rev() {
                        buf[i] = (buf[i] - buf[i - pick_idx] * comb_depth) * 0.88;
                    }
                };

                if let Some(buf_a) = self.pluck_lines.get_mut(slot) {
                    excite(buf_a, seed);
                }
                if let Some(buf_b) = self.pluck_lines_b.get_mut(slot) {
                    excite(buf_b, seed.wrapping_mul(2_654_435_761) | 1);
                }
            }
            SynthEngineConfig::DrumKit { .. } => {
                voice.drum_env1 = 1.0;
                voice.drum_env2 = 1.0;
                voice.note_age_sec = 0.0;
                voice.phase1 = 0.0;
                voice.phase2 = 0.0;
                voice.metal_phase = [0.0; 6];
                voice.svf_low = 0.0;
                voice.svf_band = 0.0;
                voice.drum_hp_prev_x = 0.0;
                voice.drum_hp_prev_y = 0.0;
            }
        }
    }

    pub fn note_off(&mut self, channel: u8, key: u8) {
        // DrumKit one-shots decay naturally on short MIDI triggers (like real percussion).
        if matches!(self.patch.engine, SynthEngineConfig::DrumKit { .. }) {
            return;
        }
        let ch = channel & 0x0F;
        let k = key & 0x7F;
        let is_sustained = self.channel_sustain[usize::from(ch)];
        for voice in &mut self.voices {
            if voice.active && voice.channel == ch && voice.key == k {
                if is_sustained {
                    voice.sustained = true;
                } else {
                    release_voice(voice);
                }
            }
        }
    }

    pub fn control_change(&mut self, channel: u8, controller: u8, value: u8) {
        let ch = usize::from(channel & 0x0F);
        let norm = f32::from(value & 0x7F) / 127.0;
        match controller {
            1 => self.channel_mod_wheel[ch] = norm,
            7 => self.channel_volume[ch] = norm,
            10 => self.channel_pan[ch] = (norm * 2.0 - 1.0).clamp(-1.0, 1.0),
            11 => self.channel_expression[ch] = norm,
            64 => {
                let down = value >= 64;
                self.channel_sustain[ch] = down;
                if !down {
                    for voice in &mut self.voices {
                        if voice.active && usize::from(voice.channel) == ch && voice.sustained {
                            voice.sustained = false;
                            release_voice(voice);
                        }
                    }
                }
            }
            71 => self.channel_resonance_cc[ch] = norm,
            74 => self.channel_cutoff_cc[ch] = norm,
            120 => self.all_notes_off(true),
            121 => {
                self.channel_volume[ch] = 100.0 / 127.0;
                self.channel_expression[ch] = 1.0;
                self.channel_pan[ch] = 0.0;
                self.channel_sustain[ch] = false;
                self.channel_bend_ratio[ch] = 1.0;
                self.channel_mod_wheel[ch] = 0.0;
                self.channel_cutoff_cc[ch] = 0.5;
                self.channel_resonance_cc[ch] = 0.5;
            }
            123 => {
                for voice in &mut self.voices {
                    if voice.active && usize::from(voice.channel) == ch {
                        voice.sustained = false;
                        release_voice(voice);
                    }
                }
            }
            _ => {}
        }
    }

    pub fn pitch_bend(&mut self, channel: u8, value_14bit: u16) {
        let ch = usize::from(channel & 0x0F);
        let centered = (f32::from(value_14bit.min(16383)) - 8192.0) / 8192.0;
        let semitones = centered * self.patch.pitch_bend_semitones;
        self.channel_bend_ratio[ch] = 2.0_f32.powf(semitones / 12.0);
    }

    pub fn all_notes_off(&mut self, immediate: bool) {
        self.channel_sustain.fill(false);
        for voice in &mut self.voices {
            if immediate {
                voice.active = false;
                voice.sustained = false;
            } else if voice.active {
                voice.sustained = false;
                release_voice(voice);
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
        let inv_sr = 1.0 / self.sample_rate;
        let master_gain = self.patch.gain * 0.32;

        for idx in 0..self.max_voices {
            if !self.voices[idx].active {
                continue;
            }
            let ch = usize::from(self.voices[idx].channel);
            let ch_gain = master_gain
                * self.channel_volume[ch]
                * self.channel_expression[ch]
                * (0.20 + 0.80 * self.voices[idx].velocity_norm);
            let bend_ratio = self.channel_bend_ratio[ch];
            let mod_wheel = self.channel_mod_wheel[ch];
            let cutoff_cc = self.channel_cutoff_cc[ch];
            let res_cc = self.channel_resonance_cc[ch];

            let pan = (self.channel_pan[ch] + self.voices[idx].pan_offset).clamp(-1.0, 1.0);
            let angle = (pan + 1.0) * 0.25 * std::f32::consts::PI;
            let gain_l = angle.cos() * ch_gain;
            let gain_r = angle.sin() * ch_gain;

            let voice = &mut self.voices[idx];
            match &self.patch.engine {
                SynthEngineConfig::Chiptune {
                    waveform,
                    duty_cycle,
                    pwm_depth,
                    pwm_rate_hz,
                    vibrato_depth_cents,
                    vibrato_rate_hz,
                    arpeggio_semitones,
                    arpeggio_rate_hz,
                    bit_crush_steps,
                    envelope,
                } => {
                    let arp_len = arpeggio_semitones.len().min(8);
                    let vib_cents = vibrato_depth_cents + mod_wheel * 35.0;
                    for f in 0..frames {
                        let env = voice.amp_env.step(*envelope, inv_sr);
                        if voice.amp_env.is_idle() {
                            voice.active = false;
                            break;
                        }
                        voice.lfo_phase = wrap_phase(voice.lfo_phase + vibrato_rate_hz.max(0.1) * inv_sr);
                        let vib_ratio = if vib_cents.abs() > 0.01 {
                            2.0_f32.powf(((voice.lfo_phase * TAU).sin() * vib_cents) / 1200.0)
                        } else {
                            1.0
                        };
                        let arp_ratio = if arp_len > 1 {
                            voice.arp_phase += arpeggio_rate_hz.max(1.0) * inv_sr;
                            let step = (voice.arp_phase as usize) % arp_len;
                            2.0_f32.powf(f32::from(arpeggio_semitones[step]) / 12.0)
                        } else {
                            1.0
                        };
                        let freq = (voice.base_freq_hz * bend_ratio * vib_ratio * arp_ratio)
                            .clamp(20.0, self.sample_rate * 0.45);
                        let dt = freq * inv_sr;
                        voice.phase1 = wrap_phase(voice.phase1 + dt);

                        let duty = if *pwm_depth > 0.001 {
                            voice.phase2 = wrap_phase(voice.phase2 + pwm_rate_hz.max(0.05) * inv_sr);
                            (duty_cycle + (voice.phase2 * TAU).sin() * pwm_depth * 0.35).clamp(0.08, 0.92)
                        } else {
                            duty_cycle.clamp(0.08, 0.92)
                        };

                        let mut sample = match waveform {
                            WaveShape::Sine => (voice.phase1 * TAU).sin(),
                            WaveShape::Triangle => 1.0 - 4.0 * (voice.phase1 - 0.5).abs(),
                            WaveShape::Saw => poly_blep_saw(voice.phase1, dt),
                            WaveShape::Pulse => poly_blep_pulse(voice.phase1, dt, duty),
                            WaveShape::Noise => {
                                // Clocked 15-bit LFSR noise (authentic NES/GameBoy metallic/white noise)
                                if voice.phase1 < dt {
                                    let bit = (voice.lfsr ^ (voice.lfsr >> 1)) & 1;
                                    voice.lfsr = (voice.lfsr >> 1) | (bit << 14);
                                    voice.noise_hold = if (voice.lfsr & 1) == 0 { 0.85 } else { -0.85 };
                                }
                                voice.noise_hold
                            }
                        };
                        if *bit_crush_steps >= 2 {
                            let steps = f32::from(*bit_crush_steps);
                            sample = (sample * steps).round() / steps;
                        }
                        let out = sample * env;
                        left[f] += out * gain_l;
                        right[f] += out * gain_r;
                    }
                }
                SynthEngineConfig::Subtractive {
                    osc1_wave,
                    osc2_wave,
                    osc2_semitones,
                    osc2_detune_cents,
                    osc2_mix,
                    pulse_width,
                    sub_mix,
                    noise_mix,
                    filter_kind,
                    cutoff_hz,
                    resonance,
                    filter_env_amount_hz,
                    key_track,
                    filter_envelope,
                    lfo_rate_hz,
                    lfo_pitch_cents,
                    lfo_filter_hz,
                    lfo_delay_sec,
                    body_formant_hz,
                    body_formant_mix,
                    envelope,
                } => {
                    let osc2_ratio =
                        2.0_f32.powf((f32::from(*osc2_semitones) * 100.0 + osc2_detune_cents) / 1200.0);
                    let pw = pulse_width.clamp(0.08, 0.92);
                    // CC74 centered at 0.5 -> multiplicative multiplier [0.25x .. 4.0x]
                    let cc_cutoff_mul = 2.0_f32.powf((cutoff_cc - 0.5) * 4.0);
                    let base_q = (resonance + (res_cc - 0.5) * 0.7).clamp(0.02, 0.92);
                    let q_damp = (1.0 - base_q).max(0.08) * 1.8;
                    let key_track_hz =
                        (voice.base_freq_hz - 261.6256) * key_track.clamp(0.0, 1.5) * 1.5;
                    let eff_lfo_pitch = lfo_pitch_cents + mod_wheel * 35.0;
                    let eff_lfo_rate = if lfo_rate_hz.abs() > 0.01 { *lfo_rate_hz } else { 5.2 };
                    let formant_mix = body_formant_mix.clamp(0.0, 0.85);
                    let formant_f = if formant_mix > 0.001 && *body_formant_hz > 60.0 {
                        (2.0 * (std::f32::consts::PI * body_formant_hz.clamp(80.0, 4000.0) * inv_sr)
                            .sin())
                        .clamp(0.004, 0.72)
                    } else {
                        0.0
                    };
                    let lfo_delay = lfo_delay_sec.max(0.0);

                    for f in 0..frames {
                        let a_env = voice.amp_env.step(*envelope, inv_sr);
                        if voice.amp_env.is_idle() {
                            voice.active = false;
                            break;
                        }
                        let f_env = voice.filter_env.step(*filter_envelope, inv_sr);
                        voice.note_age_sec += inv_sr;

                        voice.lfo_phase = wrap_phase(voice.lfo_phase + eff_lfo_rate * inv_sr);
                        let lfo_ramp = if lfo_delay > 0.005 {
                            ((voice.note_age_sec - lfo_delay * 0.4) / lfo_delay).clamp(0.0, 1.0)
                        } else {
                            1.0
                        };
                        let lfo = (voice.lfo_phase * TAU).sin() * lfo_ramp;
                        let pitch_mod = if eff_lfo_pitch.abs() > 0.01 {
                            2.0_f32.powf((lfo * eff_lfo_pitch) / 1200.0)
                        } else {
                            1.0
                        };

                        let freq1 = (voice.base_freq_hz * bend_ratio * pitch_mod)
                            .clamp(20.0, self.sample_rate * 0.45);
                        let dt1 = freq1 * inv_sr;
                        voice.phase1 = wrap_phase(voice.phase1 + dt1);
                        let s1 = eval_va_wave(*osc1_wave, voice.phase1, dt1, pw, &mut voice.noise_seed);

                        let s2 = if *osc2_mix > 0.001 {
                            let dt2 = (freq1 * osc2_ratio).clamp(20.0, self.sample_rate * 0.45) * inv_sr;
                            voice.phase2 = wrap_phase(voice.phase2 + dt2);
                            eval_va_wave(*osc2_wave, voice.phase2, dt2, pw, &mut voice.noise_seed)
                                * osc2_mix.clamp(0.0, 1.0)
                        } else {
                            0.0
                        };

                        let s_sub = if *sub_mix > 0.001 {
                            let dt_sub = (freq1 * 0.5).max(15.0) * inv_sr;
                            voice.sub_phase = wrap_phase(voice.sub_phase + dt_sub);
                            poly_blep_pulse(voice.sub_phase, dt_sub, 0.5) * sub_mix.clamp(0.0, 1.0)
                        } else {
                            0.0
                        };

                        let s_noise = if *noise_mix > 0.001 {
                            voice.noise_seed = xorshift32(voice.noise_seed);
                            let n = ((voice.noise_seed >> 9) as f32 / ((1_u32 << 23) as f32)) * 2.0 - 1.0;
                            n * noise_mix.clamp(0.0, 1.0)
                        } else {
                            0.0
                        };

                        let mix_norm = 1.0 + osc2_mix.clamp(0.0, 1.0) + sub_mix.clamp(0.0, 1.0) * 0.7;
                        let osc_in = (s1 + s2 + s_sub + s_noise) / mix_norm;

                        let vel_env = filter_env_amount_hz * (0.35 + 0.65 * voice.velocity_norm);
                        let eff_cutoff = ((cutoff_hz + key_track_hz + f_env * vel_env + lfo * lfo_filter_hz)
                            * cc_cutoff_mul)
                            .clamp(45.0, self.sample_rate * 0.42);
                        let f_coeff = (2.0 * (std::f32::consts::PI * eff_cutoff * inv_sr).sin())
                            .clamp(0.002, 0.85);

                        // Two-pass oversampled Chamberlin SVF for stability at high resonance
                        let mut filtered = 0.0_f32;
                        for _ in 0..2 {
                            let hp = osc_in - voice.svf_low - q_damp * voice.svf_band;
                            voice.svf_band += f_coeff * 0.5 * hp;
                            voice.svf_low += f_coeff * 0.5 * voice.svf_band;
                            filtered = match filter_kind {
                                FilterKind::Lowpass => voice.svf_low,
                                FilterKind::Bandpass => voice.svf_band,
                                FilterKind::Highpass => hp,
                            };
                        }

                        // Optional acoustic wooden body formant resonator (gives violin/cello warmth)
                        let shaped = if formant_f > 0.0 {
                            let f_hp = filtered - voice.formant_low - 0.55 * voice.formant_band;
                            voice.formant_band += formant_f * f_hp;
                            voice.formant_low += formant_f * voice.formant_band;
                            filtered * (1.0 - formant_mix * 0.35) + voice.formant_band * formant_mix
                        } else {
                            filtered
                        };

                        let out = shaped.clamp(-2.0, 2.0) * a_env;
                        left[f] += out * gain_l;
                        right[f] += out * gain_r;
                    }
                }
                SynthEngineConfig::Fm {
                    algorithm,
                    feedback,
                    modulation_index,
                    operators,
                } => {
                    let fb_amt = feedback.clamp(0.0, 1.0) * 1.4;
                    let mod_idx = modulation_index.clamp(0.0, 12.0) * (0.5 + cutoff_cc);
                    let op_vel_gain: [f32; 4] = [
                        operators[0].level * vel_scale(voice.velocity_norm, operators[0].velocity_sens),
                        operators[1].level * vel_scale(voice.velocity_norm, operators[1].velocity_sens),
                        operators[2].level * vel_scale(voice.velocity_norm, operators[2].velocity_sens),
                        operators[3].level * vel_scale(voice.velocity_norm, operators[3].velocity_sens),
                    ];
                    let op_ratios: [f32; 4] = [
                        operators[0].ratio * 2.0_f32.powf(operators[0].detune_cents / 1200.0),
                        operators[1].ratio * 2.0_f32.powf(operators[1].detune_cents / 1200.0),
                        operators[2].ratio * 2.0_f32.powf(operators[2].detune_cents / 1200.0),
                        operators[3].ratio * 2.0_f32.powf(operators[3].detune_cents / 1200.0),
                    ];

                    for f in 0..frames {
                        let e0 = voice.fm_env[0].step(operators[0].envelope, inv_sr);
                        let e1 = voice.fm_env[1].step(operators[1].envelope, inv_sr);
                        let e2 = voice.fm_env[2].step(operators[2].envelope, inv_sr);
                        let e3 = voice.fm_env[3].step(operators[3].envelope, inv_sr);

                        let carriers_idle = match algorithm {
                            FmAlgorithm::Stack | FmAlgorithm::Branch => voice.fm_env[0].is_idle(),
                            FmAlgorithm::DualPair => {
                                voice.fm_env[0].is_idle() && voice.fm_env[2].is_idle()
                            }
                            FmAlgorithm::Parallel => {
                                voice.fm_env[0].is_idle()
                                    && voice.fm_env[1].is_idle()
                                    && voice.fm_env[2].is_idle()
                                    && voice.fm_env[3].is_idle()
                            }
                        };
                        if carriers_idle {
                            voice.active = false;
                            break;
                        }

                        voice.lfo_phase = wrap_phase(voice.lfo_phase + 5.2 * inv_sr);
                        let vib = if mod_wheel > 0.01 {
                            2.0_f32.powf(((voice.lfo_phase * TAU).sin() * mod_wheel * 35.0) / 1200.0)
                        } else {
                            1.0
                        };
                        let base = voice.base_freq_hz * bend_ratio * vib;
                        for op_i in 0..4 {
                            voice.fm_phase[op_i] =
                                wrap_phase(voice.fm_phase[op_i] + base * op_ratios[op_i] * inv_sr);
                        }

                        // Operator 4 (index 3) with optional self-feedback
                        let out4 = (voice.fm_phase[3] * TAU + voice.fm_op4_prev * fb_amt).sin()
                            * e3
                            * op_vel_gain[3];
                        voice.fm_op4_prev = out4;

                        let out = match algorithm {
                            FmAlgorithm::Stack => {
                                let out3 = (voice.fm_phase[2] * TAU + out4 * mod_idx).sin()
                                    * e2
                                    * op_vel_gain[2];
                                let out2 = (voice.fm_phase[1] * TAU + out3 * mod_idx).sin()
                                    * e1
                                    * op_vel_gain[1];
                                (voice.fm_phase[0] * TAU + out2 * mod_idx).sin() * e0 * op_vel_gain[0]
                            }
                            FmAlgorithm::DualPair => {
                                let out3 = (voice.fm_phase[2] * TAU + out4 * mod_idx).sin()
                                    * e2
                                    * op_vel_gain[2];
                                let out2 = (voice.fm_phase[1] * TAU).sin() * e1 * op_vel_gain[1];
                                let out1 = (voice.fm_phase[0] * TAU + out2 * mod_idx).sin()
                                    * e0
                                    * op_vel_gain[0];
                                (out1 + out3) * 0.65
                            }
                            FmAlgorithm::Branch => {
                                let out3 = (voice.fm_phase[2] * TAU).sin() * e2 * op_vel_gain[2];
                                let out2 = (voice.fm_phase[1] * TAU).sin() * e1 * op_vel_gain[1];
                                (voice.fm_phase[0] * TAU + (out2 + out3 + out4) * mod_idx).sin()
                                    * e0
                                    * op_vel_gain[0]
                            }
                            FmAlgorithm::Parallel => {
                                let out3 = (voice.fm_phase[2] * TAU).sin() * e2 * op_vel_gain[2];
                                let out2 = (voice.fm_phase[1] * TAU).sin() * e1 * op_vel_gain[1];
                                let out1 = (voice.fm_phase[0] * TAU).sin() * e0 * op_vel_gain[0];
                                (out1 + out2 + out3 + out4) * 0.45
                            }
                        };

                        left[f] += out * gain_l;
                        right[f] += out * gain_r;
                    }
                }
                SynthEngineConfig::Pluck {
                    damping,
                    decay,
                    body_resonance_hz,
                    body_resonance_mix,
                    unison_detune_cents,
                    release_sec,
                    ..
                } => {
                    let Some(delay_buf_a) = self.pluck_lines.get_mut(idx) else {
                        voice.active = false;
                        continue;
                    };
                    let mut delay_buf_b = self.pluck_lines_b.get_mut(idx);
                    // Higher notes decay slightly faster like real acoustic strings
                    let key_decay_comp = ((f32::from(voice.key) - 48.0).max(0.0) / 72.0) * 0.008;
                    let base_decay = (decay.clamp(0.92, 0.9994) - key_decay_comp).clamp(0.90, 0.9994);
                    // CC74 brightens/darkens string damping in real time
                    let eff_damp = (damping.clamp(0.02, 0.92) * (1.5 - cutoff_cc)).clamp(0.02, 0.95);
                    let rel_step = inv_sr / release_sec.max(0.02);
                    let body_f = (2.0 * (std::f32::consts::PI * body_resonance_hz.clamp(80.0, 2200.0) * inv_sr).sin())
                        .clamp(0.005, 0.7);
                    let body_mix = body_resonance_mix.clamp(0.0, 0.8);

                    let detune = unison_detune_cents.clamp(0.0, 30.0);
                    let freq_a = if delay_buf_b.is_some() {
                        voice.base_freq_hz * bend_ratio * 2.0_f32.powf((-detune * 0.45) / 1200.0)
                    } else {
                        voice.base_freq_hz * bend_ratio
                    };
                    let freq_b = voice.base_freq_hz * bend_ratio * 2.0_f32.powf((detune * 0.55) / 1200.0);
                    let delay_a = ((self.sample_rate / freq_a.max(24.0)) - 0.5 * eff_damp)
                        .clamp(3.0, (PLUCK_DELAY_LEN - 4) as f32);
                    let delay_b = ((self.sample_rate / freq_b.max(24.0)) - 0.5 * eff_damp)
                        .clamp(3.0, (PLUCK_DELAY_LEN - 4) as f32);

                    let mut peak_block = 0.0_f32;
                    for f in 0..frames {
                        let w = voice.pluck_write_idx;
                        let delayed_a = read_delay_linear(delay_buf_a, w, delay_a);
                        let lp_a = delayed_a * (1.0 - eff_damp) + voice.pluck_lp_prev * eff_damp;
                        voice.pluck_lp_prev = lp_a;
                        delay_buf_a[w] = lp_a * base_decay;

                        let (sig_l, sig_r) = if let Some(ref mut buf_b) = delay_buf_b {
                            let delayed_b = read_delay_linear(buf_b, w, delay_b);
                            let lp_b =
                                delayed_b * (1.0 - eff_damp) + voice.pluck_lp_prev_b * eff_damp;
                            voice.pluck_lp_prev_b = lp_b;
                            buf_b[w] = lp_b * base_decay;
                            // Rich dual-string stereo piano/guitar beating
                            (delayed_a * 0.65 + delayed_b * 0.35, delayed_a * 0.35 + delayed_b * 0.65)
                        } else {
                            (delayed_a, delayed_a)
                        };
                        voice.pluck_write_idx = (w + 1) % PLUCK_DELAY_LEN;

                        let mono_for_body = 0.5 * (sig_l + sig_r);
                        let dc_mono = mono_for_body - voice.pluck_dc_x + 0.995 * voice.pluck_dc_y;
                        voice.pluck_dc_x = mono_for_body;
                        voice.pluck_dc_y = dc_mono;
                        let stereo_diff = 0.5 * (sig_l - sig_r);

                        let body_mono = if body_mix > 0.001 {
                            let hp = dc_mono - voice.pluck_body_low - 0.55 * voice.pluck_body_band;
                            voice.pluck_body_band += body_f * hp;
                            voice.pluck_body_low += body_f * voice.pluck_body_band;
                            dc_mono * (1.0 - body_mix * 0.35) + voice.pluck_body_band * body_mix
                        } else {
                            dc_mono
                        };

                        if voice.pluck_releasing {
                            voice.pluck_release_gain -= rel_step * 2.5 * voice.pluck_release_gain.max(0.05);
                            if voice.pluck_release_gain <= 0.0005 {
                                voice.active = false;
                                break;
                            }
                        }

                        let out_l = (body_mono + stereo_diff) * voice.pluck_release_gain * 1.45;
                        let out_r = (body_mono - stereo_diff) * voice.pluck_release_gain * 1.45;
                        peak_block = peak_block.max(out_l.abs().max(out_r.abs()));
                        left[f] += out_l * gain_l;
                        right[f] += out_r * gain_r;
                    }

                    voice.pluck_energy_samples = voice.pluck_energy_samples.saturating_add(frames as u32);
                    if voice.pluck_energy_samples > (self.sample_rate * 0.15) as u32 && peak_block < 0.0003 {
                        voice.active = false;
                    }
                }
                SynthEngineConfig::DrumKit {
                    punch,
                    tone,
                    decay_scale,
                    snare_snap,
                    hat_brightness,
                    metallic_mix,
                } => {
                    let punch_k = punch.clamp(0.4, 2.2);
                    let tone_k = tone.clamp(0.5, 2.0);
                    let dec_k = decay_scale.clamp(0.3, 2.5);
                    let snap_k = snare_snap.clamp(0.0, 1.8);
                    let hat_b = hat_brightness.clamp(0.3, 1.8);
                    let metal_k = metallic_mix.clamp(0.0, 1.8);

                    render_drum_voice(
                        voice,
                        left,
                        right,
                        frames,
                        inv_sr,
                        gain_l,
                        gain_r,
                        DrumVoiceParams {
                            punch: punch_k,
                            tone: tone_k,
                            decay_scale: dec_k,
                            snare_snap: snap_k,
                            hat_brightness: hat_b,
                            metallic_mix: metal_k,
                        },
                    );
                }
            }
        }
    }

    fn allocate_voice_index(&self, channel: u8, key: u8) -> usize {
        if let Some(pos) = self
            .voices
            .iter()
            .position(|v| v.active && v.channel == channel && v.key == key)
        {
            return pos;
        }
        if let Some(pos) = self.voices.iter().position(|v| !v.active) {
            return pos;
        }
        self.voices
            .iter()
            .enumerate()
            .min_by_key(|(_, v)| v.age)
            .map_or(0, |(idx, _)| idx)
    }
}

fn release_voice(voice: &mut AlgoVoice) {
    voice.amp_env.release();
    voice.filter_env.release();
    for env in &mut voice.fm_env {
        env.release();
    }
    voice.pluck_releasing = true;
}

#[inline]
fn wrap_phase(p: f32) -> f32 {
    if !(0.0..1.0).contains(&p) {
        p - p.floor()
    } else {
        p
    }
}

#[inline]
fn midi_key_to_hz(key: u8) -> f32 {
    440.0 * 2.0_f32.powf((f32::from(key) - 69.0) / 12.0)
}

#[inline]
fn vel_scale(vel_norm: f32, sens: f32) -> f32 {
    let s = sens.clamp(0.0, 1.0);
    (1.0 - s) + s * vel_norm
}

#[inline]
fn poly_blep(t: f32, dt: f32) -> f32 {
    if dt <= 0.0 {
        return 0.0;
    }
    if t < dt {
        let x = t / dt;
        x + x - x * x - 1.0
    } else if t > 1.0 - dt {
        let x = (t - 1.0) / dt;
        x * x + x + x + 1.0
    } else {
        0.0
    }
}

#[inline]
fn poly_blep_saw(phase: f32, dt: f32) -> f32 {
    (2.0 * phase - 1.0) - poly_blep(phase, dt)
}

#[inline]
fn poly_blep_pulse(phase: f32, dt: f32, duty: f32) -> f32 {
    let raw = if phase < duty { 1.0 } else { -1.0 };
    let shifted = wrap_phase(phase + (1.0 - duty));
    raw + poly_blep(phase, dt) - poly_blep(shifted, dt)
}

#[inline]
fn eval_va_wave(wave: WaveShape, phase: f32, dt: f32, pw: f32, seed: &mut u32) -> f32 {
    match wave {
        WaveShape::Sine => (phase * TAU).sin(),
        WaveShape::Triangle => 1.0 - 4.0 * (phase - 0.5).abs(),
        WaveShape::Saw => poly_blep_saw(phase, dt),
        WaveShape::Pulse => poly_blep_pulse(phase, dt, pw),
        WaveShape::Noise => {
            *seed = xorshift32(*seed);
            ((*seed >> 9) as f32 / ((1_u32 << 23) as f32)) * 2.0 - 1.0
        }
    }
}

#[inline]
fn xorshift32(mut state: u32) -> u32 {
    if state == 0 {
        state = 0x6D2B_79F5;
    }
    state ^= state << 13;
    state ^= state >> 17;
    state ^= state << 5;
    state
}

#[inline]
fn raw_blend(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[inline]
fn read_delay_linear(buf: &[f32; PLUCK_DELAY_LEN], write_idx: usize, delay_len: f32) -> f32 {
    let read_pos = (write_idx as f32 + PLUCK_DELAY_LEN as f32 - delay_len) % PLUCK_DELAY_LEN as f32;
    let idx0 = read_pos as usize;
    let idx1 = (idx0 + 1) % PLUCK_DELAY_LEN;
    let frac = read_pos - idx0 as f32;
    buf[idx0] + (buf[idx1] - buf[idx0]) * frac
}

#[derive(Clone, Copy)]
struct DrumVoiceParams {
    punch: f32,
    tone: f32,
    decay_scale: f32,
    snare_snap: f32,
    hat_brightness: f32,
    metallic_mix: f32,
}

/// Classic TR-808 6-oscillator inharmonic square cluster ratios (Hz).
const HAT_CLUSTER_HZ: [f32; 6] = [205.3, 304.4, 369.6, 522.7, 540.0, 800.0];

#[allow(clippy::too_many_arguments)]
fn render_drum_voice(
    voice: &mut AlgoVoice,
    left: &mut [f32],
    right: &mut [f32],
    frames: usize,
    inv_sr: f32,
    gain_l: f32,
    gain_r: f32,
    p: DrumVoiceParams,
) {
    let key = voice.key;
    for f in 0..frames {
        voice.note_age_sec += inv_sr;
        voice.noise_seed = xorshift32(voice.noise_seed);
        let white = ((voice.noise_seed >> 9) as f32 / ((1_u32 << 23) as f32)) * 2.0 - 1.0;

        let sample = match key {
            // Bass Drum / Kick (35, 36)
            35 | 36 => {
                let decay_sec = (if key == 35 { 0.34 } else { 0.28 }) * p.decay_scale;
                voice.drum_env1 *= (-inv_sr / decay_sec.max(0.04)).exp();
                voice.drum_env2 *= (-inv_sr / 0.018).exp();
                let base_hz = (if key == 35 { 44.0 } else { 50.0 }) * p.tone;
                let sweep_hz = base_hz + 145.0 * p.punch * voice.drum_env2 * voice.drum_env2;
                voice.phase1 = wrap_phase(voice.phase1 + sweep_hz * inv_sr);
                let body = (voice.phase1 * TAU).sin() * voice.drum_env1;
                let click = white * voice.drum_env2 * voice.drum_env2 * 0.28 * p.punch;
                if voice.drum_env1 < 0.0005 {
                    voice.active = false;
                    break;
                }
                ((body + click) * (1.2 + 0.35 * p.punch)).tanh() * 1.25
            }
            // Side Stick / Rimshot (37)
            37 => {
                voice.drum_env1 *= (-inv_sr / (0.025 * p.decay_scale)).exp();
                voice.phase1 = wrap_phase(voice.phase1 + 880.0 * p.tone * inv_sr);
                voice.phase2 = wrap_phase(voice.phase2 + 1680.0 * p.tone * inv_sr);
                if voice.drum_env1 < 0.0005 {
                    voice.active = false;
                    break;
                }
                ((voice.phase1 * TAU).sin() * 0.6 + (voice.phase2 * TAU).sin() * 0.3 + white * 0.35)
                    * voice.drum_env1
                    * 1.3
            }
            // Acoustic / Electric Snare (38, 40)
            38 | 40 => {
                let body_dec = 0.095 * p.decay_scale;
                let wire_dec = (if key == 40 { 0.21 } else { 0.16 }) * p.decay_scale;
                voice.drum_env1 *= (-inv_sr / body_dec.max(0.02)).exp();
                voice.drum_env2 *= (-inv_sr / wire_dec.max(0.03)).exp();
                let freq = (if key == 40 { 205.0 } else { 180.0 }) * p.tone
                    + 95.0 * voice.drum_env1 * voice.drum_env1;
                voice.phase1 = wrap_phase(voice.phase1 + freq * inv_sr);
                let body = (voice.phase1 * TAU).sin() * voice.drum_env1 * 0.75;
                // Bandpass snappy snare wires around 2.4 kHz
                let bp_f = (2.0 * (std::f32::consts::PI * (2400.0 * p.tone).min(9000.0) * inv_sr).sin())
                    .clamp(0.02, 0.78);
                let hp = white - voice.svf_low - 0.75 * voice.svf_band;
                voice.svf_band += bp_f * hp;
                voice.svf_low += bp_f * voice.svf_band;
                let wires = (voice.svf_band * 0.8 + hp * 0.25) * voice.drum_env2 * p.snare_snap;
                if voice.drum_env1 < 0.0005 && voice.drum_env2 < 0.0005 {
                    voice.active = false;
                    break;
                }
                (body + wires * 0.95).clamp(-1.8, 1.8) * 1.15
            }
            // Hand Clap (39): classic 3 staggered micro-bursts + bandpass tail
            39 => {
                voice.drum_env1 *= (-inv_sr / (0.14 * p.decay_scale)).exp();
                let t_ms = voice.note_age_sec * 1000.0;
                let burst = if t_ms < 10.0 {
                    (-t_ms / 4.0).exp()
                } else if t_ms < 21.0 {
                    (-(t_ms - 10.0) / 4.5).exp()
                } else if t_ms < 32.0 {
                    (-(t_ms - 21.0) / 5.0).exp()
                } else {
                    voice.drum_env1 * 0.72
                };
                let bp_f = (2.0 * (std::f32::consts::PI * (1250.0 * p.tone).min(6000.0) * inv_sr).sin())
                    .clamp(0.02, 0.72);
                let hp = white - voice.svf_low - 0.45 * voice.svf_band;
                voice.svf_band += bp_f * hp;
                voice.svf_low += bp_f * voice.svf_band;
                if t_ms > 35.0 && voice.drum_env1 < 0.0005 {
                    voice.active = false;
                    break;
                }
                voice.svf_band * burst * 1.45
            }
            // Hi-Hats (42 Closed, 44 Pedal, 46 Open) & Cymbals (49, 51, 52, 53, 55, 57, 59)
            42 | 44 | 46 | 49 | 51 | 52 | 53 | 55 | 57 | 59 => {
                let dec_sec = match key {
                    42 => 0.038,
                    44 => 0.065,
                    46 => 0.34,
                    51 | 53 | 59 => 0.55,
                    _ => 0.85,
                } * p.decay_scale;
                voice.drum_env1 *= (-inv_sr / dec_sec.max(0.015)).exp();
                let mut metal = 0.0_f32;
                let pitch_mul = p.hat_brightness * (if key == 53 { 1.35 } else { 1.0 });
                for (i, &hz) in HAT_CLUSTER_HZ.iter().enumerate() {
                    voice.metal_phase[i] =
                        wrap_phase(voice.metal_phase[i] + hz * pitch_mul * inv_sr);
                    metal += if voice.metal_phase[i] < 0.5 { 1.0 } else { -1.0 };
                }
                let mixed = (metal / 6.0) * p.metallic_mix + white * 0.48;
                // High-pass filter for crisp metallic shimmer
                let hp_alpha = (0.72 + 0.16 * (p.hat_brightness - 1.0)).clamp(0.55, 0.92);
                let hp = hp_alpha * (voice.drum_hp_prev_y + mixed - voice.drum_hp_prev_x);
                voice.drum_hp_prev_x = mixed;
                voice.drum_hp_prev_y = hp;
                if voice.drum_env1 < 0.0005 {
                    voice.active = false;
                    break;
                }
                let bell = if matches!(key, 51 | 53 | 59) {
                    voice.phase1 = wrap_phase(voice.phase1 + 2650.0 * p.tone * inv_sr);
                    (voice.phase1 * TAU).sin() * voice.drum_env1 * 0.25
                } else {
                    0.0
                };
                (hp * voice.drum_env1 + bell) * 0.92
            }
            // Toms (41, 43, 45, 47, 48, 50)
            41 | 43 | 45 | 47 | 48 | 50 => {
                let base_hz = match key {
                    41 => 74.0,
                    43 => 88.0,
                    45 => 106.0,
                    47 => 128.0,
                    48 => 152.0,
                    _ => 184.0,
                } * p.tone;
                voice.drum_env1 *= (-inv_sr / (0.24 * p.decay_scale)).exp();
                voice.drum_env2 *= (-inv_sr / 0.032).exp();
                let freq = base_hz + base_hz * 0.75 * voice.drum_env2;
                voice.phase1 = wrap_phase(voice.phase1 + freq * inv_sr);
                if voice.drum_env1 < 0.0005 {
                    voice.active = false;
                    break;
                }
                ((voice.phase1 * TAU).sin() * 0.88 + white * voice.drum_env2 * 0.18)
                    * voice.drum_env1
                    * 1.25
            }
            // Classic 808 Cowbell (56)
            56 => {
                voice.drum_env1 *= (-inv_sr / (0.19 * p.decay_scale)).exp();
                voice.phase1 = wrap_phase(voice.phase1 + 540.0 * p.tone * inv_sr);
                voice.phase2 = wrap_phase(voice.phase2 + 800.0 * p.tone * inv_sr);
                let sq = (if voice.phase1 < 0.5 { 0.5 } else { -0.5 })
                    + (if voice.phase2 < 0.5 { 0.5 } else { -0.5 });
                let bp_f = (2.0 * (std::f32::consts::PI * 720.0 * p.tone * inv_sr).sin())
                    .clamp(0.02, 0.7);
                let hp = sq - voice.svf_low - 0.35 * voice.svf_band;
                voice.svf_band += bp_f * hp;
                voice.svf_low += bp_f * voice.svf_band;
                if voice.drum_env1 < 0.0005 {
                    voice.active = false;
                    break;
                }
                voice.svf_band * voice.drum_env1 * 1.15
            }
            // Tambourine / Cabasa / Maracas (54, 69, 70)
            54 | 69 | 70 => {
                voice.drum_env1 *= (-inv_sr / (0.09 * p.decay_scale)).exp();
                let hp = 0.82 * (voice.drum_hp_prev_y + white - voice.drum_hp_prev_x);
                voice.drum_hp_prev_x = white;
                voice.drum_hp_prev_y = hp;
                if voice.drum_env1 < 0.0005 {
                    voice.active = false;
                    break;
                }
                hp * voice.drum_env1 * 0.85
            }
            // Bongos, Congas, Claves, Woodblocks & other GM percussion
            _ => {
                let perc_hz = (140.0 + f32::from(key.saturating_sub(35)) * 18.0).clamp(110.0, 1400.0)
                    * p.tone;
                voice.drum_env1 *= (-inv_sr / (0.11 * p.decay_scale)).exp();
                voice.drum_env2 *= (-inv_sr / 0.015).exp();
                voice.phase1 = wrap_phase(voice.phase1 + (perc_hz + 80.0 * voice.drum_env2) * inv_sr);
                if voice.drum_env1 < 0.0005 {
                    voice.active = false;
                    break;
                }
                ((voice.phase1 * TAU).sin() * 0.8 + white * voice.drum_env2 * 0.25)
                    * voice.drum_env1
                    * 1.1
            }
        };

        left[f] += sample * gain_l;
        right[f] += sample * gain_r;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn measure_rms_and_finite(left: &[f32], right: &[f32]) -> (f32, bool) {
        let mut sq = 0.0_f64;
        let mut finite = true;
        for (&l, &r) in left.iter().zip(right.iter()) {
            if !l.is_finite() || !r.is_finite() {
                finite = false;
            }
            sq += 0.5 * (f64::from(l) * f64::from(l) + f64::from(r) * f64::from(r));
        }
        ((sq / left.len().max(1) as f64).sqrt() as f32, finite)
    }

    #[test]
    fn all_four_engines_render_finite_audible_audio_and_release_cleanly() {
        let patches = [
            r#"{ "version": 1, "name": "Chip Pulse", "engine": "chiptune", "waveform": "pulse", "dutyCycle": 0.25, "arpeggioSemitones": [0, 4, 7] }"#,
            r#"{ "version": 1, "name": "VA Pad", "engine": "subtractive", "osc1Wave": "saw", "osc2Wave": "saw", "osc2DetuneCents": 12, "cutoffHz": 1800, "resonance": 0.35 }"#,
            r#"{ "version": 1, "name": "FM Chimes", "engine": "fm", "algorithm": "dual_pair", "modulationIndex": 3.5 }"#,
            r#"{ "version": 1, "name": "Pipa Pluck", "engine": "pluck", "pickPosition": 0.14, "damping": 0.24, "decay": 0.994, "bodyResonanceHz": 340, "bodyResonanceMix": 0.25 }"#,
        ];

        for json in patches {
            let patch = SynthPatch::from_json_bytes(json.as_bytes()).expect("valid patch");
            let mut synth = AlgoSynthInstrument::new(44_100, patch);
            synth.note_on(0, 60, 110);
            assert_eq!(synth.active_voice_count(), 1);

            let mut left = vec![0.0_f32; 4410];
            let mut right = vec![0.0_f32; 4410];
            synth.render_add(&mut left, &mut right);
            let (rms, finite) = measure_rms_and_finite(&left, &right);
            assert!(finite, "non-finite samples for {json}");
            assert!(rms > 0.01, "expected audible RMS > 0.01, got {rms} for {json}");

            synth.note_off(0, 60);
            // Render enough release frames to guarantee voice reaches idle (no stuck notes).
            for _ in 0..80 {
                left.fill(0.0);
                right.fill(0.0);
                synth.render_add(&mut left, &mut right);
            }
            assert_eq!(synth.active_voice_count(), 0, "stuck voice for {json}");
        }
    }

    #[test]
    fn subtractive_cc74_cutoff_modulates_brightness() {
        let json = r#"{ "version": 1, "engine": "subtractive", "cutoffHz": 1200, "filterEnvAmountHz": 0, "resonance": 0.1 }"#;
        let patch = SynthPatch::from_json_bytes(json.as_bytes()).expect("valid");
        let mut dark = AlgoSynthInstrument::new(44_100, patch.clone());
        let mut bright = AlgoSynthInstrument::new(44_100, patch);

        dark.control_change(0, 74, 10);
        bright.control_change(0, 74, 120);
        dark.note_on(0, 48, 100);
        bright.note_on(0, 48, 100);

        let mut dl = vec![0.0_f32; 4096];
        let mut dr = vec![0.0_f32; 4096];
        let mut bl = vec![0.0_f32; 4096];
        let mut br = vec![0.0_f32; 4096];
        dark.render_add(&mut dl, &mut dr);
        bright.render_add(&mut bl, &mut br);

        // High-frequency energy (first-difference RMS) must be strictly higher for CC74=120.
        let hf = |buf: &[f32]| -> f32 {
            let sum: f32 = buf.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum();
            (sum / buf.len() as f32).sqrt()
        };
        assert!(hf(&bl) > hf(&dl) * 2.0, "CC74 should open filter: bright={} dark={}", hf(&bl), hf(&dl));
    }

    #[test]
    fn pluck_tracks_accurate_concert_pitch() {
        let json = r#"{ "version": 1, "engine": "pluck", "pickPosition": 0.22, "damping": 0.15, "decay": 0.996, "bodyResonanceMix": 0.0 }"#;
        let patch = SynthPatch::from_json_bytes(json.as_bytes()).expect("valid");
        let sr = 44_100_u32;
        let mut synth = AlgoSynthInstrument::new(sr, patch);
        synth.note_on(0, 69, 110); // A4 = 440 Hz -> period ~ 100.23 samples

        let mut left = vec![0.0_f32; 8192];
        let mut right = vec![0.0_f32; 8192];
        synth.render_add(&mut left, &mut right);

        // Autocorrelation lag around 440 Hz (lag 80..125)
        let start = 1024;
        let win = 2048;
        let mut best_lag = 100;
        let mut best_corr = f32::NEG_INFINITY;
        for lag in 80..=125 {
            let mut acc = 0.0_f32;
            for i in 0..win {
                acc += left[start + i] * left[start + i + lag];
            }
            if acc > best_corr {
                best_corr = acc;
                best_lag = lag;
            }
        }
        let est_hz = sr as f32 / best_lag as f32;
        assert!(
            (est_hz - 440.0).abs() < 8.0,
            "expected ~440 Hz for A4 pluck, got {est_hz} Hz"
        );
    }

    #[test]
    fn engine_plays_named_algo_synth_tracks_and_deduplicates() {
        use crate::engine::MidiStageEngine;
        use crate::model::{PlaybackScore, ScoreNote, ScoreTrack};

        let mut engine = MidiStageEngine::new(44_100).expect("engine");
        let patch_json = br#"{ "version": 1, "name": "Guzheng Pluck", "engine": "pluck", "pickPosition": 0.35, "damping": 0.22, "decay": 0.995 }"#;
        let info1 = engine
            .register_synth_json("expub/synth/pluck-guzheng", patch_json)
            .expect("register");
        assert_eq!(info1.kind, "synth");
        assert!(!info1.is_reused_from_cache);

        let info2 = engine
            .register_synth_json("expub/synth/pluck-guzheng", patch_json)
            .expect("re-register");
        assert!(info2.is_reused_from_cache);
        assert_eq!(info1.sha256, info2.sha256);

        let score = PlaybackScore {
            ppqn: 480,
            default_sound_font_id: None,
            time_signatures: vec![],
            tempo_events: vec![],
            tracks: vec![ScoreTrack {
                id: "t0".to_owned(),
                name: "Guzheng".to_owned(),
                default_channel: 0,
                default_bank: 0,
                default_program: 0,
                sound_font_id: Some("expub/synth/pluck-guzheng".to_owned()),
                notes: vec![ScoreNote {
                    start_tick: 0,
                    duration_ticks: 480,
                    pitch: 62,
                    velocity: 108,
                    channel: None,
                    note_id: Some("n1".to_owned()),
                    measure_id: None,
                }],
                controls: vec![],
            }],
        };
        let summary = engine.load_score(&score).expect("load score");
        assert!(summary.missing_sound_fonts.is_empty());
        engine.play();

        let mut left = vec![0.0_f32; 4096];
        let mut right = vec![0.0_f32; 4096];
        engine.render_stereo(&mut left, &mut right);
        let (rms, finite) = measure_rms_and_finite(&left, &right);
        assert!(finite);
        assert!(rms > 0.01, "expected audible engine render, got {rms}");
    }

    #[test]
    fn drum_kit_renders_full_gm_kit_and_chokes_open_hihat() {
        let json = br#"{ "version": 1, "name": "808 Kit", "engine": "drum_kit", "punch": 1.2, "decayScale": 1.0 }"#;
        let patch = SynthPatch::from_json_bytes(json).expect("valid drum kit");
        let mut kit = AlgoSynthInstrument::new(44_100, patch);

        for key in [36_u8, 37, 38, 39, 42, 45, 46, 49, 51, 56] {
            kit.all_notes_off(true);
            kit.note_on(9, key, 112);
            let mut left = vec![0.0_f32; 2048];
            let mut right = vec![0.0_f32; 2048];
            kit.render_add(&mut left, &mut right);
            let (rms, finite) = measure_rms_and_finite(&left, &right);
            assert!(finite, "non-finite drum key {key}");
            assert!(rms > 0.008, "expected audible GM drum key {key}, got rms={rms}");
        }

        // Verify hi-hat choke: Open Hat (46) is silenced immediately by Closed Hat (42).
        kit.all_notes_off(true);
        kit.note_on(9, 46, 110);
        assert_eq!(kit.active_voice_count(), 1);
        kit.note_on(9, 42, 110);
        assert_eq!(kit.active_voice_count(), 1, "closed hat must choke open hat");
    }

    #[test]
    fn unison_physical_piano_and_bowed_violin_render_cleanly() {
        let piano_json = br#"{
            "version": 1, "name": "Physical Piano", "engine": "pluck",
            "pickPosition": 0.16, "damping": 0.18, "decay": 0.9965,
            "unisonDetuneCents": 6.5, "hammerSoftness": 0.72,
            "bodyResonanceHz": 260, "bodyResonanceMix": 0.28
        }"#;
        let violin_json = br#"{
            "version": 1, "name": "Bowed Violin", "engine": "subtractive",
            "osc1Wave": "saw", "osc2Wave": "saw", "osc2DetuneCents": 4.0, "osc2Mix": 0.35,
            "noiseMix": 0.04, "cutoffHz": 2100, "resonance": 0.22,
            "lfoRateHz": 5.5, "lfoPitchCents": 18.0, "lfoDelaySec": 0.25,
            "bodyFormantHz": 520, "bodyFormantMix": 0.42
        }"#;

        for json in [&piano_json[..], &violin_json[..]] {
            let patch = SynthPatch::from_json_bytes(json).expect("valid patch");
            let mut synth = AlgoSynthInstrument::new(44_100, patch);
            synth.note_on(0, 64, 108);
            let mut l = vec![0.0_f32; 8192];
            let mut r = vec![0.0_f32; 8192];
            synth.render_add(&mut l, &mut r);
            let (rms, finite) = measure_rms_and_finite(&l, &r);
            assert!(finite);
            assert!(rms > 0.01, "expected audible Big Four synth, got rms={rms}");
        }
    }
}
