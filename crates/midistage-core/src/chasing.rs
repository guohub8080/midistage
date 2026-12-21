use crate::model::{
    TimelineEvent, TimelineEventKind, DRUM_BANK, DRUM_CHANNEL, MIDI_CHANNEL_COUNT,
};

const KEYFRAME_STRIDE: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChannelState {
    pub bank_msb: u8,
    pub bank_lsb: u8,
    pub program: u8,
    pub volume: u8,
    pub pan: u8,
    pub expression: u8,
    pub modulation: u8,
    pub sustain: u8,
    pub pitch_bend: u16,
}

impl Default for ChannelState {
    fn default() -> Self {
        Self {
            bank_msb: 0,
            bank_lsb: 0,
            program: 0,
            volume: 100,
            pan: 64,
            expression: 127,
            modulation: 0,
            sustain: 0,
            pitch_bend: 8192,
        }
    }
}

impl ChannelState {
    pub fn effective_bank(&self, channel: u8) -> u16 {
        if channel == DRUM_CHANNEL {
            DRUM_BANK
        } else {
            (u16::from(self.bank_msb) << 7) | u16::from(self.bank_lsb)
        }
    }

    pub fn apply_kind(&mut self, kind: &TimelineEventKind) {
        match *kind {
            TimelineEventKind::BankSelectMsb { value } => self.bank_msb = value,
            TimelineEventKind::BankSelectLsb { value } => self.bank_lsb = value,
            TimelineEventKind::ProgramChange { program } => self.program = program,
            TimelineEventKind::ControlChange { controller, value } => match controller {
                1 => self.modulation = value,
                7 => self.volume = value,
                10 => self.pan = value,
                11 => self.expression = value,
                64 => self.sustain = value,
                121 => {
                    // Reset All Controllers
                    self.modulation = 0;
                    self.expression = 127;
                    self.sustain = 0;
                    self.pitch_bend = 8192;
                }
                _ => {}
            },
            TimelineEventKind::PitchBend { value } => self.pitch_bend = value,
            TimelineEventKind::NoteOn { .. } | TimelineEventKind::NoteOff { .. } => {}
        }
    }
}

#[derive(Debug, Clone)]
struct StateKeyframe {
    tick: u64,
    control_index: usize,
    channels: [ChannelState; MIDI_CHANNEL_COUNT],
}

#[derive(Debug, Clone)]
struct ControlEntry {
    tick: u64,
    channel: u8,
    kind: TimelineEventKind,
}

#[derive(Debug, Clone, Default)]
pub struct MidiStateChaser {
    controls: Vec<ControlEntry>,
    keyframes: Vec<StateKeyframe>,
}

impl MidiStateChaser {
    pub fn build(events: &[TimelineEvent]) -> Self {
        let mut controls = Vec::new();
        let mut keyframes = Vec::new();
        let mut state = [ChannelState::default(); MIDI_CHANNEL_COUNT];

        for ev in events {
            match &ev.kind {
                TimelineEventKind::NoteOn { .. } | TimelineEventKind::NoteOff { .. } => continue,
                kind => {
                    let ch = usize::from(ev.channel & 0x0F);
                    state[ch].apply_kind(kind);
                    let idx = controls.len();
                    controls.push(ControlEntry {
                        tick: ev.tick,
                        channel: ev.channel & 0x0F,
                        kind: kind.clone(),
                    });
                    if (idx + 1) % KEYFRAME_STRIDE == 0 {
                        keyframes.push(StateKeyframe {
                            tick: ev.tick,
                            control_index: idx + 1,
                            channels: state,
                        });
                    }
                }
            }
        }

        Self {
            controls,
            keyframes,
        }
    }

    /// Computes exact 16-channel MIDI state for all control events strictly before `target_tick`
    /// (or at `target_tick` when `include_at_tick` is true).
    pub fn chase(&self, target_tick: u64, include_at_tick: bool) -> [ChannelState; MIDI_CHANNEL_COUNT] {
        let mut state = [ChannelState::default(); MIDI_CHANNEL_COUNT];
        let mut start_idx = 0_usize;

        if !self.keyframes.is_empty() {
            let kf_pos = self.keyframes.partition_point(|kf| {
                if include_at_tick {
                    kf.tick <= target_tick
                } else {
                    kf.tick < target_tick
                }
            });
            if kf_pos > 0 {
                let kf = &self.keyframes[kf_pos - 1];
                state = kf.channels;
                start_idx = kf.control_index;
            }
        }

        for entry in self.controls.get(start_idx..).unwrap_or(&[]) {
            if include_at_tick {
                if entry.tick > target_tick {
                    break;
                }
            } else if entry.tick >= target_tick {
                break;
            }
            state[usize::from(entry.channel)].apply_kind(&entry.kind);
        }

        state
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chases_bank_program_cc_sustain_and_pitch_bend_across_keyframes() {
        let mut events = Vec::new();
        for i in 0..400_u64 {
            events.push(TimelineEvent {
                tick: i * 10,
                track_index: 0,
                channel: 0,
                seq: i as usize,
                kind: TimelineEventKind::ControlChange {
                    controller: 7,
                    value: (i % 120) as u8,
                },
            });
        }
        events.push(TimelineEvent {
            tick: 1500,
            track_index: 0,
            channel: 2,
            seq: 500,
            kind: TimelineEventKind::BankSelectMsb { value: 1 },
        });
        events.push(TimelineEvent {
            tick: 1500,
            track_index: 0,
            channel: 2,
            seq: 501,
            kind: TimelineEventKind::ProgramChange { program: 48 },
        });
        events.push(TimelineEvent {
            tick: 2000,
            track_index: 0,
            channel: 2,
            seq: 502,
            kind: TimelineEventKind::ControlChange {
                controller: 64,
                value: 127,
            },
        });
        events.push(TimelineEvent {
            tick: 2500,
            track_index: 0,
            channel: 2,
            seq: 503,
            kind: TimelineEventKind::PitchBend { value: 12000 },
        });
        events.sort_by_key(|ev| (ev.tick, ev.kind.sort_priority(), ev.seq));

        let chaser = MidiStateChaser::build(&events);
        let chased = chaser.chase(3000, false);
        assert_eq!(chased[2].bank_msb, 1);
        assert_eq!(chased[2].program, 48);
        assert_eq!(chased[2].sustain, 127);
        assert_eq!(chased[2].pitch_bend, 12000);
        assert_eq!(chased[0].volume, (299 % 120) as u8);
    }
}
