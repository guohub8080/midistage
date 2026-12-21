use std::path::PathBuf;
use std::sync::Mutex;

use midistage_core::{
    LoadSummary, PlaybackScore, PlayheadSnapshot, RegisteredSoundFontInfo, SampleZoneConfig,
    SlotMemoryStats,
};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use tauri::ipc::{InvokeBody, Request};
use tauri::plugin::{Builder, TauriPlugin};
use tauri::{Manager, Runtime, State};

use crate::error::{NativeAudioStatus, NativeError, NativeMidiPortInfo, NativeMidiStatus};
use crate::native_audio::NativeMidiStage;

const META_HEADER: &str = "x-midistage-meta";

pub struct PluginState {
    runtime: Mutex<Option<NativeMidiStage>>,
}

impl PluginState {
    fn new() -> Self {
        Self {
            runtime: Mutex::new(None),
        }
    }

    fn ensure_started(
        &self,
        preferred_device: Option<String>,
    ) -> Result<NativeAudioStatus, NativeError> {
        let mut guard = self
            .runtime
            .lock()
            .map_err(|_| NativeError::Audio("plugin state lock poisoned".to_owned()))?;
        if let Some(existing) = guard.as_ref() {
            return Ok(existing.audio_status());
        }
        let stage = NativeMidiStage::start(preferred_device)?;
        let status = stage.audio_status();
        *guard = Some(stage);
        Ok(status)
    }

    fn with_stage<T, F>(&self, f: F) -> Result<T, NativeError>
    where
        F: FnOnce(&NativeMidiStage) -> Result<T, NativeError>,
    {
        let guard = self
            .runtime
            .lock()
            .map_err(|_| NativeError::Audio("plugin state lock poisoned".to_owned()))?;
        let stage = guard.as_ref().ok_or_else(|| {
            NativeError::Audio("midistage audio not initialized; call init_audio first".to_owned())
        })?;
        f(stage)
    }
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Decodes RFC 3986 percent-encoded UTF-8 strings (produced by JS `encodeURIComponent`)
/// so arbitrary Unicode SoundFont IDs and sample configs travel safely in ASCII HTTP IPC headers.
fn percent_decode_utf8(input: &str) -> Result<String, NativeError> {
    let raw = input.as_bytes();
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'%' {
            if i + 2 >= raw.len() {
                return Err(NativeError::Audio(
                    "malformed percent-encoding in x-midistage-meta header".to_owned(),
                ));
            }
            let hi = hex_nibble(raw[i + 1]).ok_or_else(|| {
                NativeError::Audio("invalid hex escape in x-midistage-meta header".to_owned())
            })?;
            let lo = hex_nibble(raw[i + 2]).ok_or_else(|| {
                NativeError::Audio("invalid hex escape in x-midistage-meta header".to_owned())
            })?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(raw[i]);
            i += 1;
        }
    }
    String::from_utf8(out)
        .map_err(|err| NativeError::Audio(format!("invalid UTF-8 in x-midistage-meta: {err}")))
}

fn decode_header_meta<T: DeserializeOwned>(request: &Request<'_>) -> Result<T, NativeError> {
    let raw = request
        .headers()
        .get(META_HEADER)
        .ok_or_else(|| NativeError::Audio(format!("missing {META_HEADER} header for binary IPC")))?
        .to_str()
        .map_err(|err| NativeError::Audio(format!("invalid ASCII in {META_HEADER}: {err}")))?;
    let json = percent_decode_utf8(raw)?;
    serde_json::from_str(&json)
        .map_err(|err| NativeError::Audio(format!("invalid JSON in {META_HEADER}: {err}")))
}

fn decode_pcm_i16_le(bytes: &[u8]) -> Result<Vec<i16>, NativeError> {
    if bytes.len() % 2 != 0 {
        return Err(NativeError::Audio(format!(
            "raw PCM i16 payload must have even byte length, got {}",
            bytes.len()
        )));
    }
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for chunk in bytes.chunks_exact(2) {
        out.push(i16::from_le_bytes([chunk[0], chunk[1]]));
    }
    Ok(out)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct JsonBytesPayload {
    bytes: Vec<u8>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SlotMeta {
    bank: u16,
    program: u8,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct JsonSlotBytesPayload {
    bank: u16,
    program: u8,
    bytes: Vec<u8>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SampleSlotMeta {
    bank: u16,
    program: u8,
    #[serde(default)]
    config: Option<SampleZoneConfig>,
    #[serde(default)]
    should_replace_slot: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct JsonSampleWavSlotPayload {
    bank: u16,
    program: u8,
    bytes: Vec<u8>,
    #[serde(default)]
    config: Option<SampleZoneConfig>,
    #[serde(default)]
    should_replace_slot: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SamplePcmSlotMeta {
    bank: u16,
    program: u8,
    channels: u16,
    sample_rate: u32,
    #[serde(default)]
    config: Option<SampleZoneConfig>,
    #[serde(default)]
    should_replace_slot: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct JsonSamplePcmSlotPayload {
    bank: u16,
    program: u8,
    pcm_i16: Vec<i16>,
    channels: u16,
    sample_rate: u32,
    #[serde(default)]
    config: Option<SampleZoneConfig>,
    #[serde(default)]
    should_replace_slot: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NamedIdMeta {
    id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct JsonNamedBytesPayload {
    id: String,
    bytes: Vec<u8>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NamedSampleWavMeta {
    id: String,
    #[serde(default)]
    config: Option<SampleZoneConfig>,
    #[serde(default)]
    should_replace: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct JsonNamedSampleWavPayload {
    id: String,
    bytes: Vec<u8>,
    #[serde(default)]
    config: Option<SampleZoneConfig>,
    #[serde(default)]
    should_replace: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NamedSamplePcmMeta {
    id: String,
    channels: u16,
    sample_rate: u32,
    #[serde(default)]
    config: Option<SampleZoneConfig>,
    #[serde(default)]
    should_replace: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct JsonNamedSamplePcmPayload {
    id: String,
    pcm_i16: Vec<i16>,
    channels: u16,
    sample_rate: u32,
    #[serde(default)]
    config: Option<SampleZoneConfig>,
    #[serde(default)]
    should_replace: Option<bool>,
}

fn extract_raw_or_json_bytes(request: &Request<'_>) -> Result<Vec<u8>, NativeError> {
    match request.body() {
        InvokeBody::Raw(bytes) => Ok(bytes.clone()),
        InvokeBody::Json(value) => {
            let parsed: JsonBytesPayload = serde_json::from_value(value.clone())
                .map_err(|err| NativeError::Audio(format!("invalid JSON bytes payload: {err}")))?;
            Ok(parsed.bytes)
        }
    }
}

#[tauri::command]
fn init_audio(
    state: State<'_, PluginState>,
    preferred_device: Option<String>,
) -> Result<NativeAudioStatus, NativeError> {
    state.ensure_started(preferred_device)
}

#[tauri::command]
fn switch_output_device(
    state: State<'_, PluginState>,
    device_name: Option<String>,
) -> Result<NativeAudioStatus, NativeError> {
    state.with_stage(|stage| stage.switch_output_device(device_name))
}

#[tauri::command]
fn init_midi(state: State<'_, PluginState>) -> Result<NativeMidiStatus, NativeError> {
    let _ = state.ensure_started(None)?;
    state.with_stage(|stage| Ok(stage.midi_status()))
}

#[tauri::command]
fn list_midi_ports(state: State<'_, PluginState>) -> Result<Vec<NativeMidiPortInfo>, NativeError> {
    state.with_stage(|stage| stage.list_midi_ports())
}

#[tauri::command]
fn select_midi_port(
    state: State<'_, PluginState>,
    port_index: Option<usize>,
) -> Result<Option<String>, NativeError> {
    state.with_stage(|stage| stage.select_midi_port(port_index))
}

#[tauri::command]
fn load_midi(
    state: State<'_, PluginState>,
    request: Request<'_>,
) -> Result<LoadSummary, NativeError> {
    let bytes = extract_raw_or_json_bytes(&request)?;
    state.with_stage(|stage| stage.load_midi(bytes))
}

#[tauri::command]
fn load_score(
    state: State<'_, PluginState>,
    score: PlaybackScore,
) -> Result<LoadSummary, NativeError> {
    state.with_stage(|stage| stage.load_score(score))
}

#[tauri::command]
fn load_soundfont_bytes(
    state: State<'_, PluginState>,
    request: Request<'_>,
) -> Result<usize, NativeError> {
    let bytes = extract_raw_or_json_bytes(&request)?;
    state.with_stage(|stage| stage.load_soundfont_bytes(bytes))
}

#[tauri::command]
fn load_soundfont_file(
    state: State<'_, PluginState>,
    file_path: String,
) -> Result<usize, NativeError> {
    let path = PathBuf::from(file_path);
    state.with_stage(|stage| stage.load_soundfont_file(&path))
}

#[tauri::command]
fn clear_soundfont(state: State<'_, PluginState>) -> Result<(), NativeError> {
    state.with_stage(|stage| stage.clear_soundfont())
}

#[tauri::command]
fn load_soundfont_slot(
    state: State<'_, PluginState>,
    request: Request<'_>,
) -> Result<(), NativeError> {
    let (bank, program, bytes) = match request.body() {
        InvokeBody::Raw(raw) => {
            let meta: SlotMeta = decode_header_meta(&request)?;
            (meta.bank, meta.program, raw.clone())
        }
        InvokeBody::Json(value) => {
            let parsed: JsonSlotBytesPayload =
                serde_json::from_value(value.clone()).map_err(|err| {
                    NativeError::Audio(format!("invalid load_soundfont_slot JSON: {err}"))
                })?;
            (parsed.bank, parsed.program, parsed.bytes)
        }
    };
    state.with_stage(|stage| stage.load_soundfont_slot(bank, program, bytes))
}

#[tauri::command]
fn unload_soundfont_slot(
    state: State<'_, PluginState>,
    bank: u16,
    program: u8,
) -> Result<(), NativeError> {
    state.with_stage(|stage| stage.unload_soundfont_slot(bank, program))
}

#[tauri::command]
fn load_sample_wav_slot(
    state: State<'_, PluginState>,
    request: Request<'_>,
) -> Result<(), NativeError> {
    let (bank, program, bytes, config, should_replace_slot) = match request.body() {
        InvokeBody::Raw(raw) => {
            let meta: SampleSlotMeta = decode_header_meta(&request)?;
            (
                meta.bank,
                meta.program,
                raw.clone(),
                meta.config,
                meta.should_replace_slot,
            )
        }
        InvokeBody::Json(value) => {
            let parsed: JsonSampleWavSlotPayload = serde_json::from_value(value.clone())
                .map_err(|err| {
                    NativeError::Audio(format!("invalid load_sample_wav_slot JSON: {err}"))
                })?;
            (
                parsed.bank,
                parsed.program,
                parsed.bytes,
                parsed.config,
                parsed.should_replace_slot,
            )
        }
    };
    state.with_stage(|stage| {
        stage.load_sample_wav_slot(
            bank,
            program,
            bytes,
            config.unwrap_or_default(),
            should_replace_slot.unwrap_or(true),
        )
    })
}

#[tauri::command]
fn load_sample_wav_file(
    state: State<'_, PluginState>,
    bank: u16,
    program: u8,
    file_path: String,
    config: Option<SampleZoneConfig>,
    should_replace_slot: Option<bool>,
) -> Result<(), NativeError> {
    let path = PathBuf::from(file_path);
    state.with_stage(|stage| {
        stage.load_sample_wav_file(
            bank,
            program,
            &path,
            config.unwrap_or_default(),
            should_replace_slot.unwrap_or(true),
        )
    })
}

#[tauri::command]
fn load_sample_pcm_slot(
    state: State<'_, PluginState>,
    request: Request<'_>,
) -> Result<(), NativeError> {
    let (bank, program, pcm_i16, channels, sample_rate, config, should_replace_slot) =
        match request.body() {
            InvokeBody::Raw(raw) => {
                let meta: SamplePcmSlotMeta = decode_header_meta(&request)?;
                let pcm = decode_pcm_i16_le(raw)?;
                (
                    meta.bank,
                    meta.program,
                    pcm,
                    meta.channels,
                    meta.sample_rate,
                    meta.config,
                    meta.should_replace_slot,
                )
            }
            InvokeBody::Json(value) => {
                let parsed: JsonSamplePcmSlotPayload = serde_json::from_value(value.clone())
                    .map_err(|err| {
                        NativeError::Audio(format!("invalid load_sample_pcm_slot JSON: {err}"))
                    })?;
                (
                    parsed.bank,
                    parsed.program,
                    parsed.pcm_i16,
                    parsed.channels,
                    parsed.sample_rate,
                    parsed.config,
                    parsed.should_replace_slot,
                )
            }
        };
    state.with_stage(|stage| {
        stage.load_sample_pcm_slot(
            bank,
            program,
            pcm_i16,
            channels,
            sample_rate,
            config.unwrap_or_default(),
            should_replace_slot.unwrap_or(true),
        )
    })
}

#[tauri::command]
fn unload_sample_slot(
    state: State<'_, PluginState>,
    bank: u16,
    program: u8,
) -> Result<(), NativeError> {
    state.with_stage(|stage| stage.unload_sample_slot(bank, program))
}

#[tauri::command]
fn set_slot_budget(
    state: State<'_, PluginState>,
    max_slot_count: usize,
    max_slot_bytes: usize,
) -> Result<(), NativeError> {
    state.with_stage(|stage| stage.set_slot_budget(max_slot_count, max_slot_bytes))
}

#[tauri::command]
fn get_slot_stats(state: State<'_, PluginState>) -> Result<SlotMemoryStats, NativeError> {
    state.with_stage(|stage| stage.slot_memory_stats())
}

#[tauri::command]
fn register_soundfont_bytes(
    state: State<'_, PluginState>,
    request: Request<'_>,
) -> Result<RegisteredSoundFontInfo, NativeError> {
    let (id, bytes) = match request.body() {
        InvokeBody::Raw(raw) => {
            let meta: NamedIdMeta = decode_header_meta(&request)?;
            (meta.id, raw.clone())
        }
        InvokeBody::Json(value) => {
            let parsed: JsonNamedBytesPayload =
                serde_json::from_value(value.clone()).map_err(|err| {
                    NativeError::Audio(format!("invalid register_soundfont_bytes JSON: {err}"))
                })?;
            (parsed.id, parsed.bytes)
        }
    };
    state.with_stage(|stage| stage.register_soundfont_bytes(id, bytes))
}

#[tauri::command]
fn register_soundfont_file(
    state: State<'_, PluginState>,
    id: String,
    file_path: String,
) -> Result<RegisteredSoundFontInfo, NativeError> {
    let path = PathBuf::from(file_path);
    state.with_stage(|stage| stage.register_soundfont_file(id, &path))
}

#[tauri::command]
fn register_sample_wav(
    state: State<'_, PluginState>,
    request: Request<'_>,
) -> Result<RegisteredSoundFontInfo, NativeError> {
    let (id, bytes, config, should_replace) = match request.body() {
        InvokeBody::Raw(raw) => {
            let meta: NamedSampleWavMeta = decode_header_meta(&request)?;
            (meta.id, raw.clone(), meta.config, meta.should_replace)
        }
        InvokeBody::Json(value) => {
            let parsed: JsonNamedSampleWavPayload = serde_json::from_value(value.clone())
                .map_err(|err| {
                    NativeError::Audio(format!("invalid register_sample_wav JSON: {err}"))
                })?;
            (parsed.id, parsed.bytes, parsed.config, parsed.should_replace)
        }
    };
    state.with_stage(|stage| {
        stage.register_sample_wav(
            id,
            bytes,
            config.unwrap_or_default(),
            should_replace.unwrap_or(true),
        )
    })
}

#[tauri::command]
fn register_sample_pcm(
    state: State<'_, PluginState>,
    request: Request<'_>,
) -> Result<RegisteredSoundFontInfo, NativeError> {
    let (id, pcm_i16, channels, sample_rate, config, should_replace) = match request.body() {
        InvokeBody::Raw(raw) => {
            let meta: NamedSamplePcmMeta = decode_header_meta(&request)?;
            let pcm = decode_pcm_i16_le(raw)?;
            (
                meta.id,
                pcm,
                meta.channels,
                meta.sample_rate,
                meta.config,
                meta.should_replace,
            )
        }
        InvokeBody::Json(value) => {
            let parsed: JsonNamedSamplePcmPayload = serde_json::from_value(value.clone())
                .map_err(|err| {
                    NativeError::Audio(format!("invalid register_sample_pcm JSON: {err}"))
                })?;
            (
                parsed.id,
                parsed.pcm_i16,
                parsed.channels,
                parsed.sample_rate,
                parsed.config,
                parsed.should_replace,
            )
        }
    };
    state.with_stage(|stage| {
        stage.register_sample_pcm(
            id,
            pcm_i16,
            channels,
            sample_rate,
            config.unwrap_or_default(),
            should_replace.unwrap_or(true),
        )
    })
}

#[tauri::command]
fn has_soundfont(state: State<'_, PluginState>, id: String) -> Result<bool, NativeError> {
    state.with_stage(|stage| stage.has_soundfont(id))
}

#[tauri::command]
fn unregister_soundfont(state: State<'_, PluginState>, id: String) -> Result<(), NativeError> {
    state.with_stage(|stage| stage.unregister_soundfont(id))
}

#[tauri::command]
fn list_soundfonts(
    state: State<'_, PluginState>,
) -> Result<Vec<RegisteredSoundFontInfo>, NativeError> {
    state.with_stage(|stage| stage.list_soundfonts())
}

#[tauri::command]
fn play(state: State<'_, PluginState>) -> Result<(), NativeError> {
    state.with_stage(|stage| stage.play())
}

#[tauri::command]
fn pause(state: State<'_, PluginState>) -> Result<(), NativeError> {
    state.with_stage(|stage| stage.pause())
}

#[tauri::command]
fn stop(state: State<'_, PluginState>) -> Result<(), NativeError> {
    state.with_stage(|stage| stage.stop())
}

#[tauri::command]
fn seek_tick(state: State<'_, PluginState>, tick: u64) -> Result<(), NativeError> {
    state.with_stage(|stage| stage.seek_tick(tick))
}

#[tauri::command]
fn seek_seconds(state: State<'_, PluginState>, seconds: f64) -> Result<(), NativeError> {
    state.with_stage(|stage| stage.seek_seconds(seconds))
}

#[tauri::command]
fn seek_bar_beat(state: State<'_, PluginState>, bar: u32, beat: u32) -> Result<(), NativeError> {
    state.with_stage(|stage| stage.seek_bar_beat(bar, beat))
}

#[tauri::command]
fn set_speed_ratio(state: State<'_, PluginState>, ratio: f64) -> Result<(), NativeError> {
    state.with_stage(|stage| stage.set_speed_ratio(ratio))
}

#[tauri::command]
fn set_transpose(state: State<'_, PluginState>, semitones: i8) -> Result<(), NativeError> {
    state.with_stage(|stage| stage.set_transpose(semitones))
}

#[tauri::command]
fn set_loop_range(
    state: State<'_, PluginState>,
    start_tick: Option<u64>,
    end_tick: Option<u64>,
) -> Result<(), NativeError> {
    let range = match (start_tick, end_tick) {
        (Some(s), Some(e)) => Some((s, e)),
        _ => None,
    };
    state.with_stage(|stage| stage.set_loop_range(range))
}

#[tauri::command]
fn set_track_mute(
    state: State<'_, PluginState>,
    track_index: usize,
    is_muted: bool,
) -> Result<(), NativeError> {
    state.with_stage(|stage| stage.set_track_mute(track_index, is_muted))
}

#[tauri::command]
fn set_track_solo(
    state: State<'_, PluginState>,
    track_index: usize,
    is_solo: bool,
) -> Result<(), NativeError> {
    state.with_stage(|stage| stage.set_track_solo(track_index, is_solo))
}

#[tauri::command]
fn set_metronome(
    state: State<'_, PluginState>,
    is_enabled: bool,
    volume: f32,
) -> Result<(), NativeError> {
    state.with_stage(|stage| stage.set_metronome(is_enabled, volume))
}

#[tauri::command]
fn get_playhead(state: State<'_, PluginState>) -> Result<PlayheadSnapshot, NativeError> {
    state.with_stage(|stage| Ok(stage.playhead_snapshot()))
}

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("midistage")
        .invoke_handler(tauri::generate_handler![
            init_audio,
            switch_output_device,
            init_midi,
            list_midi_ports,
            select_midi_port,
            load_midi,
            load_score,
            load_soundfont_bytes,
            load_soundfont_file,
            clear_soundfont,
            load_soundfont_slot,
            unload_soundfont_slot,
            load_sample_wav_slot,
            load_sample_wav_file,
            load_sample_pcm_slot,
            unload_sample_slot,
            set_slot_budget,
            get_slot_stats,
            register_soundfont_bytes,
            register_soundfont_file,
            register_sample_wav,
            register_sample_pcm,
            has_soundfont,
            unregister_soundfont,
            list_soundfonts,
            play,
            pause,
            stop,
            seek_tick,
            seek_seconds,
            seek_bar_beat,
            set_speed_ratio,
            set_transpose,
            set_loop_range,
            set_track_mute,
            set_track_solo,
            set_metronome,
            get_playhead,
        ])
        .setup(|app, _api| {
            app.manage(PluginState::new());
            Ok(())
        })
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_decodes_unicode_soundfont_meta_header_cleanly() {
        let encoded = "%7B%22id%22%3A%22%E5%9B%BD%E4%B9%90%2F%E5%8F%A4%E7%AD%9D%22%7D";
        let decoded = percent_decode_utf8(encoded).expect("valid percent encoding");
        let meta: NamedIdMeta = serde_json::from_str(&decoded).expect("valid JSON");
        assert_eq!(meta.id, "国乐/古筝");
    }

    #[test]
    fn decodes_little_endian_pcm_i16_bytes_and_rejects_odd_length() {
        let samples = [0_i16, 12345, -32768, 32767];
        let mut raw = Vec::new();
        for s in samples {
            raw.extend_from_slice(&s.to_le_bytes());
        }
        let decoded = decode_pcm_i16_le(&raw).expect("valid i16 LE stream");
        assert_eq!(decoded, samples);
        assert!(decode_pcm_i16_le(&[0, 1, 2]).is_err());
    }
}
