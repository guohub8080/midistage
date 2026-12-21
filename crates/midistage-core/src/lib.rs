pub mod algosynth;
pub mod builtin_synths;
pub mod chasing;
pub mod engine;
pub mod error;
pub mod meter;
pub mod midi_parser;
pub mod model;
pub mod registry;
pub mod sampler;
pub mod sf3;
pub mod synth;
pub mod tempo;

pub use algosynth::{
    AdsrConfig, AlgoSynthInstrument, FilterKind, FmAlgorithm, FmOperatorConfig, SynthEngineConfig,
    SynthPatch, WaveShape,
};
pub use builtin_synths::{
    builtin_synth_presets, is_builtin_synth_id, resolve_builtin_synth_patch, BuiltinSynthSpec,
};

pub use chasing::{ChannelState, MidiStateChaser};
pub use engine::MidiStageEngine;
pub use error::MidistageError;
pub use meter::TimeSigMap;
pub use midi_parser::{build_from_score, parse_smf, ParsedSequence};
pub use model::{
    BarBeatPosition, LoadSummary, LoadedSlotKey, MetronomeAccent, MetronomeBeat, PlaybackScore,
    PlayheadSnapshot, RawMidiPacket, RequiredProgram, ScoreControlEvent, ScoreControlKind,
    ScoreNote, ScoreTrack, SlotMemoryStats, TempoCurveKind, TempoPoint, TimeSignaturePoint,
    TimelineEvent, TimelineEventKind, TrackSummary, DRUM_BANK, DRUM_CHANNEL, MIDI_CHANNEL_COUNT,
};
pub use registry::{
    parse_soundfont_tag, RegisteredInstrument, RegisteredSoundFontInfo, SharedSoundFontRegistry,
};
pub use sampler::{
    parse_wav_pcm, DecodedWav, SampleLoopMode, SampleZone, SampleZoneConfig, SamplerInstrument,
};
pub use sf3::{is_sf3_bytes, load_soundfont_any, sf3_to_sf2_bytes, SF3_VORBIS_FLAG};
pub use synth::{FallbackSynth, SlottedSynthRouter, SynthBackend};
pub use tempo::TempoMap;
