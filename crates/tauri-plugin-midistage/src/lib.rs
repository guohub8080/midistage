pub mod error;
pub mod native_audio;
pub mod native_midi;

#[cfg(feature = "tauri-plugin")]
pub mod plugin;

pub use error::{
    CapabilityAttempt, NativeAudioStatus, NativeError, NativeMidiInputMessage,
    NativeMidiOutputPacket, NativeMidiPortInfo, NativeMidiStatus,
};
pub use midistage_winmm::WinmmDriverStatus;
pub use native_audio::{NativeMidiStage, VirtualMidiCreated};
pub use native_midi::{NativeMidiInputRouter, NativeMidiRouter};

#[cfg(feature = "tauri-plugin")]
pub use plugin::{init, MidiStageExt, PluginState};
