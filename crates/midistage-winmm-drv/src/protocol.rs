#[cfg(not(midistage_winmm_dll_only))]
use serde::{Deserialize, Serialize};

/// Default custom display name shown in external Windows DAWs (Cubase / Ableton / FL Studio / Reaper).
pub const DEFAULT_PORT_NAME: &str = "MidiStage";

/// Default Windows Named Pipe prefix used between `midistage_winmm.dll` and the host app (`museason`).
pub const DEFAULT_PIPE_PREFIX: &str = "midistage-winmm";

/// WinMM `MAXPNAMELEN` is 32 UTF-16 code units (31 characters + NUL terminator).
pub const WINMM_MAX_NAME_UNITS: usize = 31;

/// Default filename of the compiled user-mode WinMM driver DLL.
pub const DEFAULT_DLL_FILENAME: &str = "midistage_winmm.dll";

/// Compact 4-byte real-time MIDI wire packet transferred over Windows Named Pipes (`npfs.sys`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WinmmWirePacket {
    pub status: u8,
    pub data1: u8,
    pub data2: u8,
    pub flags: u8,
}

impl WinmmWirePacket {
    pub const SIZE: usize = 4;

    pub fn from_channel_voice(status: u8, data1: u8, data2: u8) -> Option<Self> {
        if !(0x80..0xF0).contains(&status) {
            return None;
        }
        let cmd = status & 0xF0;
        let d1 = data1 & 0x7F;
        let d2 = if cmd == 0xC0 || cmd == 0xD0 {
            0
        } else {
            data2 & 0x7F
        };
        Some(Self {
            status,
            data1: d1,
            data2: d2,
            flags: 0,
        })
    }

    pub fn from_winmm_short_msg(dw_msg: u32) -> Option<Self> {
        let status = (dw_msg & 0xFF) as u8;
        let data1 = ((dw_msg >> 8) & 0xFF) as u8;
        let data2 = ((dw_msg >> 16) & 0xFF) as u8;
        Self::from_channel_voice(status, data1, data2)
    }

    pub fn to_winmm_short_msg(self) -> u32 {
        u32::from(self.status) | (u32::from(self.data1) << 8) | (u32::from(self.data2) << 16)
    }

    pub fn to_bytes(self) -> [u8; Self::SIZE] {
        [self.status, self.data1, self.data2, self.flags]
    }

    pub fn from_bytes(bytes: [u8; Self::SIZE]) -> Option<Self> {
        Self::from_channel_voice(bytes[0], bytes[1], bytes[2])
    }
}

/// Diagnostic status of the pure-Rust Windows user-mode WinMM virtual MIDI driver (`Drivers32`).
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(midistage_winmm_dll_only), derive(Serialize, Deserialize))]
#[cfg_attr(not(midistage_winmm_dll_only), serde(rename_all = "camelCase"))]
pub struct WinmmDriverStatus {
    pub is_supported_os: bool,
    pub has_embedded_dll: bool,
    pub is_registered: bool,
    pub registry_slot: Option<String>,
    pub dll_path: Option<String>,
    pub port_name: String,
}

/// Sanitizes a custom MIDI virtual port display name to fit WinMM's `MAXPNAMELEN` (31 UTF-16 code units + NUL).
pub fn sanitize_winmm_port_name(raw: Option<&str>) -> Result<String, String> {
    let candidate = match raw {
        Some(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                DEFAULT_PORT_NAME
            } else {
                trimmed
            }
        }
        None => DEFAULT_PORT_NAME,
    };

    if candidate.bytes().any(|b| b == 0) {
        return Err("WinMM virtual port name must not contain NUL bytes".to_owned());
    }

    let mut out = String::new();
    let mut utf16_units = 0_usize;
    for ch in candidate.chars() {
        let ch_units = ch.len_utf16();
        if utf16_units + ch_units > WINMM_MAX_NAME_UNITS {
            break;
        }
        out.push(ch);
        utf16_units += ch_units;
    }

    if out.is_empty() {
        Ok(DEFAULT_PORT_NAME.to_owned())
    } else {
        Ok(out)
    }
}

/// Pipe path carrying MIDI from external DAWs (`modMessage`) into the host app (`museason` MIDI IN).
pub fn inbound_pipe_name(pipe_prefix: &str) -> String {
    let clean = pipe_prefix.trim();
    let prefix = if clean.is_empty() {
        DEFAULT_PIPE_PREFIX
    } else {
        clean
    };
    format!(r"\\.\pipe\{prefix}-in")
}

/// Pipe path carrying MIDI from the host app (`museason` MIDI OUT) out to external DAWs (`midMessage`).
pub fn outbound_pipe_name(pipe_prefix: &str) -> String {
    let clean = pipe_prefix.trim();
    let prefix = if clean.is_empty() {
        DEFAULT_PIPE_PREFIX
    } else {
        clean
    };
    format!(r"\\.\pipe\{prefix}-out")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_winmm_short_msg_and_filters_system_realtime() {
        let note_on = WinmmWirePacket::from_winmm_short_msg(0x0064_3C90).expect("valid note on");
        assert_eq!(note_on.status, 0x90);
        assert_eq!(note_on.data1, 60);
        assert_eq!(note_on.data2, 100);
        assert_eq!(note_on.to_winmm_short_msg(), 0x0064_3C90);
        assert_eq!(WinmmWirePacket::from_bytes(note_on.to_bytes()), Some(note_on));

        let prog = WinmmWirePacket::from_winmm_short_msg(0x007F_28C1).expect("program change");
        assert_eq!(prog.status, 0xC1);
        assert_eq!(prog.data1, 40);
        assert_eq!(prog.data2, 0);

        assert!(WinmmWirePacket::from_winmm_short_msg(0x0000_00F8).is_none());
    }

    #[test]
    fn sanitizes_winmm_port_name_to_31_utf16_units() {
        assert_eq!(sanitize_winmm_port_name(None).expect("default"), "MidiStage");
        assert_eq!(
            sanitize_winmm_port_name(Some("  museason  ")).expect("trimmed"),
            "museason"
        );
        assert_eq!(
            sanitize_winmm_port_name(Some("我的虚拟钢琴 museason")).expect("unicode"),
            "我的虚拟钢琴 museason"
        );
        let long = "A".repeat(60);
        let truncated = sanitize_winmm_port_name(Some(&long)).expect("truncated");
        assert_eq!(truncated.encode_utf16().count(), 31);
        assert!(sanitize_winmm_port_name(Some("bad\0name")).is_err());
    }
}
