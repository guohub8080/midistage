use std::path::PathBuf;
use std::sync::Mutex;

use midistage_core::{
    LoadSummary, PlaybackScore, PlayheadSnapshot, RegisteredSoundFontInfo, SampleZoneConfig,
    SlotMemoryStats,
};
use tauri::plugin::{Builder, TauriPlugin};
use tauri::{Manager, Runtime, State};

use crate::error::{NativeAudioStatus, NativeError, NativeMidiPortInfo, NativeMidiStatus};
use crate::native_audio::NativeMidiStage;

pub struct PluginState {
    runtime: Mutex<Option<NativeMidiStage>>,
}

impl PluginState {
    fn new() -> Self {
        Self {
            runtime: Mutex::new(None),
        }
    }

    fn ensure_started(&self, preferred_device: Option<String>) -> Result<NativeAudioStatus, NativeError> {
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
        let stage = guard
            .as_ref()
            .ok_or_else(|| NativeError::Audio("midistage audio not initialized; call init_audio first".to_owned()))?;
        f(stage)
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
fn load_midi(state: State<'_, PluginState>, bytes: Vec<u8>) -> Result<LoadSummary, NativeError> {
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
    bytes: Vec<u8>,
) -> Result<usize, NativeError> {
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
    bank: u16,
    program: u8,
    bytes: Vec<u8>,
) -> Result<(), NativeError> {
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
    bank: u16,
    program: u8,
    bytes: Vec<u8>,
    config: Option<SampleZoneConfig>,
    should_replace_slot: Option<bool>,
) -> Result<(), NativeError> {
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

#[allow(clippy::too_many_arguments)]
#[tauri::command]
fn load_sample_pcm_slot(
    state: State<'_, PluginState>,
    bank: u16,
    program: u8,
    pcm_i16: Vec<i16>,
    channels: u16,
    sample_rate: u32,
    config: Option<SampleZoneConfig>,
    should_replace_slot: Option<bool>,
) -> Result<(), NativeError> {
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
    id: String,
    bytes: Vec<u8>,
) -> Result<RegisteredSoundFontInfo, NativeError> {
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
    id: String,
    bytes: Vec<u8>,
    config: Option<SampleZoneConfig>,
    should_replace: Option<bool>,
) -> Result<RegisteredSoundFontInfo, NativeError> {
    state.with_stage(|stage| {
        stage.register_sample_wav(
            id,
            bytes,
            config.unwrap_or_default(),
            should_replace.unwrap_or(true),
        )
    })
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
fn register_sample_pcm(
    state: State<'_, PluginState>,
    id: String,
    pcm_i16: Vec<i16>,
    channels: u16,
    sample_rate: u32,
    config: Option<SampleZoneConfig>,
    should_replace: Option<bool>,
) -> Result<RegisteredSoundFontInfo, NativeError> {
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
