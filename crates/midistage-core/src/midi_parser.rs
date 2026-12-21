use std::collections::{BTreeMap, BTreeSet};

use midly::{MetaMessage, MidiMessage, Smf, Timing, TrackEventKind};

use crate::error::MidistageError;
use crate::meter::TimeSigMap;
use crate::model::{
    LoadSummary, PlaybackScore, RequiredProgram, ScoreControlKind, TempoCurveKind, TempoPoint,
    TimeSignaturePoint, TimelineEvent, TimelineEventKind, TrackSummary, DRUM_BANK, DRUM_CHANNEL,
    MIDI_CHANNEL_COUNT,
};
use crate::registry::parse_soundfont_tag;
use crate::tempo::TempoMap;

#[derive(Debug, Clone)]
pub struct ParsedSequence {
    pub ppqn: u32,
    pub duration_ticks: u64,
    pub tempo_map: TempoMap,
    pub time_sig_map: TimeSigMap,
    pub events: Vec<TimelineEvent>,
    pub tracks: Vec<TrackSummary>,
    pub required_programs: Vec<RequiredProgram>,
    pub required_sound_fonts: Vec<String>,
}

impl ParsedSequence {
    pub fn summary(&self) -> LoadSummary {
        LoadSummary {
            ppqn: self.ppqn,
            duration_ticks: self.duration_ticks,
            duration_seconds: self.tempo_map.tick_to_seconds(self.duration_ticks as f64),
            tracks: self.tracks.clone(),
            required_programs: self.required_programs.clone(),
            required_sound_fonts: self.required_sound_fonts.clone(),
            missing_sound_fonts: Vec::new(),
        }
    }
}

pub fn parse_smf(bytes: &[u8]) -> Result<ParsedSequence, MidistageError> {
    if bytes.is_empty() {
        return Err(MidistageError::EmptyInput);
    }

    let smf = Smf::parse(bytes).map_err(|err| MidistageError::InvalidMidi(err.to_string()))?;
    let ppqn = match smf.header.timing {
        Timing::Metrical(ticks) => u32::from(ticks.as_int()),
        Timing::Timecode(_, _) => return Err(MidistageError::UnsupportedTimecode),
    };
    if ppqn == 0 {
        return Err(MidistageError::InvalidMidi("PPQN must be > 0".to_owned()));
    }

    let mut tempo_points = Vec::new();
    let mut time_sig_points = Vec::new();
    let mut events = Vec::new();
    let mut tracks = Vec::with_capacity(smf.tracks.len());
    let mut duration_ticks = 0_u64;
    let mut seq = 0_usize;

    for (track_index, track) in smf.tracks.iter().enumerate() {
        let mut abs_tick = 0_u64;
        let mut track_name = String::new();
        let mut sound_font_id: Option<String> = None;
        let mut channel_mask = 0_u16;
        let mut note_count = 0_usize;

        for event in track {
            abs_tick = abs_tick.saturating_add(u64::from(event.delta.as_int()));
            duration_ticks = duration_ticks.max(abs_tick);

            match event.kind {
                TrackEventKind::Meta(meta) => match meta {
                    MetaMessage::Tempo(us_per_quarter) => {
                        let us = us_per_quarter.as_int();
                        if us > 0 {
                            let bpm = 60_000_000.0 / f64::from(us);
                            tempo_points.push(TempoPoint {
                                tick: abs_tick,
                                bpm,
                                curve: TempoCurveKind::Step,
                            });
                        }
                    }
                    MetaMessage::TimeSignature(num, denom_pow, _, _) => {
                        let shift = u32::from(denom_pow.min(6));
                        let denominator = 1_u16 << shift;
                        time_sig_points.push(TimeSignaturePoint {
                            tick: abs_tick,
                            numerator: num.max(1),
                            denominator,
                            custom_bar_ticks: None,
                        });
                    }
                    MetaMessage::TrackName(raw_name) => {
                        let text = String::from_utf8_lossy(raw_name).trim().to_owned();
                        if track_name.is_empty() {
                            track_name = text.clone();
                        }
                        if sound_font_id.is_none() {
                            sound_font_id = parse_soundfont_tag(&text);
                        }
                    }
                    MetaMessage::InstrumentName(raw_text) | MetaMessage::Text(raw_text)
                        if sound_font_id.is_none() =>
                    {
                        let text = String::from_utf8_lossy(raw_text);
                        sound_font_id = parse_soundfont_tag(&text);
                    }
                    _ => {}
                },
                TrackEventKind::Midi { channel, message } => {
                    let ch = channel.as_int() & 0x0F;
                    channel_mask |= 1_u16 << ch;

                    let maybe_kind = match message {
                        MidiMessage::NoteOn { key, vel } => {
                            let velocity = vel.as_int() & 0x7F;
                            let pitch = key.as_int() & 0x7F;
                            if velocity == 0 {
                                Some(TimelineEventKind::NoteOff {
                                    pitch,
                                    note_id: None,
                                })
                            } else {
                                note_count += 1;
                                Some(TimelineEventKind::NoteOn {
                                    pitch,
                                    velocity,
                                    note_id: None,
                                    measure_id: None,
                                })
                            }
                        }
                        MidiMessage::NoteOff { key, .. } => Some(TimelineEventKind::NoteOff {
                            pitch: key.as_int() & 0x7F,
                            note_id: None,
                        }),
                        MidiMessage::ProgramChange { program } => {
                            Some(TimelineEventKind::ProgramChange {
                                program: program.as_int() & 0x7F,
                            })
                        }
                        MidiMessage::Controller { controller, value } => {
                            let cc = controller.as_int() & 0x7F;
                            let val = value.as_int() & 0x7F;
                            match cc {
                                0 => Some(TimelineEventKind::BankSelectMsb { value: val }),
                                32 => Some(TimelineEventKind::BankSelectLsb { value: val }),
                                _ => Some(TimelineEventKind::ControlChange {
                                    controller: cc,
                                    value: val,
                                }),
                            }
                        }
                        MidiMessage::PitchBend { bend } => Some(TimelineEventKind::PitchBend {
                            value: bend.0.as_int() & 0x3FFF,
                        }),
                        _ => None,
                    };

                    if let Some(kind) = maybe_kind {
                        events.push(TimelineEvent {
                            tick: abs_tick,
                            track_index,
                            channel: ch,
                            seq,
                            kind,
                        });
                        seq += 1;
                    }
                }
                TrackEventKind::SysEx(_) | TrackEventKind::Escape(_) => {}
            }
        }

        let channels = (0_u8..16_u8)
            .filter(|&c| (channel_mask & (1_u16 << c)) != 0)
            .collect();
        let display_name = if track_name.is_empty() {
            format!("Track {}", track_index + 1)
        } else {
            track_name
        };

        tracks.push(TrackSummary {
            track_index,
            name: display_name,
            channels,
            note_count,
            is_muted: false,
            is_solo: false,
            sound_font_id,
        });
    }

    sort_events(&mut events);
    let required_programs = extract_required_programs(&events);
    let required_sound_fonts = collect_required_sound_fonts(&tracks);
    let tempo_map = TempoMap::from_points(ppqn, &tempo_points);
    let time_sig_map = TimeSigMap::from_points(ppqn, &time_sig_points);

    Ok(ParsedSequence {
        ppqn,
        duration_ticks,
        tempo_map,
        time_sig_map,
        events,
        tracks,
        required_programs,
        required_sound_fonts,
    })
}

pub fn build_from_score(score: &PlaybackScore) -> Result<ParsedSequence, MidistageError> {
    if score.ppqn == 0 {
        return Err(MidistageError::InvalidScore("ppqn must be > 0".to_owned()));
    }

    let mut events = Vec::new();
    let mut tracks = Vec::with_capacity(score.tracks.len());
    let mut duration_ticks = 0_u64;
    let mut seq = 0_usize;

    for (track_index, track) in score.tracks.iter().enumerate() {
        let default_ch = track.default_channel & 0x0F;
        let mut channel_mask = 1_u16 << default_ch;

        // Emit track's initial bank & program at tick 0 so State Chasing and synthesis pick it up.
        let bank_msb = ((track.default_bank >> 7) & 0x7F) as u8;
        let bank_lsb = (track.default_bank & 0x7F) as u8;
        events.push(TimelineEvent {
            tick: 0,
            track_index,
            channel: default_ch,
            seq,
            kind: TimelineEventKind::BankSelectMsb { value: bank_msb },
        });
        seq += 1;
        events.push(TimelineEvent {
            tick: 0,
            track_index,
            channel: default_ch,
            seq,
            kind: TimelineEventKind::BankSelectLsb { value: bank_lsb },
        });
        seq += 1;
        events.push(TimelineEvent {
            tick: 0,
            track_index,
            channel: default_ch,
            seq,
            kind: TimelineEventKind::ProgramChange {
                program: track.default_program & 0x7F,
            },
        });
        seq += 1;

        for ctrl in &track.controls {
            let ch = ctrl.channel.unwrap_or(default_ch) & 0x0F;
            channel_mask |= 1_u16 << ch;
            duration_ticks = duration_ticks.max(ctrl.tick);
            let kind = match ctrl.kind {
                ScoreControlKind::BankSelectMsb { value } => TimelineEventKind::BankSelectMsb {
                    value: value & 0x7F,
                },
                ScoreControlKind::BankSelectLsb { value } => TimelineEventKind::BankSelectLsb {
                    value: value & 0x7F,
                },
                ScoreControlKind::ProgramChange { program } => TimelineEventKind::ProgramChange {
                    program: program & 0x7F,
                },
                ScoreControlKind::ControlChange { controller, value } => {
                    TimelineEventKind::ControlChange {
                        controller: controller & 0x7F,
                        value: value & 0x7F,
                    }
                }
                ScoreControlKind::PitchBend { value } => TimelineEventKind::PitchBend {
                    value: value & 0x3FFF,
                },
            };
            events.push(TimelineEvent {
                tick: ctrl.tick,
                track_index,
                channel: ch,
                seq,
                kind,
            });
            seq += 1;
        }

        let mut note_count = 0_usize;
        for note in &track.notes {
            if note.velocity == 0 || note.duration_ticks == 0 {
                continue;
            }
            let ch = note.channel.unwrap_or(default_ch) & 0x0F;
            let pitch = note.pitch & 0x7F;
            let velocity = note.velocity & 0x7F;
            let end_tick = note.start_tick.saturating_add(note.duration_ticks);
            channel_mask |= 1_u16 << ch;
            duration_ticks = duration_ticks.max(end_tick);
            note_count += 1;

            events.push(TimelineEvent {
                tick: note.start_tick,
                track_index,
                channel: ch,
                seq,
                kind: TimelineEventKind::NoteOn {
                    pitch,
                    velocity,
                    note_id: note.note_id.clone(),
                    measure_id: note.measure_id.clone(),
                },
            });
            seq += 1;

            events.push(TimelineEvent {
                tick: end_tick,
                track_index,
                channel: ch,
                seq,
                kind: TimelineEventKind::NoteOff {
                    pitch,
                    note_id: note.note_id.clone(),
                },
            });
            seq += 1;
        }

        let channels = (0_u8..16_u8)
            .filter(|&c| (channel_mask & (1_u16 << c)) != 0)
            .collect();
        let display_name = if !track.name.is_empty() {
            track.name.clone()
        } else if !track.id.is_empty() {
            track.id.clone()
        } else {
            format!("Track {}", track_index + 1)
        };

        let effective_sf_id = track
            .sound_font_id
            .as_deref()
            .or(score.default_sound_font_id.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);

        tracks.push(TrackSummary {
            track_index,
            name: display_name,
            channels,
            note_count,
            is_muted: false,
            is_solo: false,
            sound_font_id: effective_sf_id,
        });
    }

    sort_events(&mut events);
    let required_programs = extract_required_programs(&events);
    let required_sound_fonts = collect_required_sound_fonts(&tracks);
    let tempo_map = TempoMap::from_points(score.ppqn, &score.tempo_events);
    let time_sig_map = TimeSigMap::from_points(score.ppqn, &score.time_signatures);

    Ok(ParsedSequence {
        ppqn: score.ppqn,
        duration_ticks,
        tempo_map,
        time_sig_map,
        events,
        tracks,
        required_programs,
        required_sound_fonts,
    })
}

fn collect_required_sound_fonts(tracks: &[TrackSummary]) -> Vec<String> {
    let mut set = BTreeSet::new();
    for track in tracks {
        if let Some(ref id) = track.sound_font_id {
            if !id.trim().is_empty() {
                set.insert(id.trim().to_owned());
            }
        }
    }
    set.into_iter().collect()
}

fn sort_events(events: &mut [TimelineEvent]) {
    events.sort_by_key(|ev| (ev.tick, ev.kind.sort_priority(), ev.track_index, ev.seq));
}

fn extract_required_programs(events: &[TimelineEvent]) -> Vec<RequiredProgram> {
    let mut bank_msb = [0_u8; MIDI_CHANNEL_COUNT];
    let mut bank_lsb = [0_u8; MIDI_CHANNEL_COUNT];
    let mut programs = [0_u8; MIDI_CHANNEL_COUNT];
    let mut ranges: BTreeMap<(u16, u8), (u8, u8)> = BTreeMap::new();

    for ev in events {
        let ch = usize::from(ev.channel & 0x0F);
        match ev.kind {
            TimelineEventKind::BankSelectMsb { value } => bank_msb[ch] = value,
            TimelineEventKind::BankSelectLsb { value } => bank_lsb[ch] = value,
            TimelineEventKind::ProgramChange { program } => programs[ch] = program,
            TimelineEventKind::NoteOn { pitch, .. } => {
                let bank = if ev.channel == DRUM_CHANNEL {
                    DRUM_BANK
                } else {
                    (u16::from(bank_msb[ch]) << 7) | u16::from(bank_lsb[ch])
                };
                let program = programs[ch];
                ranges
                    .entry((bank, program))
                    .and_modify(|(min_n, max_n)| {
                        if pitch < *min_n {
                            *min_n = pitch;
                        }
                        if pitch > *max_n {
                            *max_n = pitch;
                        }
                    })
                    .or_insert((pitch, pitch));
            }
            TimelineEventKind::ControlChange { .. }
            | TimelineEventKind::PitchBend { .. }
            | TimelineEventKind::NoteOff { .. } => {}
        }
    }

    ranges
        .into_iter()
        .map(|((bank, program), (min_note, max_note))| RequiredProgram {
            bank,
            program,
            min_note,
            max_note,
        })
        .collect()
}
