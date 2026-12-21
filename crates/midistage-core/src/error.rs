use thiserror::Error;

#[derive(Debug, Error)]
pub enum MidistageError {
    #[error("invalid sample rate: {0} (must be between 8000 and 384000 Hz)")]
    InvalidSampleRate(u32),

    #[error("empty input buffer")]
    EmptyInput,

    #[error("invalid standard MIDI file: {0}")]
    InvalidMidi(String),

    #[error("SMPTE timecode MIDI timing is not supported; use metrical PPQN timing")]
    UnsupportedTimecode,

    #[error("invalid PlaybackScore: {0}")]
    InvalidScore(String),

    #[error("invalid SoundFont (.sf2) data: {0}")]
    InvalidSoundFont(String),

    #[error("invalid audio sample data: {0}")]
    InvalidSample(String),

    #[error("invalid algorithmic synth patch: {0}")]
    InvalidSynthPatch(String),

    #[error("invalid loop range: start_tick ({start_tick}) must be strictly less than end_tick ({end_tick})")]
    InvalidLoopRange { start_tick: u64, end_tick: u64 },

    #[error("invalid speed ratio: {0} (must be finite and between 0.1 and 4.0)")]
    InvalidSpeedRatio(f64),

    #[error("invalid transpose semitones: {0} (must be between -48 and 48)")]
    InvalidTranspose(i8),

    #[error("synthesizer initialization failed: {0}")]
    SynthInit(String),
}
