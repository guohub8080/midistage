use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum NativeError {
    #[error("midistage core error: {0}")]
    Core(#[from] midistage_core::MidistageError),

    #[error("native audio error: {0}")]
    Audio(String),

    #[error("native MIDI error: {0}")]
    Midi(String),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("audio engine thread disconnected")]
    ChannelClosed,
}

impl Serialize for NativeError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CapabilityAttempt {
    pub backend: String,
    pub is_ok: bool,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeAudioStatus {
    pub is_ready: bool,
    pub sample_rate: u32,
    pub device_name: Option<String>,
    pub attempts: Vec<CapabilityAttempt>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeMidiPortInfo {
    pub id: String,
    pub index: usize,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeMidiStatus {
    pub is_ready: bool,
    pub active_port_name: Option<String>,
    pub ports: Vec<NativeMidiPortInfo>,
    #[serde(default)]
    pub can_create_virtual_ports: bool,
    pub attempts: Vec<CapabilityAttempt>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeMidiInputMessage {
    pub status: u8,
    pub data1: u8,
    pub data2: u8,
    pub timestamp_micros: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeMidiOutputPacket {
    pub sample_offset: u32,
    pub status: u8,
    pub data1: u8,
    pub data2: u8,
}
