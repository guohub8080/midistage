use std::f32::consts::TAU;
use std::io::Cursor;
use std::sync::Arc;

use rustysynth::{SoundFont, Synthesizer, SynthesizerSettings};

use crate::error::MidistageError;
use crate::model::{MetronomeAccent, DRUM_CHANNEL, MIDI_CHANNEL_COUNT};
use crate::sampler::{SampleZone, SamplerInstrument};

const FALLBACK_MAX_VOICES: usize = 64;
const METRONOME_MAX_VOICES: usize = 8;

pub trait SynthBackend {
    fn note_on(&mut self, channel: u8, bank: u16, program: u8, key: u8, velocity: u8);
    fn note_off(&mut self, channel: u8, key: u8);
    fn control_change(&mut self, channel: u8, controller: u8, value: u8);
    fn program_change(&mut self, channel: u8, bank: u16, program: u8);
    fn pitch_bend(&mut self, channel: u8, value_14bit: u16);
    fn all_notes_off(&mut self, immediate: bool);
    fn trigger_metronome(&mut self, accent: MetronomeAccent, volume: f32);
    fn render(&mut self, left: &mut [f32], right: &mut [f32]);
    fn active_voice_count(&self) -> usize;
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
struct FallbackVoice {
    active: bool,
    channel: u8,
    key: u8,
    is_drum: bool,
    phase: f32,
    freq_hz: f32,
    velocity_gain: f32,
    stage: EnvStage,
    env: f32,
    sustained: bool,
    age: u64,
    noise_seed: u32,
}

impl Default for FallbackVoice {
    fn default() -> Self {
        Self {
            active: false,
            channel: 0,
            key: 0,
            is_drum: false,
            phase: 0.0,
            freq_hz: 440.0,
            velocity_gain: 0.0,
            stage: EnvStage::Idle,
            env: 0.0,
            sustained: false,
            age: 0,
            noise_seed: 0x1234_5678,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct MetronomeClick {
    active: bool,
    phase: f32,
    freq_hz: f32,
    remaining_samples: u32,
    total_samples: u32,
    gain: f32,
}

#[derive(Debug, Clone)]
pub struct FallbackSynth {
    sample_rate: f32,
    voices: [FallbackVoice; FALLBACK_MAX_VOICES],
    clicks: [MetronomeClick; METRONOME_MAX_VOICES],
    channel_volume: [f32; MIDI_CHANNEL_COUNT],
    channel_expression: [f32; MIDI_CHANNEL_COUNT],
    channel_pan: [f32; MIDI_CHANNEL_COUNT],
    channel_sustain: [bool; MIDI_CHANNEL_COUNT],
    channel_bend_ratio: [f32; MIDI_CHANNEL_COUNT],
    age_counter: u64,
}

impl FallbackSynth {
    pub fn new(sample_rate: u32) -> Self {
        Self {
            sample_rate: sample_rate.max(8000) as f32,
            voices: [FallbackVoice::default(); FALLBACK_MAX_VOICES],
            clicks: [MetronomeClick::default(); METRONOME_MAX_VOICES],
            channel_volume: [100.0 / 127.0; MIDI_CHANNEL_COUNT],
            channel_expression: [1.0; MIDI_CHANNEL_COUNT],
            channel_pan: [0.5; MIDI_CHANNEL_COUNT],
            channel_sustain: [false; MIDI_CHANNEL_COUNT],
            channel_bend_ratio: [1.0; MIDI_CHANNEL_COUNT],
            age_counter: 0,
        }
    }

    pub fn trigger_metronome(&mut self, accent: MetronomeAccent, volume: f32) {
        let clamped_vol = volume.clamp(0.0, 1.5);
        if clamped_vol <= 0.0 {
            return;
        }
        let (freq_hz, gain_scale, duration_ms) = match accent {
            MetronomeAccent::Downbeat => (1320.0_f32, 0.38_f32, 22.0_f32),
            MetronomeAccent::SubAccent => (1046.5_f32, 0.28_f32, 18.0_f32),
            MetronomeAccent::Beat => (880.0_f32, 0.22_f32, 16.0_f32),
        };
        let total = ((self.sample_rate * duration_ms) / 1000.0).max(16.0) as u32;
        let slot = self
            .clicks
            .iter()
            .position(|c| !c.active)
            .unwrap_or(0);
        self.clicks[slot] = MetronomeClick {
            active: true,
            phase: 0.0,
            freq_hz,
            remaining_samples: total,
            total_samples: total,
            gain: clamped_vol * gain_scale,
        };
    }

    pub fn note_on(&mut self, channel: u8, key: u8, velocity: u8) {
        if velocity == 0 {
            self.note_off(channel, key);
            return;
        }
        let ch = channel & 0x0F;
        let idx = self.allocate_voice_slot();
        self.age_counter = self.age_counter.saturating_add(1);
        let is_drum = ch == DRUM_CHANNEL;
        let freq_hz = if is_drum {
            drum_base_freq(key)
        } else {
            440.0 * 2.0_f32.powf((f32::from(key) - 69.0) / 12.0)
        };
        let vel_norm = (f32::from(velocity) / 127.0).clamp(0.0, 1.0);
        let velocity_gain = vel_norm * vel_norm * 0.22;

        self.voices[idx] = FallbackVoice {
            active: true,
            channel: ch,
            key,
            is_drum,
            phase: 0.0,
            freq_hz,
            velocity_gain,
            stage: EnvStage::Attack,
            env: 0.0,
            sustained: false,
            age: self.age_counter,
            noise_seed: 0x9E37_79B9_u32
                .wrapping_mul(u32::from(key).wrapping_add(1))
                .wrapping_add(self.age_counter as u32),
        };
    }

    pub fn note_off(&mut self, channel: u8, key: u8) {
        let ch = channel & 0x0F;
        let sustain_down = self.channel_sustain[usize::from(ch)];
        for voice in &mut self.voices {
            if voice.active && voice.channel == ch && voice.key == key && voice.stage != EnvStage::Release {
                if sustain_down && !voice.is_drum {
                    voice.sustained = true;
                } else {
                    voice.stage = EnvStage::Release;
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
                            voice.stage = EnvStage::Release;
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
                            voice.stage = EnvStage::Idle;
                        } else {
                            voice.sustained = false;
                            voice.stage = EnvStage::Release;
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
        // Default GM pitch bend range: +/- 2 semitones.
        let norm = (f32::from(value_14bit) - 8192.0) / 8192.0;
        self.channel_bend_ratio[ch] = 2.0_f32.powf((norm * 2.0) / 12.0);
    }

    pub fn all_notes_off(&mut self, immediate: bool) {
        self.channel_sustain = [false; MIDI_CHANNEL_COUNT];
        for voice in &mut self.voices {
            if voice.active {
                if immediate {
                    voice.active = false;
                    voice.stage = EnvStage::Idle;
                } else {
                    voice.sustained = false;
                    voice.stage = EnvStage::Release;
                }
            }
        }
    }

    pub fn render_add(&mut self, left: &mut [f32], right: &mut [f32]) {
        let frames = left.len().min(right.len());
        let inv_sr = 1.0 / self.sample_rate;
        let attack_step = inv_sr / 0.008;
        let decay_step = inv_sr / 0.18;
        let release_step = inv_sr / 0.16;
        let drum_decay_step = inv_sr / 0.085;

        for voice in &mut self.voices {
            if !voice.active {
                continue;
            }
            let ch = usize::from(voice.channel);
            let ch_gain = voice.velocity_gain * self.channel_volume[ch] * self.channel_expression[ch];
            let pan = self.channel_pan[ch];
            let gain_l = ch_gain * (1.0 - pan).sqrt();
            let gain_r = ch_gain * pan.sqrt();
            let bend = if voice.is_drum { 1.0 } else { self.channel_bend_ratio[ch] };

            for frame_idx in 0..frames {
                match voice.stage {
                    EnvStage::Idle => {
                        voice.active = false;
                        break;
                    }
                    EnvStage::Attack => {
                        voice.env += attack_step;
                        if voice.env >= 1.0 {
                            voice.env = 1.0;
                            voice.stage = EnvStage::Decay;
                        }
                    }
                    EnvStage::Decay => {
                        if voice.is_drum {
                            voice.env -= drum_decay_step;
                            if voice.env <= 0.0005 {
                                voice.env = 0.0;
                                voice.active = false;
                                voice.stage = EnvStage::Idle;
                                break;
                            }
                        } else {
                            voice.env -= decay_step * (1.0 - 0.55);
                            if voice.env <= 0.55 {
                                voice.env = 0.55;
                                voice.stage = EnvStage::Sustain;
                            }
                        }
                    }
                    EnvStage::Sustain => {}
                    EnvStage::Release => {
                        voice.env -= release_step;
                        if voice.env <= 0.0005 {
                            voice.env = 0.0;
                            voice.active = false;
                            voice.stage = EnvStage::Idle;
                            break;
                        }
                    }
                }

                let sample = if voice.is_drum {
                    render_drum_sample(voice, inv_sr)
                } else {
                    let phase_inc = (voice.freq_hz * bend) * inv_sr;
                    voice.phase += phase_inc;
                    if voice.phase >= 1.0 {
                        voice.phase -= voice.phase.floor();
                    }
                    let fundamental = (voice.phase * TAU).sin();
                    let harmonic = (voice.phase * 2.0 * TAU).sin();
                    (fundamental * 0.78 + harmonic * 0.22) * voice.env
                };

                left[frame_idx] += sample * gain_l;
                right[frame_idx] += sample * gain_r;
            }
        }

        // Render 0 KB woodblock metronome clicks.
        for click in &mut self.clicks {
            if !click.active {
                continue;
            }
            for frame_idx in 0..frames {
                if click.remaining_samples == 0 {
                    click.active = false;
                    break;
                }
                let env = (click.remaining_samples as f32 / click.total_samples.max(1) as f32).powi(2);
                click.phase += click.freq_hz * inv_sr;
                if click.phase >= 1.0 {
                    click.phase -= 1.0;
                }
                let s = (click.phase * TAU).sin() * env * click.gain;
                left[frame_idx] += s;
                right[frame_idx] += s;
                click.remaining_samples -= 1;
            }
        }
    }

    pub fn active_voice_count(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
    }

    fn allocate_voice_slot(&self) -> usize {
        if let Some(pos) = self.voices.iter().position(|v| !v.active) {
            return pos;
        }
        // Steal oldest releasing voice first, otherwise oldest voice overall.
        let mut best_idx = 0_usize;
        let mut best_score = (1_u8, u64::MAX);
        for (idx, v) in self.voices.iter().enumerate() {
            let release_prio = if v.stage == EnvStage::Release { 0 } else { 1 };
            let score = (release_prio, v.age);
            if score < best_score {
                best_score = score;
                best_idx = idx;
            }
        }
        best_idx
    }
}

fn drum_base_freq(key: u8) -> f32 {
    match key {
        35 | 36 => 95.0,       // Kick
        38 | 40 => 190.0,      // Snare
        42 | 44 | 46 => 620.0, // Hi-hat
        _ => 150.0 + f32::from(key % 24) * 18.0,
    }
}

fn next_noise(seed: &mut u32) -> f32 {
    let mut x = *seed;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *seed = x;
    ((x as i32) as f32) / (i32::MAX as f32)
}

fn render_drum_sample(voice: &mut FallbackVoice, inv_sr: f32) -> f32 {
    let noise = next_noise(&mut voice.noise_seed);
    match voice.key {
        35 | 36 => {
            // Kick: downward pitch sweep sine.
            let freq = 42.0 + (voice.freq_hz - 42.0) * voice.env * voice.env;
            voice.phase += freq * inv_sr;
            if voice.phase >= 1.0 {
                voice.phase -= 1.0;
            }
            (voice.phase * TAU).sin() * voice.env * 1.4
        }
        42 | 44 | 46 => {
            // Hi-hat: crisp short noise burst.
            noise * voice.env * voice.env * 0.75
        }
        _ => {
            // Snare / tom / percussion: body tone + noise.
            voice.phase += voice.freq_hz * inv_sr;
            if voice.phase >= 1.0 {
                voice.phase -= 1.0;
            }
            ((voice.phase * TAU).sin() * 0.45 + noise * 0.55) * voice.env
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VoiceTarget {
    None,
    Fallback,
    FullBank,
    Slot(u64),
    SampleSlot(u64),
}

struct InstrumentSlot {
    id: u64,
    bank: u16,
    program: u8,
    synth: Synthesizer,
}

struct SampleInstrumentSlot {
    id: u64,
    bank: u16,
    program: u8,
    instrument: SamplerInstrument,
}

pub struct SlottedSynthRouter {
    sample_rate: u32,
    fallback: FallbackSynth,
    full_bank: Option<Synthesizer>,
    slots: Vec<InstrumentSlot>,
    sample_slots: Vec<SampleInstrumentSlot>,
    next_slot_id: u64,
    channel_bank: [u16; MIDI_CHANNEL_COUNT],
    channel_program: [u8; MIDI_CHANNEL_COUNT],
    active_targets: [[VoiceTarget; 128]; MIDI_CHANNEL_COUNT],
    scratch_l: Vec<f32>,
    scratch_r: Vec<f32>,
}

impl SlottedSynthRouter {
    pub fn new(sample_rate: u32) -> Result<Self, MidistageError> {
        if !(8_000..=384_000).contains(&sample_rate) {
            return Err(MidistageError::InvalidSampleRate(sample_rate));
        }
        Ok(Self {
            sample_rate,
            fallback: FallbackSynth::new(sample_rate),
            full_bank: None,
            slots: Vec::new(),
            sample_slots: Vec::new(),
            next_slot_id: 1,
            channel_bank: [0; MIDI_CHANNEL_COUNT],
            channel_program: [0; MIDI_CHANNEL_COUNT],
            active_targets: [[VoiceTarget::None; 128]; MIDI_CHANNEL_COUNT],
            scratch_l: Vec::with_capacity(512),
            scratch_r: Vec::with_capacity(512),
        })
    }

    pub fn load_full_soundfont(&mut self, sf2_bytes: &[u8]) -> Result<usize, MidistageError> {
        if sf2_bytes.is_empty() {
            return Err(MidistageError::EmptyInput);
        }
        let mut cursor = Cursor::new(sf2_bytes);
        let sound_font = Arc::new(
            SoundFont::new(&mut cursor)
                .map_err(|err| MidistageError::InvalidSoundFont(err.to_string()))?,
        );
        let preset_count = sound_font.get_presets().len();
        let settings = SynthesizerSettings::new(self.sample_rate as i32);
        let synth = Synthesizer::new(&sound_font, &settings)
            .map_err(|err| MidistageError::SynthInit(err.to_string()))?;
        self.full_bank = Some(synth);
        Ok(preset_count)
    }

    pub fn clear_full_soundfont(&mut self) {
        self.full_bank = None;
    }

    /// Hot-swaps a single `(bank, program)` SoundFont slot without interrupting any other slot or active voice.
    pub fn mount_slot(&mut self, bank: u16, program: u8, sf2_bytes: &[u8]) -> Result<(), MidistageError> {
        if sf2_bytes.is_empty() {
            return Err(MidistageError::EmptyInput);
        }
        let mut cursor = Cursor::new(sf2_bytes);
        let sound_font = Arc::new(
            SoundFont::new(&mut cursor)
                .map_err(|err| MidistageError::InvalidSoundFont(err.to_string()))?,
        );
        let settings = SynthesizerSettings::new(self.sample_rate as i32);
        let mut synth = Synthesizer::new(&sound_font, &settings)
            .map_err(|err| MidistageError::SynthInit(err.to_string()))?;

        // Pre-configure all channels on this single-instrument synth to its target bank/program.
        let bank_msb = ((bank >> 7) & 0x7F) as i32;
        let bank_lsb = (bank & 0x7F) as i32;
        for ch in 0..MIDI_CHANNEL_COUNT as i32 {
            synth.process_midi_message(ch, 0xB0, 0, bank_msb);
            synth.process_midi_message(ch, 0xB0, 32, bank_lsb);
            synth.process_midi_message(ch, 0xC0, i32::from(program & 0x7F), 0);
        }

        let slot_id = self.next_slot_id;
        self.next_slot_id = self.next_slot_id.saturating_add(1);

        if let Some(existing) = self
            .slots
            .iter_mut()
            .find(|s| s.bank == bank && s.program == program)
        {
            existing.id = slot_id;
            existing.synth = synth;
        } else {
            self.slots.push(InstrumentSlot {
                id: slot_id,
                bank,
                program,
                synth,
            });
        }

        Ok(())
    }

    pub fn unmount_slot(&mut self, bank: u16, program: u8) {
        self.slots.retain(|s| !(s.bank == bank && s.program == program));
    }

    /// Mounts (replaces) a custom multi-zone Sampler instrument on `(bank, program)` without interrupting other slots.
    pub fn mount_sample_slot(&mut self, bank: u16, program: u8, zones: Vec<SampleZone>) {
        let slot_id = self.next_slot_id;
        self.next_slot_id = self.next_slot_id.saturating_add(1);
        let instrument = SamplerInstrument::new(self.sample_rate, zones);

        if let Some(existing) = self
            .sample_slots
            .iter_mut()
            .find(|s| s.bank == bank && s.program == program)
        {
            existing.id = slot_id;
            existing.instrument = instrument;
        } else {
            self.sample_slots.push(SampleInstrumentSlot {
                id: slot_id,
                bank,
                program,
                instrument,
            });
        }
    }

    /// Appends a key/velocity sample zone onto `(bank, program)` (creating the slot if absent).
    pub fn add_sample_zone(&mut self, bank: u16, program: u8, zone: SampleZone) {
        if let Some(existing) = self
            .sample_slots
            .iter_mut()
            .find(|s| s.bank == bank && s.program == program)
        {
            existing.instrument.add_zone(zone);
            return;
        }
        self.mount_sample_slot(bank, program, vec![zone]);
    }

    pub fn unmount_sample_slot(&mut self, bank: u16, program: u8) {
        self.sample_slots
            .retain(|s| !(s.bank == bank && s.program == program));
    }

    pub fn loaded_sample_slot_count(&self) -> usize {
        self.sample_slots.len()
    }

    pub fn loaded_slot_count(&self) -> usize {
        self.slots.len()
    }

    pub fn has_full_soundfont(&self) -> bool {
        self.full_bank.is_some()
    }

    fn ensure_scratch(&mut self, frames: usize) {
        if self.scratch_l.len() < frames {
            self.scratch_l.resize(frames, 0.0);
        }
        if self.scratch_r.len() < frames {
            self.scratch_r.resize(frames, 0.0);
        }
    }
}

impl SynthBackend for SlottedSynthRouter {
    fn note_on(&mut self, channel: u8, bank: u16, program: u8, key: u8, velocity: u8) {
        let ch = usize::from(channel & 0x0F);
        let k = usize::from(key & 0x7F);
        self.channel_bank[ch] = bank;
        self.channel_program[ch] = program;

        if velocity == 0 {
            self.note_off(channel, key);
            return;
        }

        // Release any previous sounding voice on the same (ch, key) cleanly before re-triggering.
        if self.active_targets[ch][k] != VoiceTarget::None {
            self.note_off(channel, key);
        }

        // Priority 1: Custom Sampler slot bound to (bank, program).
        if let Some(sample_slot) = self
            .sample_slots
            .iter_mut()
            .find(|s| s.bank == bank && s.program == program)
        {
            sample_slot.instrument.note_on(channel, key, velocity);
            self.active_targets[ch][k] = VoiceTarget::SampleSlot(sample_slot.id);
            return;
        }

        // Priority 2: Single-instrument SoundFont slot bound to (bank, program).
        if let Some(slot) = self
            .slots
            .iter_mut()
            .find(|s| s.bank == bank && s.program == program)
        {
            slot.synth
                .process_midi_message(ch as i32, 0x90, k as i32, i32::from(velocity & 0x7F));
            self.active_targets[ch][k] = VoiceTarget::Slot(slot.id);
            return;
        }

        if let Some(full) = self.full_bank.as_mut() {
            full.process_midi_message(ch as i32, 0x90, k as i32, i32::from(velocity & 0x7F));
            self.active_targets[ch][k] = VoiceTarget::FullBank;
            return;
        }

        self.fallback.note_on(channel, key, velocity);
        self.active_targets[ch][k] = VoiceTarget::Fallback;
    }

    fn note_off(&mut self, channel: u8, key: u8) {
        let ch = usize::from(channel & 0x0F);
        let k = usize::from(key & 0x7F);
        let target = self.active_targets[ch][k];
        self.active_targets[ch][k] = VoiceTarget::None;

        match target {
            VoiceTarget::None => {
                // Defensive release in case target state was cleared across a slot unmount.
                self.fallback.note_off(channel, key);
                if let Some(full) = self.full_bank.as_mut() {
                    full.process_midi_message(ch as i32, 0x80, k as i32, 0);
                }
            }
            VoiceTarget::Fallback => self.fallback.note_off(channel, key),
            VoiceTarget::FullBank => {
                if let Some(full) = self.full_bank.as_mut() {
                    full.process_midi_message(ch as i32, 0x80, k as i32, 0);
                }
            }
            VoiceTarget::Slot(slot_id) => {
                if let Some(slot) = self.slots.iter_mut().find(|s| s.id == slot_id) {
                    slot.synth.process_midi_message(ch as i32, 0x80, k as i32, 0);
                }
            }
            VoiceTarget::SampleSlot(slot_id) => {
                if let Some(slot) = self.sample_slots.iter_mut().find(|s| s.id == slot_id) {
                    slot.instrument.note_off(channel, key);
                }
            }
        }
    }

    fn control_change(&mut self, channel: u8, controller: u8, value: u8) {
        let ch = i32::from(channel & 0x0F);
        let cc = i32::from(controller & 0x7F);
        let val = i32::from(value & 0x7F);

        self.fallback.control_change(channel, controller, value);
        if let Some(full) = self.full_bank.as_mut() {
            full.process_midi_message(ch, 0xB0, cc, val);
        }
        // Broadcast non-bank CCs to mounted single-instrument slots and sampler slots.
        if controller != 0 && controller != 32 {
            for slot in &mut self.slots {
                slot.synth.process_midi_message(ch, 0xB0, cc, val);
            }
            for sample_slot in &mut self.sample_slots {
                sample_slot.instrument.control_change(channel, controller, value);
            }
        }
    }

    fn program_change(&mut self, channel: u8, bank: u16, program: u8) {
        let ch = usize::from(channel & 0x0F);
        self.channel_bank[ch] = bank;
        self.channel_program[ch] = program;
        if let Some(full) = self.full_bank.as_mut() {
            let bank_msb = ((bank >> 7) & 0x7F) as i32;
            let bank_lsb = (bank & 0x7F) as i32;
            full.process_midi_message(ch as i32, 0xB0, 0, bank_msb);
            full.process_midi_message(ch as i32, 0xB0, 32, bank_lsb);
            full.process_midi_message(ch as i32, 0xC0, i32::from(program & 0x7F), 0);
        }
    }

    fn pitch_bend(&mut self, channel: u8, value_14bit: u16) {
        let ch = i32::from(channel & 0x0F);
        let lsb = i32::from(value_14bit & 0x7F);
        let msb = i32::from((value_14bit >> 7) & 0x7F);

        self.fallback.pitch_bend(channel, value_14bit);
        if let Some(full) = self.full_bank.as_mut() {
            full.process_midi_message(ch, 0xE0, lsb, msb);
        }
        for slot in &mut self.slots {
            slot.synth.process_midi_message(ch, 0xE0, lsb, msb);
        }
        for sample_slot in &mut self.sample_slots {
            sample_slot.instrument.pitch_bend(channel, value_14bit);
        }
    }

    fn all_notes_off(&mut self, immediate: bool) {
        self.active_targets = [[VoiceTarget::None; 128]; MIDI_CHANNEL_COUNT];
        self.fallback.all_notes_off(immediate);
        if let Some(full) = self.full_bank.as_mut() {
            full.note_off_all(immediate);
        }
        for slot in &mut self.slots {
            slot.synth.note_off_all(immediate);
        }
        for sample_slot in &mut self.sample_slots {
            sample_slot.instrument.all_notes_off(immediate);
        }
    }

    fn trigger_metronome(&mut self, accent: MetronomeAccent, volume: f32) {
        self.fallback.trigger_metronome(accent, volume);
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let frames = left.len().min(right.len());
        if frames == 0 {
            return;
        }
        left[..frames].fill(0.0);
        right[..frames].fill(0.0);

        self.fallback.render_add(&mut left[..frames], &mut right[..frames]);

        for sample_slot in &mut self.sample_slots {
            sample_slot
                .instrument
                .render_add(&mut left[..frames], &mut right[..frames]);
        }

        let needs_scratch = self.full_bank.is_some() || !self.slots.is_empty();
        if needs_scratch {
            self.ensure_scratch(frames);

            if let Some(full) = self.full_bank.as_mut() {
                let sl = &mut self.scratch_l[..frames];
                let sr = &mut self.scratch_r[..frames];
                full.render(sl, sr);
                for idx in 0..frames {
                    left[idx] += sl[idx];
                    right[idx] += sr[idx];
                }
            }

            for slot in &mut self.slots {
                let sl = &mut self.scratch_l[..frames];
                let sr = &mut self.scratch_r[..frames];
                slot.synth.render(sl, sr);
                for idx in 0..frames {
                    left[idx] += sl[idx];
                    right[idx] += sr[idx];
                }
            }
        }

        // Sanitize non-finite samples and soft-clamp extreme peaks to prevent audio graph corruption.
        for idx in 0..frames {
            left[idx] = sanitize_sample(left[idx]);
            right[idx] = sanitize_sample(right[idx]);
        }
    }

    fn active_voice_count(&self) -> usize {
        let mut count = self.fallback.active_voice_count();
        for sample_slot in &self.sample_slots {
            count += sample_slot.instrument.active_voice_count();
        }
        for ch_targets in &self.active_targets {
            for &target in ch_targets {
                if matches!(target, VoiceTarget::FullBank | VoiceTarget::Slot(_)) {
                    count += 1;
                }
            }
        }
        count
    }
}

#[inline]
fn sanitize_sample(value: f32) -> f32 {
    if !value.is_finite() {
        0.0
    } else {
        value.clamp(-2.0, 2.0)
    }
}
