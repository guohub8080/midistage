use thiserror::Error;

#[derive(Debug, Error)]
pub enum SplitError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("invalid SoundFont RIFF container: {0}")]
    InvalidRiff(String),

    #[error("missing required SoundFont chunk: {0}")]
    MissingChunk(&'static str),

    #[error("corrupt SoundFont table `{table}`: {detail}")]
    CorruptTable { table: &'static str, detail: String },

    #[error("index overflow while building sliced SoundFont: {0}")]
    IndexOverflow(&'static str),

    #[error("Ogg Vorbis SF3 encoding failed: {0}")]
    VorbisEncode(String),
}
