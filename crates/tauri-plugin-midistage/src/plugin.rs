use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;

use midistage_core::{
    LoadSummary, PlaybackScore, PlayheadSnapshot, RegisteredSoundFontInfo, SampleZoneConfig,
    SlotMemoryStats,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tauri::ipc::{InvokeBody, Request};
use tauri::path::BaseDirectory;
use tauri::plugin::{Builder, TauriPlugin};
use tauri::{AppHandle, Emitter, Manager, Runtime, State};

use crate::error::{
    NativeAudioStatus, NativeError, NativeMidiInputMessage, NativeMidiOutputPacket,
    NativeMidiPortInfo, NativeMidiStatus,
};
use crate::native_audio::NativeMidiStage;
use midistage_winmm::WinmmDriverStatus;

const META_HEADER: &str = "x-midistage-meta";

/// Public Rust state handle managed by `tauri-plugin-midistage`.
///
/// Host apps (such as `museason`) can access the exact same `NativeMidiStage` instance and shared
/// `expub-soundfont` registry directly from Rust via `use tauri_plugin_midistage::MidiStageExt; app.midistage()`.
pub struct PluginState {
    runtime: Mutex<Option<NativeMidiStage>>,
}

impl PluginState {
    fn new() -> Self {
        Self {
            runtime: Mutex::new(None),
        }
    }

    pub fn ensure_started(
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

    pub fn with_stage<T, F>(&self, f: F) -> Result<T, NativeError>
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

    pub fn winmm_driver_status(&self) -> WinmmDriverStatus {
        midistage_winmm::query_driver_status()
    }

    /// Extracts the embedded pure-Rust `midistage_winmm.dll` from the host binary and registers it
    /// in Windows `HKLM\...\Drivers32` (single native UAC prompt if not already admin).
    pub fn install_winmm_driver(
        &self,
        port_name: Option<&str>,
    ) -> Result<WinmmDriverStatus, NativeError> {
        midistage_winmm::install_embedded_driver(port_name).map_err(NativeError::Midi)
    }

    /// Unregisters `midistage_winmm.dll` from Windows `HKLM\...\Drivers32` and cleans up the file.
    pub fn uninstall_winmm_driver(&self) -> Result<WinmmDriverStatus, NativeError> {
        midistage_winmm::uninstall_embedded_driver().map_err(NativeError::Midi)
    }
}

/// Extension trait exposing `app.midistage()` to host Tauri 2 Rust code (`src-tauri/src/lib.rs`).
pub trait MidiStageExt<R: Runtime> {
    fn midistage(&self) -> State<'_, PluginState>;
}

impl<R: Runtime, T: Manager<R>> MidiStageExt<R> for T {
    fn midistage(&self) -> State<'_, PluginState> {
        self.state::<PluginState>()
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

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct JsonNamedSynthPayload {
    id: String,
    patch: serde_json::Value,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum NativeAssetBaseDir {
    Resource,
    AppData,
    AppLocalData,
    AppCache,
    Absolute,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedNativeManifest {
    pub manifest_path: String,
    pub base_dir: String,
    pub manifest: serde_json::Value,
    pub resolved_files: BTreeMap<String, String>,
}

/// Safely joins a manifest's relative path (accepting `/` or `\` separators) onto a host `Path`
/// using Rust's `std::path::PathBuf`, rejecting path traversal (`..`), drive prefixes, root dirs,
/// and NUL bytes so path resolution stays 100% cross-platform across Windows, macOS, Linux, iOS, and Android.
fn join_safe_relative_path(base: &Path, raw_rel: &str) -> Result<PathBuf, NativeError> {
    let trimmed = raw_rel.trim();
    if trimmed.is_empty() {
        return Err(NativeError::Audio(
            "relative asset path must not be empty".to_owned(),
        ));
    }
    if trimmed.bytes().any(|b| b == 0) {
        return Err(NativeError::Audio(
            "relative asset path must not contain NUL bytes".to_owned(),
        ));
    }
    if trimmed.starts_with('/') || trimmed.starts_with('\\') {
        return Err(NativeError::Audio(format!(
            "expected relative asset path, got rooted path: {trimmed}"
        )));
    }
    if trimmed.len() >= 2 && trimmed.as_bytes()[1] == b':' {
        return Err(NativeError::Audio(format!(
            "expected relative asset path, got drive-prefixed path: {trimmed}"
        )));
    }

    let mut resolved = base.to_path_buf();
    let mut pushed_any = false;
    for segment in trimmed.split(['/', '\\']) {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." {
            return Err(NativeError::Audio(format!(
                "path traversal (`..`) is forbidden in relative asset path: {trimmed}"
            )));
        }
        let seg_path = Path::new(segment);
        let mut comps = seg_path.components();
        match (comps.next(), comps.next()) {
            (Some(Component::Normal(normal)), None) => {
                resolved.push(normal);
                pushed_any = true;
            }
            _ => {
                return Err(NativeError::Audio(format!(
                    "invalid path component `{segment}` in relative asset path: {trimmed}"
                )));
            }
        }
    }

    if !pushed_any {
        return Err(NativeError::Audio(format!(
            "relative asset path resolved to empty path: {trimmed}"
        )));
    }
    Ok(resolved)
}

fn resolve_base_directory_path<R: Runtime>(
    app: &AppHandle<R>,
    base_dir: NativeAssetBaseDir,
) -> Result<Option<PathBuf>, NativeError> {
    let tauri_base = match base_dir {
        NativeAssetBaseDir::Resource => BaseDirectory::Resource,
        NativeAssetBaseDir::AppData => BaseDirectory::AppData,
        NativeAssetBaseDir::AppLocalData => BaseDirectory::AppLocalData,
        NativeAssetBaseDir::AppCache => BaseDirectory::AppCache,
        NativeAssetBaseDir::Absolute => return Ok(None),
    };
    let resolved = app
        .path()
        .resolve("", tauri_base)
        .map_err(|err| NativeError::Audio(format!("failed to resolve Tauri base directory: {err}")))?;
    Ok(Some(resolved))
}

fn base_dir_label(base_dir: NativeAssetBaseDir) -> &'static str {
    match base_dir {
        NativeAssetBaseDir::Resource => "resource",
        NativeAssetBaseDir::AppData => "appData",
        NativeAssetBaseDir::AppLocalData => "appLocalData",
        NativeAssetBaseDir::AppCache => "appCache",
        NativeAssetBaseDir::Absolute => "absolute",
    }
}

fn resolve_native_manifest_on_disk(
    base_root: Option<&Path>,
    base_dir_name: &str,
    manifest_path_str: &str,
) -> Result<ResolvedNativeManifest, NativeError> {
    let manifest_path = match base_root {
        Some(root) => join_safe_relative_path(root, manifest_path_str)?,
        None => {
            let trimmed = manifest_path_str.trim();
            if trimmed.is_empty() || trimmed.bytes().any(|b| b == 0) {
                return Err(NativeError::Audio(
                    "absolute manifestPath must be a non-empty valid path".to_owned(),
                ));
            }
            PathBuf::from(trimmed)
        }
    };

    let raw_json = fs::read_to_string(&manifest_path).map_err(|err| {
        NativeError::Audio(format!(
            "failed to read local SoundAssetManifest `{}`: {err}",
            manifest_path.display()
        ))
    })?;
    let manifest: serde_json::Value = serde_json::from_str(&raw_json).map_err(|err| {
        NativeError::Audio(format!(
            "invalid JSON in local SoundAssetManifest `{}`: {err}",
            manifest_path.display()
        ))
    })?;

    let manifest_dir = manifest_path.parent().unwrap_or_else(|| Path::new("."));
    let mut resolved_files = BTreeMap::new();

    if let Some(entries) = manifest.get("entries").and_then(serde_json::Value::as_array) {
        for entry in entries {
            let Some(id) = entry
                .get("id")
                .and_then(serde_json::Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            let rel_loc = entry
                .get("file")
                .and_then(serde_json::Value::as_str)
                .or_else(|| entry.get("url").and_then(serde_json::Value::as_str))
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let Some(rel_loc) = rel_loc else {
                continue;
            };
            // Skip absolute HTTP/HTTPS/blob/data URLs inside a mixed manifest.
            let lower = rel_loc.to_ascii_lowercase();
            if lower.starts_with("http://")
                || lower.starts_with("https://")
                || lower.starts_with("blob:")
                || lower.starts_with("data:")
            {
                continue;
            }
            if let Ok(candidate) = join_safe_relative_path(manifest_dir, rel_loc) {
                if candidate.is_file() {
                    resolved_files
                        .insert(id.to_owned(), candidate.to_string_lossy().into_owned());
                }
            }
        }
    }

    Ok(ResolvedNativeManifest {
        manifest_path: manifest_path.to_string_lossy().into_owned(),
        base_dir: base_dir_name.to_owned(),
        manifest,
        resolved_files,
    })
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
    display_name: Option<String>,
    client_name: Option<String>,
) -> Result<Option<String>, NativeError> {
    state.with_stage(|stage| stage.select_midi_port_named(port_index, display_name, client_name))
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct VirtualMidiPortResponse {
    name: String,
    client_name: String,
    direction: &'static str,
    is_virtual: bool,
    transport: &'static str,
    is_driver_registered: bool,
}

#[tauri::command]
fn create_virtual_midi_output(
    state: State<'_, PluginState>,
    name: Option<String>,
    client_name: Option<String>,
) -> Result<VirtualMidiPortResponse, NativeError> {
    let created = state.with_stage(|stage| {
        stage.create_virtual_midi_output(name.as_deref(), client_name.as_deref())
    })?;
    Ok(VirtualMidiPortResponse {
        name: created.name,
        client_name: created.client_name,
        direction: "output",
        is_virtual: true,
        transport: created.transport,
        is_driver_registered: created.is_driver_registered,
    })
}

#[tauri::command]
fn send_midi_out(
    state: State<'_, PluginState>,
    status: u8,
    data1: u8,
    data2: u8,
) -> Result<(), NativeError> {
    state.with_stage(|stage| stage.send_midi_out(status, data1, data2))
}

#[tauri::command]
fn set_local_audio_muted(
    state: State<'_, PluginState>,
    is_muted: bool,
) -> Result<(), NativeError> {
    state.with_stage(|stage| stage.set_local_audio_muted(is_muted))
}

#[tauri::command]
fn get_winmm_driver_status(state: State<'_, PluginState>) -> Result<WinmmDriverStatus, NativeError> {
    Ok(state.winmm_driver_status())
}

#[tauri::command]
async fn install_winmm_driver(
    port_name: Option<String>,
) -> Result<WinmmDriverStatus, NativeError> {
    tauri::async_runtime::spawn_blocking(move || {
        midistage_winmm::install_embedded_driver(port_name.as_deref()).map_err(NativeError::Midi)
    })
    .await
    .map_err(|err| NativeError::Midi(format!("install_winmm_driver task failed: {err}")))?
}

#[tauri::command]
async fn uninstall_winmm_driver() -> Result<WinmmDriverStatus, NativeError> {
    tauri::async_runtime::spawn_blocking(|| {
        midistage_winmm::uninstall_embedded_driver().map_err(NativeError::Midi)
    })
    .await
    .map_err(|err| NativeError::Midi(format!("uninstall_winmm_driver task failed: {err}")))?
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
fn resolve_soundfont_manifest<R: Runtime>(
    app: AppHandle<R>,
    base_dir: Option<NativeAssetBaseDir>,
    manifest_path: String,
) -> Result<ResolvedNativeManifest, NativeError> {
    let resolved_base_dir = base_dir.unwrap_or(NativeAssetBaseDir::Resource);
    let base_root = resolve_base_directory_path(&app, resolved_base_dir)?;
    resolve_native_manifest_on_disk(
        base_root.as_deref(),
        base_dir_label(resolved_base_dir),
        &manifest_path,
    )
}

#[tauri::command]
fn register_soundfont_resource<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, PluginState>,
    id: String,
    base_dir: Option<NativeAssetBaseDir>,
    rel_path: String,
) -> Result<RegisteredSoundFontInfo, NativeError> {
    let resolved_base_dir = base_dir.unwrap_or(NativeAssetBaseDir::Resource);
    let full_path = match resolve_base_directory_path(&app, resolved_base_dir)? {
        Some(root) => join_safe_relative_path(&root, &rel_path)?,
        None => {
            let trimmed = rel_path.trim();
            if trimmed.is_empty() || trimmed.bytes().any(|b| b == 0) {
                return Err(NativeError::Audio(
                    "absolute relPath must be a non-empty valid path".to_owned(),
                ));
            }
            PathBuf::from(trimmed)
        }
    };
    state.with_stage(|stage| stage.register_soundfont_file(id, &full_path))
}

#[tauri::command]
fn load_soundfont_slot_file(
    state: State<'_, PluginState>,
    bank: u16,
    program: u8,
    file_path: String,
) -> Result<(), NativeError> {
    let path = PathBuf::from(&file_path);
    let bytes = fs::read(&path).map_err(|err| {
        NativeError::Audio(format!(
            "failed to read SoundFont slot file `{}`: {err}",
            path.display()
        ))
    })?;
    state.with_stage(|stage| stage.load_soundfont_slot(bank, program, bytes))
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
fn register_synth_json(
    state: State<'_, PluginState>,
    request: Request<'_>,
) -> Result<RegisteredSoundFontInfo, NativeError> {
    let (id, json_bytes) = match request.body() {
        InvokeBody::Raw(raw) => {
            let meta: NamedIdMeta = decode_header_meta(&request)?;
            (meta.id, raw.clone())
        }
        InvokeBody::Json(value) => {
            let parsed: JsonNamedSynthPayload =
                serde_json::from_value(value.clone()).map_err(|err| {
                    NativeError::Audio(format!("invalid register_synth_json JSON: {err}"))
                })?;
            let bytes = serde_json::to_vec(&parsed.patch).map_err(|err| {
                NativeError::Audio(format!("failed to serialize synth patch: {err}"))
            })?;
            (parsed.id, bytes)
        }
    };
    state.with_stage(|stage| stage.register_synth_json(id, json_bytes))
}

#[tauri::command]
fn register_synth_file(
    state: State<'_, PluginState>,
    id: String,
    file_path: String,
) -> Result<RegisteredSoundFontInfo, NativeError> {
    let path = PathBuf::from(file_path);
    state.with_stage(|stage| stage.register_synth_file(id, &path))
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
fn list_midi_input_ports(
    state: State<'_, PluginState>,
) -> Result<Vec<NativeMidiPortInfo>, NativeError> {
    state.with_stage(|stage| stage.list_midi_input_ports())
}

#[tauri::command]
fn select_midi_input_port<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, PluginState>,
    port_index: Option<usize>,
    display_name: Option<String>,
    client_name: Option<String>,
    should_route_to_audio: Option<bool>,
    should_forward_to_midi_out: Option<bool>,
) -> Result<Option<String>, NativeError> {
    let route_audio = should_route_to_audio.unwrap_or(true);
    let forward_midi_out = should_forward_to_midi_out.unwrap_or(false);
    let ui_tx = if port_index.is_some() {
        let (tx, rx) = crossbeam_channel::bounded::<NativeMidiInputMessage>(256);
        let app_clone = app.clone();
        let _ = std::thread::Builder::new()
            .name("midistage-midi-in-ui".to_owned())
            .spawn(move || {
                while let Ok(msg) = rx.recv() {
                    let _ = app_clone.emit("midistage://midi-input", msg);
                }
            });
        Some(tx)
    } else {
        None
    };
    state.with_stage(|stage| {
        stage.select_midi_input_port_full(
            port_index,
            display_name.as_deref(),
            client_name.as_deref(),
            route_audio,
            forward_midi_out,
            ui_tx,
        )
    })
}

#[tauri::command]
fn create_virtual_midi_input<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, PluginState>,
    name: Option<String>,
    client_name: Option<String>,
    should_route_to_audio: Option<bool>,
    should_forward_to_midi_out: Option<bool>,
) -> Result<VirtualMidiPortResponse, NativeError> {
    let route_audio = should_route_to_audio.unwrap_or(true);
    let forward_midi_out = should_forward_to_midi_out.unwrap_or(false);
    let ui_tx = if crate::native_midi::CAN_CREATE_VIRTUAL_MIDI_PORTS {
        let (tx, rx) = crossbeam_channel::bounded::<NativeMidiInputMessage>(256);
        let app_clone = app.clone();
        let _ = std::thread::Builder::new()
            .name("midistage-midi-in-ui".to_owned())
            .spawn(move || {
                while let Ok(msg) = rx.recv() {
                    let _ = app_clone.emit("midistage://midi-input", msg);
                }
            });
        Some(tx)
    } else {
        None
    };
    let created = state.with_stage(|stage| {
        stage.create_virtual_midi_input_full(
            name.as_deref(),
            client_name.as_deref(),
            route_audio,
            forward_midi_out,
            ui_tx,
        )
    })?;
    Ok(VirtualMidiPortResponse {
        name: created.name,
        client_name: created.client_name,
        direction: "input",
        is_virtual: true,
        transport: created.transport,
        is_driver_registered: created.is_driver_registered,
    })
}

#[tauri::command]
fn set_observe_midi_output<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, PluginState>,
    is_enabled: bool,
) -> Result<(), NativeError> {
    let ui_tx = if is_enabled {
        let (tx, rx) = crossbeam_channel::bounded::<Vec<NativeMidiOutputPacket>>(128);
        let app_clone = app.clone();
        let _ = std::thread::Builder::new()
            .name("midistage-midi-out-ui".to_owned())
            .spawn(move || {
                while let Ok(batch) = rx.recv() {
                    let _ = app_clone.emit("midistage://midi-output", batch);
                }
            });
        Some(tx)
    } else {
        None
    };
    state.with_stage(|stage| stage.set_midi_output_observer(ui_tx))
}

#[tauri::command]
fn send_live_midi(
    state: State<'_, PluginState>,
    status: u8,
    data1: u8,
    data2: u8,
) -> Result<(), NativeError> {
    state.with_stage(|stage| stage.send_live_midi(status, data1, data2))
}

#[tauri::command]
fn set_live_soundfont(
    state: State<'_, PluginState>,
    channel: Option<u8>,
    sound_font_id: Option<String>,
) -> Result<(), NativeError> {
    state.with_stage(|stage| stage.set_live_soundfont(channel, sound_font_id))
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
            create_virtual_midi_output,
            send_midi_out,
            set_local_audio_muted,
            get_winmm_driver_status,
            install_winmm_driver,
            uninstall_winmm_driver,
            list_midi_input_ports,
            select_midi_input_port,
            create_virtual_midi_input,
            set_observe_midi_output,
            send_live_midi,
            set_live_soundfont,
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
            resolve_soundfont_manifest,
            register_soundfont_resource,
            load_soundfont_slot_file,
            register_sample_wav,
            register_sample_pcm,
            register_synth_json,
            register_synth_file,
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

    #[test]
    fn joins_manifest_paths_with_stdlib_and_blocks_traversal() {
        let base = PathBuf::from("app_resources").join("soundfonts");
        let joined_posix = join_safe_relative_path(&base, "banks/piano/bank000-prog000.sf3")
            .expect("valid POSIX relative path");
        assert_eq!(
            joined_posix,
            base.join("banks").join("piano").join("bank000-prog000.sf3")
        );

        let joined_win = join_safe_relative_path(&base, r"banks\erhu\erhu.sf3")
            .expect("valid Windows-separator relative path");
        assert_eq!(joined_win, base.join("banks").join("erhu").join("erhu.sf3"));

        assert!(join_safe_relative_path(&base, "../secret.sf3").is_err());
        assert!(join_safe_relative_path(&base, "banks/../../secret.sf3").is_err());
        assert!(join_safe_relative_path(&base, "/etc/passwd").is_err());
        assert!(join_safe_relative_path(&base, r"C:\Windows\win.ini").is_err());
        assert!(join_safe_relative_path(&base, "bad\0name.sf3").is_err());
    }

    #[test]
    fn resolves_local_manifest_on_disk_cross_platform() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let root = std::env::temp_dir().join(format!(
            "midistage-native-manifest-{}-{unique}",
            std::process::id()
        ));
        let slice_dir = root.join("soundfonts").join("banks").join("erhu");
        fs::create_dir_all(&slice_dir).expect("create test slice dir");
        let slice_file = slice_dir.join("erhu.sf3");
        fs::write(&slice_file, b"RIFFdemo").expect("write dummy slice");

        let manifest_path = root.join("soundfonts").join("soundfonts.json");
        let manifest_json = r#"{
          "version": 1,
          "entries": [
            { "id": "expub/erhu/0-0-erhu", "file": "banks/erhu/erhu.sf3" },
            { "id": "expub/missing/0-0-missing", "file": "banks/missing/missing.sf3" },
            { "id": "expub/remote/0-0-remote", "url": "https://cdn.example/remote.sf3" }
          ]
        }"#;
        fs::write(&manifest_path, manifest_json).expect("write manifest");

        let resolved =
            resolve_native_manifest_on_disk(Some(&root), "resource", "soundfonts/soundfonts.json")
                .expect("resolve native manifest");
        assert_eq!(resolved.base_dir, "resource");
        assert_eq!(
            resolved.resolved_files.get("expub/erhu/0-0-erhu"),
            Some(&slice_file.to_string_lossy().into_owned())
        );
        assert!(!resolved.resolved_files.contains_key("expub/missing/0-0-missing"));
        assert!(!resolved.resolved_files.contains_key("expub/remote/0-0-remote"));

        let _ = fs::remove_dir_all(&root);
    }
}
