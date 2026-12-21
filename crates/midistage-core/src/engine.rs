use crate::algosynth::SynthPatch;
use crate::chasing::{ChannelState, MidiStateChaser};
use crate::error::MidistageError;
use crate::meter::TimeSigMap;
use crate::midi_parser::{build_from_score, parse_smf, ParsedSequence};
use crate::model::{
    LoadSummary, MetronomeBeat, PlaybackScore, PlayheadSnapshot, RawMidiPacket, SlotMemoryStats,
    TimelineEvent, TimelineEventKind, TrackSummary, DRUM_CHANNEL, MIDI_CHANNEL_COUNT,
};
use crate::registry::{RegisteredSoundFontInfo, SharedSoundFontRegistry};
use crate::sampler::{SampleZone, SampleZoneConfig};
use crate::synth::{SlottedSynthRouter, SynthBackend};
use crate::tempo::TempoMap;

const MAX_RENDER_SUB_CHUNK: usize = 512;
const FADE_OUT_MS: f32 = 4.0;

#[derive(Debug, Clone)]
struct ActiveNote {
    track_index: usize,
    channel: u8,
    original_pitch: u8,
    sounded_pitch: u8,
    note_id: Option<String>,
}

pub struct MidiStageEngine {
    sample_rate: u32,
    synth: SlottedSynthRouter,
    ppqn: u32,
    duration_ticks: u64,
    duration_seconds: f64,
    tempo_map: TempoMap,
    time_sig_map: TimeSigMap,
    events: Vec<TimelineEvent>,
    tracks: Vec<TrackSummary>,
    chaser: MidiStateChaser,

    // Transport & playback state
    is_playing: bool,
    current_seconds: f64,
    current_tick: f64,
    event_cursor: usize,
    speed_ratio: f64,
    transpose: i8,
    is_loop_enabled: bool,
    loop_start_tick: u64,
    loop_end_tick: u64,

    // Metronome
    is_metronome_enabled: bool,
    metronome_volume: f32,
    metronome_scratch: Vec<MetronomeBeat>,

    // Per-channel MIDI state & sounded notes
    channel_states: [ChannelState; MIDI_CHANNEL_COUNT],
    active_notes: Vec<ActiveNote>,
    active_measure_id: Option<String>,

    // Live hardware/virtual MIDI performance routing (works even when transport is stopped)
    live_sound_font_ids: [Option<String>; MIDI_CHANNEL_COUNT],
    default_live_sound_font_id: Option<String>,

    // Anti-click fade-out envelope (applied right after Stop / Seek)
    fade_out_remaining: u32,
    fade_out_total: u32,

    // External MIDI packet outbox populated per render call
    emit_external_midi: bool,
    midi_outbox: Vec<RawMidiPacket>,

    // Optional local synthesizer mute (keeps timeline, playhead, and MIDI OUT running cleanly
    // when driving an external DAW/hardware synth so there is zero double-layered audio).
    is_local_audio_muted: bool,
}

impl MidiStageEngine {
    pub fn new(sample_rate: u32) -> Result<Self, MidistageError> {
        let synth = SlottedSynthRouter::new(sample_rate)?;
        let fade_samples = ((sample_rate as f32 * FADE_OUT_MS) / 1000.0).max(16.0) as u32;
        Ok(Self {
            sample_rate,
            synth,
            ppqn: 480,
            duration_ticks: 0,
            duration_seconds: 0.0,
            tempo_map: TempoMap::constant(480, 120.0),
            time_sig_map: TimeSigMap::common_time(480),
            events: Vec::new(),
            tracks: Vec::new(),
            chaser: MidiStateChaser::default(),
            is_playing: false,
            current_seconds: 0.0,
            current_tick: 0.0,
            event_cursor: 0,
            speed_ratio: 1.0,
            transpose: 0,
            is_loop_enabled: false,
            loop_start_tick: 0,
            loop_end_tick: 0,
            is_metronome_enabled: false,
            metronome_volume: 0.8,
            metronome_scratch: Vec::with_capacity(16),
            channel_states: [ChannelState::default(); MIDI_CHANNEL_COUNT],
            active_notes: Vec::with_capacity(64),
            active_measure_id: None,
            live_sound_font_ids: std::array::from_fn(|_| None),
            default_live_sound_font_id: None,
            fade_out_remaining: 0,
            fade_out_total: fade_samples,
            emit_external_midi: false,
            midi_outbox: Vec::with_capacity(64),
            is_local_audio_muted: false,
        })
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn load_midi(&mut self, bytes: &[u8]) -> Result<LoadSummary, MidistageError> {
        let seq = parse_smf(bytes)?;
        let mut summary = seq.summary();
        self.apply_sequence(seq);
        summary.missing_sound_fonts =
            self.compute_missing_sound_fonts(&summary.required_sound_fonts);
        Ok(summary)
    }

    pub fn load_score(&mut self, score: &PlaybackScore) -> Result<LoadSummary, MidistageError> {
        let seq = build_from_score(score)?;
        let mut summary = seq.summary();
        self.apply_sequence(seq);
        summary.missing_sound_fonts =
            self.compute_missing_sound_fonts(&summary.required_sound_fonts);
        Ok(summary)
    }

    /// Attaches an external shared SoundFont registry so multiple `MidiStageEngine` instances
    /// share the exact same parsed `Arc<SoundFont>` memory with zero duplication.
    pub fn use_shared_registry(&mut self, registry: SharedSoundFontRegistry) {
        self.synth.set_shared_registry(registry);
    }

    pub fn shared_registry(&self) -> SharedSoundFontRegistry {
        self.synth.registry().clone()
    }

    /// Registers a named `.sf2` SoundFont in the shared registry (auto-deduplicated by id & SHA-256).
    pub fn register_soundfont(
        &mut self,
        id: &str,
        sf2_bytes: &[u8],
    ) -> Result<RegisteredSoundFontInfo, MidistageError> {
        self.synth.registry().register_sf2(id, sf2_bytes)
    }

    /// Registers a named declarative algorithmic `SynthPatch` in the shared registry.
    pub fn register_synth(
        &mut self,
        id: &str,
        patch: SynthPatch,
    ) -> Result<RegisteredSoundFontInfo, MidistageError> {
        let info = self.synth.registry().register_synth(id, patch)?;
        if !info.is_reused_from_cache {
            self.synth.evict_named_instance(id);
        }
        Ok(info)
    }

    /// Parses and registers a named declarative algorithmic synth patch from JSON bytes.
    pub fn register_synth_json(
        &mut self,
        id: &str,
        json_bytes: &[u8],
    ) -> Result<RegisteredSoundFontInfo, MidistageError> {
        let info = self.synth.registry().register_synth_json(id, json_bytes)?;
        if !info.is_reused_from_cache {
            self.synth.evict_named_instance(id);
        }
        Ok(info)
    }

    /// Registers a named `.wav` Sampler instrument in the shared registry.
    pub fn register_sample_wav(
        &mut self,
        id: &str,
        wav_bytes: &[u8],
        config: SampleZoneConfig,
        should_replace: bool,
    ) -> Result<RegisteredSoundFontInfo, MidistageError> {
        let zone = SampleZone::from_wav_bytes(wav_bytes, config)?;
        let info = self
            .synth
            .registry()
            .register_sampler_zone(id, zone, should_replace)?;
        self.synth.evict_named_instance(id);
        Ok(info)
    }

    /// Registers a named interleaved `i16` PCM Sampler instrument in the shared registry.
    #[allow(clippy::too_many_arguments)]
    pub fn register_sample_pcm(
        &mut self,
        id: &str,
        pcm_i16: &[i16],
        channels: u16,
        sample_rate: u32,
        config: SampleZoneConfig,
        should_replace: bool,
    ) -> Result<RegisteredSoundFontInfo, MidistageError> {
        let zone = SampleZone::from_interleaved_i16(pcm_i16, channels, sample_rate, config)?;
        let info = self
            .synth
            .registry()
            .register_sampler_zone(id, zone, should_replace)?;
        self.synth.evict_named_instance(id);
        Ok(info)
    }

    pub fn has_soundfont(&self, id: &str) -> bool {
        self.synth.registry().contains(id)
    }

    pub fn unregister_soundfont(&mut self, id: &str) -> bool {
        self.synth.evict_named_instance(id);
        self.synth.registry().unregister(id)
    }

    pub fn list_soundfonts(&self) -> Vec<RegisteredSoundFontInfo> {
        self.synth.registry().list()
    }

    fn compute_missing_sound_fonts(&self, required: &[String]) -> Vec<String> {
        required
            .iter()
            .filter(|id| !self.synth.registry().contains(id))
            .cloned()
            .collect()
    }

    pub fn load_soundfont_full(&mut self, sf2_bytes: &[u8]) -> Result<usize, MidistageError> {
        let preset_count = self.synth.load_full_soundfont(sf2_bytes)?;
        self.reapply_channel_programs_to_synth();
        Ok(preset_count)
    }

    pub fn clear_soundfont_full(&mut self) {
        self.synth.clear_full_soundfont();
    }

    pub fn load_soundfont_slot(
        &mut self,
        bank: u16,
        program: u8,
        sf2_bytes: &[u8],
    ) -> Result<(), MidistageError> {
        self.synth.mount_slot(bank, program, sf2_bytes)
    }

    pub fn unload_soundfont_slot(&mut self, bank: u16, program: u8) {
        self.synth.unmount_slot(bank, program);
    }

    pub fn load_sample_slot(&mut self, bank: u16, program: u8, zones: Vec<SampleZone>) {
        self.synth.mount_sample_slot(bank, program, zones);
    }

    pub fn add_sample_zone(&mut self, bank: u16, program: u8, zone: SampleZone) {
        self.synth.add_sample_zone(bank, program, zone);
    }

    pub fn load_sample_wav_slot(
        &mut self,
        bank: u16,
        program: u8,
        wav_bytes: &[u8],
        config: SampleZoneConfig,
        should_replace_slot: bool,
    ) -> Result<(), MidistageError> {
        let zone = SampleZone::from_wav_bytes(wav_bytes, config)?;
        if should_replace_slot {
            self.synth.mount_sample_slot(bank, program, vec![zone]);
        } else {
            self.synth.add_sample_zone(bank, program, zone);
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn load_sample_pcm_slot(
        &mut self,
        bank: u16,
        program: u8,
        pcm_i16: &[i16],
        channels: u16,
        sample_rate: u32,
        config: SampleZoneConfig,
        should_replace_slot: bool,
    ) -> Result<(), MidistageError> {
        let zone = SampleZone::from_interleaved_i16(pcm_i16, channels, sample_rate, config)?;
        if should_replace_slot {
            self.synth.mount_sample_slot(bank, program, vec![zone]);
        } else {
            self.synth.add_sample_zone(bank, program, zone);
        }
        Ok(())
    }

    pub fn unload_sample_slot(&mut self, bank: u16, program: u8) {
        self.synth.unmount_sample_slot(bank, program);
    }

    pub fn set_slot_budget(&mut self, max_slot_count: usize, max_slot_bytes: usize) {
        self.synth.set_slot_budget(max_slot_count, max_slot_bytes);
    }

    pub fn slot_memory_stats(&self) -> SlotMemoryStats {
        self.synth.slot_memory_stats()
    }

    pub fn set_emit_external_midi(&mut self, enabled: bool) {
        self.emit_external_midi = enabled;
        if !enabled {
            self.midi_outbox.clear();
        }
    }

    /// Mutes or unmutes local audio synthesis output without pausing timeline scheduling,
    /// playhead snapshots, or external MIDI OUT emission (ideal when driving Cubase or
    /// an external hardware synthesizer without double-layered audio).
    pub fn set_local_audio_muted(&mut self, is_muted: bool) {
        if self.is_local_audio_muted != is_muted {
            self.is_local_audio_muted = is_muted;
            if is_muted {
                self.synth.all_notes_off(false);
            }
        }
    }

    pub fn is_local_audio_muted(&self) -> bool {
        self.is_local_audio_muted
    }

    pub fn drain_external_midi(&mut self) -> Vec<RawMidiPacket> {
        std::mem::take(&mut self.midi_outbox)
    }

    /// Binds a live MIDI input channel (or default fallback when `channel` is `None`) to a named
    /// SoundFont, Sampler, or Algorithmic Synth ID for real-time keyboard playing.
    pub fn set_live_soundfont(&mut self, channel: Option<u8>, sound_font_id: Option<&str>) {
        let normalized = sound_font_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        match channel {
            Some(ch) => {
                self.live_sound_font_ids[usize::from(ch & 0x0F)] = normalized;
            }
            None => {
                self.default_live_sound_font_id = normalized;
            }
        }
    }

    /// Injects a real-time 3-byte MIDI channel voice message (e.g. from hardware `midir` MIDI IN
    /// or an on-screen keyboard) directly into the synthesizer without requiring transport playback.
    pub fn send_live_midi(&mut self, status: u8, data1: u8, data2: u8) {
        let cmd = status & 0xF0;
        let ch = status & 0x0F;
        let ch_idx = usize::from(ch);
        let d1 = data1 & 0x7F;
        let d2 = data2 & 0x7F;

        match cmd {
            0x80 => {
                self.synth.note_off(ch, d1);
            }
            0x90 => {
                if d2 == 0 {
                    self.synth.note_off(ch, d1);
                } else {
                    let bank = self.channel_states[ch_idx].effective_bank(ch);
                    let program = self.channel_states[ch_idx].program;
                    let sf_id = self.live_sound_font_ids[ch_idx]
                        .as_deref()
                        .or(self.default_live_sound_font_id.as_deref());
                    self.synth.note_on_named(sf_id, ch, bank, program, d1, d2);
                }
            }
            0xB0 => {
                match d1 {
                    0 => self.channel_states[ch_idx].bank_msb = d2,
                    32 => self.channel_states[ch_idx].bank_lsb = d2,
                    _ => {}
                }
                self.synth.control_change(ch, d1, d2);
            }
            0xC0 => {
                self.channel_states[ch_idx].program = d1;
                let bank = self.channel_states[ch_idx].effective_bank(ch);
                self.synth.program_change(ch, bank, d1);
            }
            0xE0 => {
                let value_14bit = u16::from(d1) | (u16::from(d2) << 7);
                self.channel_states[ch_idx].pitch_bend = value_14bit;
                self.synth.pitch_bend(ch, value_14bit);
            }
            _ => {}
        }
    }

    pub fn play(&mut self) {
        if self.duration_ticks > 0 && self.current_tick >= self.duration_ticks as f64 {
            self.seek_tick(0);
        }
        self.is_playing = true;
    }

    pub fn pause(&mut self) {
        if self.is_playing {
            self.is_playing = false;
            self.release_all_active_notes(0, false);
        }
    }

    pub fn stop(&mut self) {
        self.is_playing = false;
        self.release_all_active_notes(0, false);
        self.trigger_anti_click_fade();
        self.seek_tick(0);
    }

    pub fn seek_tick(&mut self, target_tick: u64) {
        let clamped = target_tick.min(self.duration_ticks);
        self.release_all_active_notes(0, false);
        self.trigger_anti_click_fade();

        self.current_tick = clamped as f64;
        self.current_seconds = self.tempo_map.tick_to_seconds(self.current_tick);
        self.event_cursor = self.events.partition_point(|ev| ev.tick < clamped);
        self.active_measure_id = None;
        self.chase_and_apply_state(clamped, 0);
    }

    pub fn seek_seconds(&mut self, target_seconds: f64) {
        let safe_sec = if target_seconds.is_finite() && target_seconds > 0.0 {
            target_seconds.min(self.duration_seconds)
        } else {
            0.0
        };
        let tick = self.tempo_map.seconds_to_tick(safe_sec).round().max(0.0) as u64;
        self.seek_tick(tick);
    }

    pub fn seek_bar_beat(&mut self, bar: u32, beat: u32) {
        let tick = self.time_sig_map.bar_beat_to_tick(bar, beat);
        self.seek_tick(tick);
    }

    pub fn set_speed_ratio(&mut self, ratio: f64) -> Result<(), MidistageError> {
        if !ratio.is_finite() || !(0.1..=4.0).contains(&ratio) {
            return Err(MidistageError::InvalidSpeedRatio(ratio));
        }
        self.speed_ratio = ratio;
        Ok(())
    }

    pub fn set_transpose(&mut self, semitones: i8) -> Result<(), MidistageError> {
        if !(-48..=48).contains(&semitones) {
            return Err(MidistageError::InvalidTranspose(semitones));
        }
        self.transpose = semitones;
        Ok(())
    }

    pub fn set_loop_range(
        &mut self,
        range: Option<(u64, u64)>,
    ) -> Result<(), MidistageError> {
        match range {
            None => {
                self.is_loop_enabled = false;
                self.loop_start_tick = 0;
                self.loop_end_tick = 0;
                Ok(())
            }
            Some((start_tick, end_tick)) => {
                if start_tick >= end_tick {
                    return Err(MidistageError::InvalidLoopRange {
                        start_tick,
                        end_tick,
                    });
                }
                self.is_loop_enabled = true;
                self.loop_start_tick = start_tick;
                self.loop_end_tick = end_tick;
                Ok(())
            }
        }
    }

    pub fn set_track_mute(&mut self, track_index: usize, is_muted: bool) {
        if let Some(track) = self.tracks.get_mut(track_index) {
            track.is_muted = is_muted;
            if !self.is_track_audible(track_index) {
                self.release_notes_for_track(track_index, 0);
            }
        }
    }

    pub fn set_track_solo(&mut self, track_index: usize, is_solo: bool) {
        if let Some(track) = self.tracks.get_mut(track_index) {
            track.is_solo = is_solo;
        }
        // Release notes on any track that just became inaudible due to solo change.
        let count = self.tracks.len();
        for idx in 0..count {
            if !self.is_track_audible(idx) {
                self.release_notes_for_track(idx, 0);
            }
        }
    }

    pub fn set_metronome(&mut self, is_enabled: bool, volume: f32) {
        self.is_metronome_enabled = is_enabled;
        if volume.is_finite() {
            self.metronome_volume = volume.clamp(0.0, 1.5);
        }
    }

    pub fn active_note_count(&self) -> usize {
        self.active_notes.len()
    }

    pub fn active_voice_count(&self) -> usize {
        self.synth.active_voice_count()
    }

    pub fn channel_state(&self, channel: u8) -> ChannelState {
        self.channel_states[usize::from(channel & 0x0F)]
    }

    pub fn tracks(&self) -> &[TrackSummary] {
        &self.tracks
    }

    pub fn playhead_snapshot(&self) -> PlayheadSnapshot {
        let tick_u64 = self.current_tick.max(0.0).floor() as u64;
        let bar_beat = self.time_sig_map.tick_to_bar_beat(tick_u64);
        let beat_fraction = if bar_beat.beat_ticks > 0 {
            (bar_beat.tick_in_beat as f64) / (bar_beat.beat_ticks as f64)
        } else {
            0.0
        };
        let mut active_note_ids = Vec::with_capacity(self.active_notes.len());
        for note in &self.active_notes {
            if let Some(ref id) = note.note_id {
                if !active_note_ids.iter().any(|existing| existing == id) {
                    active_note_ids.push(id.clone());
                }
            }
        }

        PlayheadSnapshot {
            is_playing: self.is_playing,
            seconds: self.current_seconds,
            tick: tick_u64,
            bar: bar_beat.bar,
            beat: bar_beat.beat,
            beat_fraction,
            numerator: bar_beat.numerator,
            denominator: bar_beat.denominator,
            duration_ticks: self.duration_ticks,
            duration_seconds: self.duration_seconds,
            speed_ratio: self.speed_ratio,
            transpose: self.transpose,
            is_loop_enabled: self.is_loop_enabled,
            loop_start_tick: self.loop_start_tick,
            loop_end_tick: self.loop_end_tick,
            active_note_ids,
            active_measure_id: self.active_measure_id.clone(),
        }
    }

    /// Renders stereo PCM frames into `left` and `right` with sample-accurate MIDI scheduling,
    /// mid-block A-B loop wrap, metronome synthesis, and NaN/Inf sanitization.
    pub fn render_stereo(&mut self, left: &mut [f32], right: &mut [f32]) {
        let total_frames = left.len().min(right.len());
        if total_frames == 0 {
            return;
        }
        self.midi_outbox.clear();

        let mut offset = 0_usize;
        while offset < total_frames {
            let chunk = (total_frames - offset).min(MAX_RENDER_SUB_CHUNK);
            self.render_chunk(
                &mut left[offset..offset + chunk],
                &mut right[offset..offset + chunk],
                offset as u32,
            );
            offset += chunk;
        }

        if self.is_local_audio_muted {
            left[..total_frames].fill(0.0);
            right[..total_frames].fill(0.0);
            return;
        }

        // Apply short linear anti-click fade if triggered by Stop or Seek.
        if self.fade_out_remaining > 0 {
            let total_f = self.fade_out_total.max(1) as f32;
            for idx in 0..total_frames {
                if self.fade_out_remaining == 0 {
                    break;
                }
                let gain = 1.0 - (self.fade_out_remaining as f32 / total_f);
                left[idx] *= gain;
                right[idx] *= gain;
                self.fade_out_remaining -= 1;
            }
        }
    }

    fn render_chunk(&mut self, left: &mut [f32], right: &mut [f32], base_sample_offset: u32) {
        let frames = left.len();
        if !self.is_playing {
            if self.is_local_audio_muted {
                left.fill(0.0);
                right.fill(0.0);
            } else {
                self.synth.render(left, right);
            }
            return;
        }

        let mut rendered = 0_usize;
        let mut loop_guard = 0_u8;

        while rendered < frames && loop_guard < 8 {
            loop_guard += 1;
            let remaining = frames - rendered;
            if !self.is_playing {
                if self.is_local_audio_muted {
                    left[rendered..].fill(0.0);
                    right[rendered..].fill(0.0);
                } else {
                    self.synth.render(&mut left[rendered..], &mut right[rendered..]);
                }
                break;
            }

            let dt_sec = (remaining as f64 / f64::from(self.sample_rate)) * self.speed_ratio;
            let next_sec = self.current_seconds + dt_sec;
            let next_tick = self.tempo_map.seconds_to_tick(next_sec);

            // Check mid-block A-B loop wrap.
            if self.is_loop_enabled && self.current_tick < self.loop_end_tick as f64 {
                let loop_end_f = self.loop_end_tick as f64;
                if next_tick >= loop_end_f {
                    let loop_end_sec = self.tempo_map.tick_to_seconds(loop_end_f);
                    let sec_to_end = (loop_end_sec - self.current_seconds).max(0.0);
                    let frames_to_end = ((sec_to_end / self.speed_ratio) * f64::from(self.sample_rate))
                        .round() as usize;
                    let sub_frames = frames_to_end.min(remaining);

                    if sub_frames > 0 {
                        self.render_linear_span(
                            &mut left[rendered..rendered + sub_frames],
                            &mut right[rendered..rendered + sub_frames],
                            base_sample_offset + rendered as u32,
                            self.current_tick,
                            loop_end_f,
                        );
                        rendered += sub_frames;
                    }

                    // Wrap back to loop_start cleanly: release active notes + sustain + chase state!
                    self.release_all_active_notes(base_sample_offset + rendered as u32, false);
                    self.current_tick = self.loop_start_tick as f64;
                    self.current_seconds = self.tempo_map.tick_to_seconds(self.current_tick);
                    self.event_cursor = self
                        .events
                        .partition_point(|ev| ev.tick < self.loop_start_tick);
                    self.chase_and_apply_state(
                        self.loop_start_tick,
                        base_sample_offset + rendered as u32,
                    );
                    continue;
                }
            }

            // Normal span without loop wrap.
            self.render_linear_span(
                &mut left[rendered..rendered + remaining],
                &mut right[rendered..rendered + remaining],
                base_sample_offset + rendered as u32,
                self.current_tick,
                next_tick,
            );
            self.current_seconds = next_sec;
            self.current_tick = next_tick;
            rendered += remaining;

            // Stop cleanly once end of song is reached (when loop is off).
            if !self.is_loop_enabled && self.duration_ticks > 0 && self.current_tick >= self.duration_ticks as f64 {
                self.is_playing = false;
                self.release_all_active_notes(base_sample_offset + rendered as u32, false);
            }
        }
    }

    fn render_linear_span(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        base_sample_offset: u32,
        start_tick: f64,
        end_tick: f64,
    ) {
        let frames = left.len();
        if frames == 0 {
            return;
        }
        let span_ticks = (end_tick - start_tick).max(1e-9);
        let start_tick_u64 = start_tick.max(0.0).ceil() as u64;
        let end_tick_u64 = end_tick.max(0.0).ceil() as u64;

        // Collect metronome beats inside this span into pre-allocated scratch buffer (zero alloc).
        let mut metro_idx = 0_usize;
        if self.is_metronome_enabled {
            let m_start = if start_tick == 0.0 { 0 } else { start_tick_u64 };
            self.time_sig_map
                .collect_beats_in_range(m_start, end_tick_u64, &mut self.metronome_scratch);
        } else {
            self.metronome_scratch.clear();
        }

        let mut local_frame = 0_usize;
        let max_tick_exclusive = end_tick;

        loop {
            let next_ev_tick = self
                .events
                .get(self.event_cursor)
                .filter(|ev| (ev.tick as f64) < max_tick_exclusive)
                .map(|ev| ev.tick as f64);
            let next_metro_tick = self
                .metronome_scratch
                .get(metro_idx)
                .map(|b| b.tick as f64);

            let next_action_tick = match (next_ev_tick, next_metro_tick) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (Some(a), None) => Some(a),
                (None, Some(b)) => Some(b),
                (None, None) => None,
            };

            let Some(action_tick) = next_action_tick else {
                break;
            };

            let target_frame = (((action_tick - start_tick) / span_ticks) * frames as f64)
                .floor()
                .clamp(0.0, frames as f64) as usize;

            if target_frame > local_frame {
                if self.is_local_audio_muted {
                    left[local_frame..target_frame].fill(0.0);
                    right[local_frame..target_frame].fill(0.0);
                } else {
                    self.synth.render(
                        &mut left[local_frame..target_frame],
                        &mut right[local_frame..target_frame],
                    );
                }
                local_frame = target_frame;
            }

            // Fire metronome beats due at or before action_tick.
            while let Some(beat) = self.metronome_scratch.get(metro_idx).copied() {
                if (beat.tick as f64) <= action_tick {
                    if !self.is_local_audio_muted {
                        self.synth.trigger_metronome(beat.accent, self.metronome_volume);
                    }
                    metro_idx += 1;
                } else {
                    break;
                }
            }

            // Fire timeline MIDI events due at or before action_tick.
            while let Some(ev) = self.events.get(self.event_cursor) {
                if (ev.tick as f64) <= action_tick && (ev.tick as f64) < max_tick_exclusive {
                    let ev_cloned = ev.clone();
                    self.event_cursor += 1;
                    self.dispatch_event(&ev_cloned, base_sample_offset + local_frame as u32);
                } else {
                    break;
                }
            }
        }

        if local_frame < frames {
            if self.is_local_audio_muted {
                left[local_frame..frames].fill(0.0);
                right[local_frame..frames].fill(0.0);
            } else {
                self.synth
                    .render(&mut left[local_frame..frames], &mut right[local_frame..frames]);
            }
        }
    }

    fn dispatch_event(&mut self, event: &TimelineEvent, sample_offset: u32) {
        let ch = event.channel & 0x0F;
        let ch_idx = usize::from(ch);

        match &event.kind {
            TimelineEventKind::BankSelectMsb { value } => {
                self.channel_states[ch_idx].bank_msb = *value;
                let bank = self.channel_states[ch_idx].effective_bank(ch);
                let prog = self.channel_states[ch_idx].program;
                self.synth.program_change(ch, bank, prog);
                self.push_external_midi(sample_offset, 0xB0 | ch, 0, *value);
            }
            TimelineEventKind::BankSelectLsb { value } => {
                self.channel_states[ch_idx].bank_lsb = *value;
                let bank = self.channel_states[ch_idx].effective_bank(ch);
                let prog = self.channel_states[ch_idx].program;
                self.synth.program_change(ch, bank, prog);
                self.push_external_midi(sample_offset, 0xB0 | ch, 32, *value);
            }
            TimelineEventKind::ProgramChange { program } => {
                self.channel_states[ch_idx].program = *program;
                let bank = self.channel_states[ch_idx].effective_bank(ch);
                self.synth.program_change(ch, bank, *program);
                self.push_external_midi(sample_offset, 0xC0 | ch, *program, 0);
            }
            TimelineEventKind::ControlChange { controller, value } => {
                self.channel_states[ch_idx].apply_kind(&event.kind);
                self.synth.control_change(ch, *controller, *value);
                self.push_external_midi(sample_offset, 0xB0 | ch, *controller, *value);
            }
            TimelineEventKind::PitchBend { value } => {
                self.channel_states[ch_idx].pitch_bend = *value;
                self.synth.pitch_bend(ch, *value);
                let lsb = (*value & 0x7F) as u8;
                let msb = ((*value >> 7) & 0x7F) as u8;
                self.push_external_midi(sample_offset, 0xE0 | ch, lsb, msb);
            }
            TimelineEventKind::NoteOn {
                pitch,
                velocity,
                note_id,
                measure_id,
            } => {
                if !self.is_track_audible(event.track_index) {
                    return;
                }
                let sounded_pitch = self.apply_transpose(ch, *pitch);
                let bank = self.channel_states[ch_idx].effective_bank(ch);
                let program = self.channel_states[ch_idx].program;
                let track_sf_id = self
                    .tracks
                    .get(event.track_index)
                    .and_then(|t| t.sound_font_id.as_deref())
                    .map(str::to_owned);
                if !self.is_local_audio_muted {
                    self.synth.note_on_named(
                        track_sf_id.as_deref(),
                        ch,
                        bank,
                        program,
                        sounded_pitch,
                        *velocity,
                    );
                }
                self.push_external_midi(sample_offset, 0x90 | ch, sounded_pitch, *velocity);

                if let Some(m_id) = measure_id {
                    self.active_measure_id = Some(m_id.clone());
                }

                self.active_notes.push(ActiveNote {
                    track_index: event.track_index,
                    channel: ch,
                    original_pitch: *pitch,
                    sounded_pitch,
                    note_id: note_id.clone(),
                });
            }
            TimelineEventKind::NoteOff { pitch, note_id } => {
                // Match by (track, ch, original_pitch, optional note_id) so live transpose never leaves stuck notes.
                let found_pos = self.active_notes.iter().position(|active| {
                    active.track_index == event.track_index
                        && active.channel == ch
                        && active.original_pitch == *pitch
                        && (note_id.is_none() || active.note_id == *note_id)
                });
                if let Some(pos) = found_pos {
                    let active = self.active_notes.swap_remove(pos);
                    self.synth.note_off(ch, active.sounded_pitch);
                    self.push_external_midi(sample_offset, 0x80 | ch, active.sounded_pitch, 0);
                }
            }
        }
    }

    fn apply_sequence(&mut self, seq: ParsedSequence) {
        self.is_playing = false;
        self.release_all_active_notes(0, true);

        // Pin instruments required by the newly loaded score so LRU keeps them warm & reusable.
        let required_pairs: Vec<(u16, u8)> = seq
            .required_programs
            .iter()
            .map(|req| (req.bank, req.program))
            .collect();
        self.synth.set_pinned_programs(required_pairs);

        self.ppqn = seq.ppqn;
        self.duration_ticks = seq.duration_ticks;
        self.duration_seconds = seq.tempo_map.tick_to_seconds(seq.duration_ticks as f64);
        self.tempo_map = seq.tempo_map;
        self.time_sig_map = seq.time_sig_map;
        self.chaser = MidiStateChaser::build(&seq.events);
        self.events = seq.events;
        self.tracks = seq.tracks;
        self.is_loop_enabled = false;
        self.loop_start_tick = 0;
        self.loop_end_tick = 0;
        self.current_tick = 0.0;
        self.current_seconds = 0.0;
        self.event_cursor = 0;
        self.active_measure_id = None;
        self.channel_states = [ChannelState::default(); MIDI_CHANNEL_COUNT];
        self.chase_and_apply_state(0, 0);
    }

    fn apply_transpose(&self, channel: u8, original_pitch: u8) -> u8 {
        // MIDI Channel 10 (index 9) percussion is strictly exempt from live transposition.
        if channel == DRUM_CHANNEL || self.transpose == 0 {
            return original_pitch & 0x7F;
        }
        let shifted = i16::from(original_pitch) + i16::from(self.transpose);
        shifted.clamp(0, 127) as u8
    }

    fn is_track_audible(&self, track_index: usize) -> bool {
        let Some(track) = self.tracks.get(track_index) else {
            return true;
        };
        let any_solo = self.tracks.iter().any(|t| t.is_solo);
        if any_solo {
            track.is_solo && !track.is_muted
        } else {
            !track.is_muted
        }
    }

    fn release_notes_for_track(&mut self, track_index: usize, sample_offset: u32) {
        let mut idx = 0_usize;
        while idx < self.active_notes.len() {
            if self.active_notes[idx].track_index == track_index {
                let active = self.active_notes.swap_remove(idx);
                self.synth.note_off(active.channel, active.sounded_pitch);
                self.push_external_midi(
                    sample_offset,
                    0x80 | active.channel,
                    active.sounded_pitch,
                    0,
                );
            } else {
                idx += 1;
            }
        }
    }

    fn release_all_active_notes(&mut self, sample_offset: u32, immediate: bool) {
        while let Some(active) = self.active_notes.pop() {
            self.synth.note_off(active.channel, active.sounded_pitch);
            self.push_external_midi(
                sample_offset,
                0x80 | active.channel,
                active.sounded_pitch,
                0,
            );
        }
        for ch in 0..MIDI_CHANNEL_COUNT as u8 {
            if self.channel_states[usize::from(ch)].sustain >= 64 {
                self.channel_states[usize::from(ch)].sustain = 0;
                self.synth.control_change(ch, 64, 0);
                self.push_external_midi(sample_offset, 0xB0 | ch, 64, 0);
            }
        }
        if immediate {
            self.synth.all_notes_off(true);
        }
    }

    fn chase_and_apply_state(&mut self, target_tick: u64, sample_offset: u32) {
        let chased = self.chaser.chase(target_tick, false);
        self.channel_states = chased;

        for (idx, st) in chased.iter().enumerate() {
            let ch = idx as u8;
            let bank = st.effective_bank(ch);
            self.synth.program_change(ch, bank, st.program);
            self.synth.control_change(ch, 7, st.volume);
            self.synth.control_change(ch, 10, st.pan);
            self.synth.control_change(ch, 11, st.expression);
            self.synth.control_change(ch, 1, st.modulation);
            self.synth.control_change(ch, 64, st.sustain);
            self.synth.pitch_bend(ch, st.pitch_bend);

            if self.emit_external_midi {
                self.push_external_midi(sample_offset, 0xB0 | ch, 0, st.bank_msb);
                self.push_external_midi(sample_offset, 0xB0 | ch, 32, st.bank_lsb);
                self.push_external_midi(sample_offset, 0xC0 | ch, st.program, 0);
                self.push_external_midi(sample_offset, 0xB0 | ch, 7, st.volume);
                self.push_external_midi(sample_offset, 0xB0 | ch, 10, st.pan);
                self.push_external_midi(sample_offset, 0xB0 | ch, 11, st.expression);
                self.push_external_midi(sample_offset, 0xB0 | ch, 1, st.modulation);
                self.push_external_midi(sample_offset, 0xB0 | ch, 64, st.sustain);
                let lsb = (st.pitch_bend & 0x7F) as u8;
                let msb = ((st.pitch_bend >> 7) & 0x7F) as u8;
                self.push_external_midi(sample_offset, 0xE0 | ch, lsb, msb);
            }
        }
    }

    fn reapply_channel_programs_to_synth(&mut self) {
        for (idx, st) in self.channel_states.iter().enumerate() {
            let ch = idx as u8;
            self.synth
                .program_change(ch, st.effective_bank(ch), st.program);
        }
    }

    fn trigger_anti_click_fade(&mut self) {
        self.fade_out_remaining = self.fade_out_total;
    }

    #[inline]
    fn push_external_midi(&mut self, sample_offset: u32, status: u8, data1: u8, data2: u8) {
        if self.emit_external_midi {
            self.midi_outbox.push(RawMidiPacket {
                sample_offset,
                status,
                data1,
                data2,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        ScoreControlEvent, ScoreControlKind, ScoreNote, ScoreTrack, TempoCurveKind, TempoPoint,
        TimeSignaturePoint,
    };

    fn sample_score() -> PlaybackScore {
        PlaybackScore {
            ppqn: 480,
            default_sound_font_id: None,
            time_signatures: vec![
                TimeSignaturePoint {
                    tick: 0,
                    numerator: 4,
                    denominator: 4,
                    custom_bar_ticks: None,
                },
                TimeSignaturePoint {
                    tick: 1920,
                    numerator: 3,
                    denominator: 4,
                    custom_bar_ticks: None,
                },
            ],
            tempo_events: vec![
                TempoPoint {
                    tick: 0,
                    bpm: 120.0,
                    curve: TempoCurveKind::Step,
                },
                TempoPoint {
                    tick: 1920,
                    bpm: 60.0,
                    curve: TempoCurveKind::Step,
                },
            ],
            tracks: vec![
                ScoreTrack {
                    id: "piano".to_owned(),
                    name: "Piano".to_owned(),
                    default_channel: 0,
                    default_bank: 0,
                    default_program: 0,
                    sound_font_id: None,
                    notes: vec![
                        ScoreNote {
                            start_tick: 0,
                            duration_ticks: 480,
                            pitch: 60,
                            velocity: 100,
                            channel: None,
                            note_id: Some("n1".to_owned()),
                            measure_id: Some("m1".to_owned()),
                        },
                        ScoreNote {
                            start_tick: 960,
                            duration_ticks: 960,
                            pitch: 64,
                            velocity: 100,
                            channel: None,
                            note_id: Some("n2".to_owned()),
                            measure_id: Some("m1".to_owned()),
                        },
                    ],
                    controls: vec![
                        ScoreControlEvent {
                            tick: 480,
                            channel: None,
                            kind: ScoreControlKind::ProgramChange { program: 40 },
                        },
                        ScoreControlEvent {
                            tick: 480,
                            channel: None,
                            kind: ScoreControlKind::ControlChange {
                                controller: 64,
                                value: 127,
                            },
                        },
                    ],
                },
                ScoreTrack {
                    id: "drums".to_owned(),
                    name: "Drums".to_owned(),
                    default_channel: 9,
                    default_bank: 128,
                    default_program: 0,
                    sound_font_id: None,
                    notes: vec![ScoreNote {
                        start_tick: 0,
                        duration_ticks: 240,
                        pitch: 36,
                        velocity: 110,
                        channel: Some(9),
                        note_id: Some("d1".to_owned()),
                        measure_id: Some("m1".to_owned()),
                    }],
                    controls: vec![],
                },
            ],
        }
    }

    #[test]
    fn zero_kb_fallback_produces_audible_finite_pcm() {
        let mut engine = MidiStageEngine::new(48_000).unwrap();
        let summary = engine.load_score(&sample_score()).unwrap();
        assert_eq!(summary.required_programs.len(), 3);
        assert_eq!(summary.tracks.len(), 2);

        engine.play();
        let mut left = vec![0.0_f32; 512];
        let mut right = vec![0.0_f32; 512];
        engine.render_stereo(&mut left, &mut right);

        let peak = left
            .iter()
            .chain(right.iter())
            .fold(0.0_f32, |acc, &s| {
                assert!(s.is_finite());
                acc.max(s.abs())
            });
        assert!(peak > 0.01, "expected 0 KB fallback synth to produce audible signal, peak={peak}");
        let snap = engine.playhead_snapshot();
        assert!(snap.active_note_ids.contains(&"n1".to_owned()));
        assert_eq!(snap.active_measure_id.as_deref(), Some("m1"));
    }

    #[test]
    fn transpose_exempts_drum_channel_and_live_change_has_no_stuck_notes() {
        let mut engine = MidiStageEngine::new(48_000).unwrap();
        engine.load_score(&sample_score()).unwrap();
        engine.set_emit_external_midi(true);
        engine.set_transpose(5).unwrap();
        engine.play();

        let mut left = vec![0.0_f32; 128];
        let mut right = vec![0.0_f32; 128];
        engine.render_stereo(&mut left, &mut right);
        let packets = engine.drain_external_midi();

        // Piano pitch 60 transposed to 65; Drum pitch 36 on ch9 stays 36!
        assert!(packets.iter().any(|p| p.status == 0x90 && p.data1 == 65));
        assert!(packets.iter().any(|p| p.status == 0x99 && p.data1 == 36));

        // Change transpose mid-note, then render past note-off.
        engine.set_transpose(-3).unwrap();
        let mut big_l = vec![0.0_f32; 30_000];
        let mut big_r = vec![0.0_f32; 30_000];
        engine.render_stereo(&mut big_l, &mut big_r);
        let packets_after = engine.drain_external_midi();

        // NoteOff MUST turn off original sounded pitch 65, not 57!
        assert!(packets_after.iter().any(|p| p.status == 0x80 && p.data1 == 65));
    }

    #[test]
    fn ab_loop_wrap_releases_notes_and_chases_state_cleanly() {
        let mut engine = MidiStageEngine::new(48_000).unwrap();
        engine.load_score(&sample_score()).unwrap();
        engine.set_loop_range(Some((0, 960))).unwrap();
        engine.play();

        let mut left = vec![0.0_f32; 256];
        let mut right = vec![0.0_f32; 256];
        // Render 4 seconds (4 full 1-second loops at 120 BPM).
        for _ in 0..(48_000 * 4 / 256) {
            engine.render_stereo(&mut left, &mut right);
        }
        assert!(engine.playhead_snapshot().tick < 960);

        engine.stop();
        assert_eq!(engine.active_note_count(), 0);
    }

    #[test]
    fn seek_performs_midi_state_chasing() {
        let mut engine = MidiStageEngine::new(48_000).unwrap();
        engine.load_score(&sample_score()).unwrap();
        engine.seek_tick(960);

        let ch0 = engine.channel_state(0);
        assert_eq!(ch0.program, 40);
        assert_eq!(ch0.sustain, 127);
        assert_eq!(engine.playhead_snapshot().tick, 960);
    }

    #[test]
    fn mute_releases_active_track_notes_immediately() {
        let mut engine = MidiStageEngine::new(48_000).unwrap();
        engine.load_score(&sample_score()).unwrap();
        engine.play();

        let mut left = vec![0.0_f32; 128];
        let mut right = vec![0.0_f32; 128];
        engine.render_stereo(&mut left, &mut right);
        assert_eq!(engine.active_note_count(), 2);

        engine.set_track_mute(0, true);
        assert_eq!(engine.active_note_count(), 1);
    }

    #[test]
    fn parse_valid_smf_bytes_and_reject_empty() {
        let mut engine = MidiStageEngine::new(48_000).unwrap();
        assert!(matches!(engine.load_midi(&[]), Err(MidistageError::EmptyInput)));

        // Minimal valid Format 0 SMF: 480 PPQN, 120 BPM, single C4 quarter note.
        let smf: &[u8] = &[
            b'M', b'T', b'h', b'd', 0, 0, 0, 6, 0, 0, 0, 1, 0x01, 0xE0, b'M', b'T', b'r', b'k', 0,
            0, 0, 19, 0x00, 0xFF, 0x51, 0x03, 0x07, 0xA1, 0x20, 0x00, 0x90, 0x3C, 0x64, 0x83, 0x60,
            0x80, 0x3C, 0x00, 0x00, 0xFF, 0x2F, 0x00,
        ];
        let summary = engine.load_midi(smf).unwrap();
        assert_eq!(summary.ppqn, 480);
        assert_eq!(summary.duration_ticks, 480);
        assert!((summary.duration_seconds - 0.5).abs() < 1e-6);
        assert_eq!(summary.required_programs.len(), 1);
        assert_eq!(summary.required_programs[0].min_note, 60);
    }

    #[test]
    fn lru_evicts_unused_unpinned_slots_while_reusing_shared_instruments() {
        let mut engine = MidiStageEngine::new(48_000).unwrap();
        engine.set_slot_budget(2, 64 * 1024 * 1024);

        // Load Score 1 requiring Piano (0:0) and Drums (128:0).
        engine.load_score(&sample_score()).unwrap();
        let pcm = vec![1000_i16; 256];
        engine
            .load_sample_pcm_slot(0, 0, &pcm, 1, 48_000, SampleZoneConfig::default(), true)
            .unwrap();
        engine
            .load_sample_pcm_slot(128, 0, &pcm, 1, 48_000, SampleZoneConfig::default(), true)
            .unwrap();
        assert_eq!(engine.slot_memory_stats().sample_slot_count, 2);

        // Switch to Score 2 that only requires Piano (0:0) and Flute (0:73).
        // Piano (0:0) stays pinned & reused in RAM; mounting Flute (0:73) evicts unpinned Drums (128:0)!
        let score2 = PlaybackScore {
            ppqn: 480,
            default_sound_font_id: None,
            time_signatures: vec![],
            tempo_events: vec![],
            tracks: vec![
                ScoreTrack {
                    id: "p".to_owned(),
                    name: "Piano".to_owned(),
                    default_channel: 0,
                    default_bank: 0,
                    default_program: 0,
                    sound_font_id: None,
                    notes: vec![ScoreNote {
                        start_tick: 0,
                        duration_ticks: 240,
                        pitch: 60,
                        velocity: 100,
                        channel: None,
                        note_id: None,
                        measure_id: None,
                    }],
                    controls: vec![],
                },
                ScoreTrack {
                    id: "f".to_owned(),
                    name: "Flute".to_owned(),
                    default_channel: 1,
                    default_bank: 0,
                    default_program: 73,
                    sound_font_id: None,
                    notes: vec![ScoreNote {
                        start_tick: 0,
                        duration_ticks: 240,
                        pitch: 72,
                        velocity: 100,
                        channel: None,
                        note_id: None,
                        measure_id: None,
                    }],
                    controls: vec![],
                },
            ],
        };
        engine.load_score(&score2).unwrap();
        engine
            .load_sample_pcm_slot(0, 73, &pcm, 1, 48_000, SampleZoneConfig::default(), true)
            .unwrap();

        let stats = engine.slot_memory_stats();
        assert_eq!(stats.sample_slot_count, 2);
        assert_eq!(stats.evicted_count, 1);
        assert!(stats.loaded_slots.iter().any(|s| s.bank == 0 && s.program == 0));
        assert!(stats.loaded_slots.iter().any(|s| s.bank == 0 && s.program == 73));
        assert!(!stats.loaded_slots.iter().any(|s| s.bank == 128 && s.program == 0));
    }

    #[test]
    fn shared_named_registry_mixes_soundfont_and_sampler_across_engines() {
        let registry = SharedSoundFontRegistry::new();
        let pcm: Vec<i16> = (0..2400)
            .map(|i| ((i as f32 * 0.06).sin() * 20_000.0) as i16)
            .collect();

        let mut engine_a = MidiStageEngine::new(48_000).unwrap();
        let mut engine_b = MidiStageEngine::new(48_000).unwrap();
        engine_a.use_shared_registry(registry.clone());
        engine_b.use_shared_registry(registry.clone());

        let score = PlaybackScore {
            ppqn: 480,
            default_sound_font_id: None,
            time_signatures: vec![],
            tempo_events: vec![],
            tracks: vec![
                ScoreTrack {
                    id: "guzheng".to_owned(),
                    name: "Guzheng".to_owned(),
                    default_channel: 0,
                    default_bank: 0,
                    default_program: 0,
                    sound_font_id: Some("guohub/guzheng-solo".to_owned()),
                    notes: vec![ScoreNote {
                        start_tick: 0,
                        duration_ticks: 480,
                        pitch: 60,
                        velocity: 100,
                        channel: None,
                        note_id: Some("g1".to_owned()),
                        measure_id: None,
                    }],
                    controls: vec![],
                },
                ScoreTrack {
                    id: "pad".to_owned(),
                    name: "Fallback Pad".to_owned(),
                    default_channel: 1,
                    default_bank: 0,
                    default_program: 0,
                    sound_font_id: None,
                    notes: vec![ScoreNote {
                        start_tick: 0,
                        duration_ticks: 480,
                        pitch: 67,
                        velocity: 90,
                        channel: None,
                        note_id: Some("p1".to_owned()),
                        measure_id: None,
                    }],
                    controls: vec![],
                },
            ],
        };

        let before = engine_a.load_score(&score).unwrap();
        assert_eq!(
            before.required_sound_fonts,
            vec!["guohub/guzheng-solo".to_owned()]
        );
        assert_eq!(
            before.missing_sound_fonts,
            vec!["guohub/guzheng-solo".to_owned()]
        );

        engine_a
            .register_sample_pcm(
                "guohub/guzheng-solo",
                &pcm,
                1,
                48_000,
                SampleZoneConfig::default(),
                true,
            )
            .unwrap();
        assert!(engine_b.has_soundfont("guohub/guzheng-solo"));

        let after_b = engine_b.load_score(&score).unwrap();
        assert!(after_b.missing_sound_fonts.is_empty());

        engine_b.play();
        let mut l = vec![0.0_f32; 256];
        let mut r = vec![0.0_f32; 256];
        engine_b.render_stereo(&mut l, &mut r);
        let peak = l.iter().fold(0.0_f32, |a, &b| a.max(b.abs()));
        assert!(peak > 0.05);
    }

    #[test]
    fn local_audio_mute_silences_pcm_while_preserving_midi_out_and_playhead() {
        let mut engine = MidiStageEngine::new(48_000).expect("create engine");
        engine
            .load_score(&PlaybackScore {
                ppqn: 480,
                default_sound_font_id: None,
                time_signatures: vec![],
                tempo_events: vec![],
                tracks: vec![ScoreTrack {
                    id: "t0".to_owned(),
                    name: "Lead".to_owned(),
                    default_channel: 0,
                    default_bank: 0,
                    default_program: 0,
                    sound_font_id: Some("midistage/piano-physical-grand".to_owned()),
                    notes: vec![ScoreNote {
                        start_tick: 0,
                        duration_ticks: 480,
                        pitch: 60,
                        velocity: 105,
                        channel: Some(0),
                        note_id: Some("n1".to_owned()),
                        measure_id: None,
                    }],
                    controls: vec![],
                }],
            })
            .expect("load score");
        engine.set_emit_external_midi(true);
        engine.set_local_audio_muted(true);
        assert!(engine.is_local_audio_muted());

        engine.play();
        let mut l = vec![1.0_f32; 256];
        let mut r = vec![1.0_f32; 256];
        engine.render_stereo(&mut l, &mut r);

        // Local audio must be pure silence (zero double-sound when driving Cubase/external synth)
        let peak = l
            .iter()
            .chain(r.iter())
            .fold(0.0_f32, |acc, &v| acc.max(v.abs()));
        assert_eq!(peak, 0.0);

        // External MIDI OUT and playhead must still advance normally!
        let packets = engine.drain_external_midi();
        assert!(packets.iter().any(|p| p.status == 0x90 && p.data1 == 60));
        assert!(engine.playhead_snapshot().seconds > 0.0);

        // Unmuting restores audio immediately
        engine.set_local_audio_muted(false);
        engine.seek_tick(0);
        engine.render_stereo(&mut l, &mut r);
        let unmuted_peak = l.iter().fold(0.0_f32, |acc, &v| acc.max(v.abs()));
        assert!(unmuted_peak > 0.01);
    }
}
