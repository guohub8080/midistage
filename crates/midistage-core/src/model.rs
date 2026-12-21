use serde::{Deserialize, Serialize};

pub const DRUM_CHANNEL: u8 = 9;
pub const DRUM_BANK: u16 = 128;
pub const MIDI_CHANNEL_COUNT: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TempoCurveKind {
    #[default]
    Step,
    LinearBpm,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TempoPoint {
    pub tick: u64,
    pub bpm: f64,
    #[serde(default)]
    pub curve: TempoCurveKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimeSignaturePoint {
    pub tick: u64,
    pub numerator: u8,
    pub denominator: u16,
    #[serde(default)]
    pub custom_bar_ticks: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScoreNote {
    pub start_tick: u64,
    pub duration_ticks: u64,
    pub pitch: u8,
    pub velocity: u8,
    #[serde(default)]
    pub channel: Option<u8>,
    #[serde(default)]
    pub note_id: Option<String>,
    #[serde(default)]
    pub measure_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ScoreControlKind {
    BankSelectMsb { value: u8 },
    BankSelectLsb { value: u8 },
    ProgramChange { program: u8 },
    ControlChange { controller: u8, value: u8 },
    PitchBend { value: u16 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScoreControlEvent {
    pub tick: u64,
    #[serde(default)]
    pub channel: Option<u8>,
    pub kind: ScoreControlKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScoreTrack {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub default_channel: u8,
    #[serde(default)]
    pub default_bank: u16,
    #[serde(default)]
    pub default_program: u8,
    #[serde(default)]
    pub sound_font_id: Option<String>,
    #[serde(default)]
    pub notes: Vec<ScoreNote>,
    #[serde(default)]
    pub controls: Vec<ScoreControlEvent>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackScore {
    pub ppqn: u32,
    #[serde(default)]
    pub default_sound_font_id: Option<String>,
    #[serde(default)]
    pub time_signatures: Vec<TimeSignaturePoint>,
    #[serde(default)]
    pub tempo_events: Vec<TempoPoint>,
    #[serde(default)]
    pub tracks: Vec<ScoreTrack>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequiredProgram {
    pub bank: u16,
    pub program: u8,
    pub min_note: u8,
    pub max_note: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackSummary {
    pub track_index: usize,
    pub name: String,
    pub channels: Vec<u8>,
    pub note_count: usize,
    pub is_muted: bool,
    pub is_solo: bool,
    #[serde(default)]
    pub sound_font_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadSummary {
    pub ppqn: u32,
    pub duration_ticks: u64,
    pub duration_seconds: f64,
    pub tracks: Vec<TrackSummary>,
    pub required_programs: Vec<RequiredProgram>,
    #[serde(default)]
    pub required_sound_fonts: Vec<String>,
    #[serde(default)]
    pub missing_sound_fonts: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BarBeatPosition {
    pub bar: u32,
    pub beat: u32,
    pub tick_in_beat: u64,
    pub beat_ticks: u64,
    pub numerator: u8,
    pub denominator: u16,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayheadSnapshot {
    pub is_playing: bool,
    pub seconds: f64,
    pub tick: u64,
    pub bar: u32,
    pub beat: u32,
    pub beat_fraction: f64,
    pub numerator: u8,
    pub denominator: u16,
    pub duration_ticks: u64,
    pub duration_seconds: f64,
    pub speed_ratio: f64,
    pub transpose: i8,
    pub is_loop_enabled: bool,
    pub loop_start_tick: u64,
    pub loop_end_tick: u64,
    pub active_note_ids: Vec<String>,
    pub active_measure_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RawMidiPacket {
    pub sample_offset: u32,
    pub status: u8,
    pub data1: u8,
    pub data2: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TimelineEventKind {
    BankSelectMsb { value: u8 },
    BankSelectLsb { value: u8 },
    ProgramChange { program: u8 },
    ControlChange { controller: u8, value: u8 },
    PitchBend { value: u16 },
    NoteOff { pitch: u8, note_id: Option<String> },
    NoteOn {
        pitch: u8,
        velocity: u8,
        note_id: Option<String>,
        measure_id: Option<String>,
    },
}

impl TimelineEventKind {
    pub fn sort_priority(&self) -> u8 {
        match self {
            Self::BankSelectMsb { .. } => 0,
            Self::BankSelectLsb { .. } => 1,
            Self::ProgramChange { .. } => 2,
            Self::ControlChange { .. } | Self::PitchBend { .. } => 3,
            Self::NoteOff { .. } => 4,
            Self::NoteOn { .. } => 5,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelineEvent {
    pub tick: u64,
    pub track_index: usize,
    pub channel: u8,
    pub seq: usize,
    pub kind: TimelineEventKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadedSlotKey {
    pub bank: u16,
    pub program: u8,
    pub kind: String,
    pub approx_bytes: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SlotMemoryStats {
    pub sf2_slot_count: usize,
    pub sample_slot_count: usize,
    pub approx_bytes: usize,
    pub max_slot_count: usize,
    pub max_slot_bytes: usize,
    pub evicted_count: u64,
    pub loaded_slots: Vec<LoadedSlotKey>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetronomeAccent {
    Downbeat,
    SubAccent,
    Beat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MetronomeBeat {
    pub tick: u64,
    pub accent: MetronomeAccent,
}
