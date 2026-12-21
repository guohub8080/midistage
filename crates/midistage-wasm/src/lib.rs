use std::ptr;
use std::slice;

use midistage_core::{MidiStageEngine, PlaybackScore, SampleZoneConfig};

const DEFAULT_BLOCK_CAPACITY: usize = 512;

pub struct WasmHandle {
    engine: MidiStageEngine,
    left: Vec<f32>,
    right: Vec<f32>,
    result_buf: Vec<u8>,
    error_buf: Vec<u8>,
    midi_out_buf: Vec<u8>,
}

impl WasmHandle {
    fn set_error(&mut self, message: &str) {
        self.error_buf.clear();
        self.error_buf.extend_from_slice(message.as_bytes());
    }

    fn clear_error(&mut self) {
        self.error_buf.clear();
    }

    fn set_result_json<T: serde::Serialize>(&mut self, value: &T) -> i32 {
        self.result_buf.clear();
        match serde_json::to_writer(&mut self.result_buf, value) {
            Ok(()) => {
                self.clear_error();
                0
            }
            Err(err) => {
                self.set_error(&err.to_string());
                -1
            }
        }
    }
}

#[inline]
fn combine_u64(lo: u32, hi: u32) -> u64 {
    u64::from(lo) | (u64::from(hi) << 32)
}

/// Allocates `len` zeroed bytes in linear memory so the JS host can write MIDI/SF2/JSON payloads.
#[no_mangle]
pub extern "C" fn ms_alloc(len: usize) -> *mut u8 {
    if len == 0 {
        return ptr::null_mut();
    }
    let boxed: Box<[u8]> = vec![0_u8; len].into_boxed_slice();
    Box::into_raw(boxed) as *mut u8
}

/// Frees a buffer previously returned by `ms_alloc` with the exact same `len`.
///
/// # Safety
/// `ptr` must have been allocated by `ms_alloc(len)` and not freed yet.
#[no_mangle]
pub unsafe extern "C" fn ms_free(ptr: *mut u8, len: usize) {
    if ptr.is_null() || len == 0 {
        return;
    }
    let slice_ptr = ptr::slice_from_raw_parts_mut(ptr, len);
    drop(Box::from_raw(slice_ptr));
}

#[no_mangle]
pub extern "C" fn ms_create(sample_rate: u32) -> *mut WasmHandle {
    let Ok(engine) = MidiStageEngine::new(sample_rate) else {
        return ptr::null_mut();
    };
    let handle = Box::new(WasmHandle {
        engine,
        left: vec![0.0_f32; DEFAULT_BLOCK_CAPACITY],
        right: vec![0.0_f32; DEFAULT_BLOCK_CAPACITY],
        result_buf: Vec::with_capacity(1024),
        error_buf: Vec::with_capacity(256),
        midi_out_buf: Vec::with_capacity(512),
    });
    Box::into_raw(handle)
}

/// Destroys a handle created by `ms_create`.
///
/// # Safety
/// `handle` must be null or a live pointer returned by `ms_create`.
#[no_mangle]
pub unsafe extern "C" fn ms_destroy(handle: *mut WasmHandle) {
    if !handle.is_null() {
        drop(Box::from_raw(handle));
    }
}

/// # Safety
/// `handle` must be a valid live handle pointer.
#[no_mangle]
pub unsafe extern "C" fn ms_left_ptr(handle: *const WasmHandle) -> *const f32 {
    handle.as_ref().map_or(ptr::null(), |h| h.left.as_ptr())
}

/// # Safety
/// `handle` must be a valid live handle pointer.
#[no_mangle]
pub unsafe extern "C" fn ms_right_ptr(handle: *const WasmHandle) -> *const f32 {
    handle.as_ref().map_or(ptr::null(), |h| h.right.as_ptr())
}

/// # Safety
/// `handle` must be a valid live handle pointer.
#[no_mangle]
pub unsafe extern "C" fn ms_result_ptr(handle: *const WasmHandle) -> *const u8 {
    handle
        .as_ref()
        .map_or(ptr::null(), |h| h.result_buf.as_ptr())
}

/// # Safety
/// `handle` must be a valid live handle pointer.
#[no_mangle]
pub unsafe extern "C" fn ms_result_len(handle: *const WasmHandle) -> usize {
    handle.as_ref().map_or(0, |h| h.result_buf.len())
}

/// # Safety
/// `handle` must be a valid live handle pointer.
#[no_mangle]
pub unsafe extern "C" fn ms_error_ptr(handle: *const WasmHandle) -> *const u8 {
    handle
        .as_ref()
        .map_or(ptr::null(), |h| h.error_buf.as_ptr())
}

/// # Safety
/// `handle` must be a valid live handle pointer.
#[no_mangle]
pub unsafe extern "C" fn ms_error_len(handle: *const WasmHandle) -> usize {
    handle.as_ref().map_or(0, |h| h.error_buf.len())
}

/// # Safety
/// `handle` must be a valid live handle pointer.
#[no_mangle]
pub unsafe extern "C" fn ms_midi_out_ptr(handle: *const WasmHandle) -> *const u8 {
    handle
        .as_ref()
        .map_or(ptr::null(), |h| h.midi_out_buf.as_ptr())
}

/// # Safety
/// `handle` must be a valid live handle pointer.
#[no_mangle]
pub unsafe extern "C" fn ms_midi_out_len(handle: *const WasmHandle) -> usize {
    handle.as_ref().map_or(0, |h| h.midi_out_buf.len())
}

/// # Safety
/// `handle` must be valid, and `(ptr, len)` must reference readable bytes in linear memory.
#[no_mangle]
pub unsafe extern "C" fn ms_load_midi(
    handle: *mut WasmHandle,
    ptr: *const u8,
    len: usize,
) -> i32 {
    let Some(h) = handle.as_mut() else {
        return -1;
    };
    let bytes = if ptr.is_null() || len == 0 {
        &[]
    } else {
        slice::from_raw_parts(ptr, len)
    };
    match h.engine.load_midi(bytes) {
        Ok(summary) => h.set_result_json(&summary),
        Err(err) => {
            h.set_error(&err.to_string());
            -1
        }
    }
}

/// # Safety
/// `handle` must be valid, and `(ptr, len)` must reference UTF-8 JSON bytes of `PlaybackScore`.
#[no_mangle]
pub unsafe extern "C" fn ms_load_score_json(
    handle: *mut WasmHandle,
    ptr: *const u8,
    len: usize,
) -> i32 {
    let Some(h) = handle.as_mut() else {
        return -1;
    };
    if ptr.is_null() || len == 0 {
        h.set_error("empty PlaybackScore JSON payload");
        return -1;
    }
    let bytes = slice::from_raw_parts(ptr, len);
    let score: PlaybackScore = match serde_json::from_slice(bytes) {
        Ok(parsed) => parsed,
        Err(err) => {
            h.set_error(&err.to_string());
            return -1;
        }
    };
    match h.engine.load_score(&score) {
        Ok(summary) => h.set_result_json(&summary),
        Err(err) => {
            h.set_error(&err.to_string());
            -1
        }
    }
}

/// # Safety
/// `handle` must be valid, and `(ptr, len)` must reference `.sf2` bytes in linear memory.
#[no_mangle]
pub unsafe extern "C" fn ms_load_soundfont_full(
    handle: *mut WasmHandle,
    ptr: *const u8,
    len: usize,
) -> i32 {
    let Some(h) = handle.as_mut() else {
        return -1;
    };
    let bytes = if ptr.is_null() || len == 0 {
        &[]
    } else {
        slice::from_raw_parts(ptr, len)
    };
    match h.engine.load_soundfont_full(bytes) {
        Ok(preset_count) => {
            h.clear_error();
            preset_count.min(i32::MAX as usize) as i32
        }
        Err(err) => {
            h.set_error(&err.to_string());
            -1
        }
    }
}

/// # Safety
/// `handle` must be valid.
#[no_mangle]
pub unsafe extern "C" fn ms_clear_soundfont_full(handle: *mut WasmHandle) -> i32 {
    let Some(h) = handle.as_mut() else {
        return -1;
    };
    h.engine.clear_soundfont_full();
    h.clear_error();
    0
}

/// # Safety
/// `handle` must be valid, and `(ptr, len)` must reference `.sf2` bytes in linear memory.
#[no_mangle]
pub unsafe extern "C" fn ms_load_soundfont_slot(
    handle: *mut WasmHandle,
    bank: u32,
    program: u32,
    ptr: *const u8,
    len: usize,
) -> i32 {
    let Some(h) = handle.as_mut() else {
        return -1;
    };
    let bytes = if ptr.is_null() || len == 0 {
        &[]
    } else {
        slice::from_raw_parts(ptr, len)
    };
    match h
        .engine
        .load_soundfont_slot(bank as u16, (program & 0x7F) as u8, bytes)
    {
        Ok(()) => {
            h.clear_error();
            0
        }
        Err(err) => {
            h.set_error(&err.to_string());
            -1
        }
    }
}

/// # Safety
/// `handle` must be valid.
#[no_mangle]
pub unsafe extern "C" fn ms_unload_soundfont_slot(
    handle: *mut WasmHandle,
    bank: u32,
    program: u32,
) -> i32 {
    let Some(h) = handle.as_mut() else {
        return -1;
    };
    h.engine
        .unload_soundfont_slot(bank as u16, (program & 0x7F) as u8);
    h.clear_error();
    0
}

/// Loads a `.wav` sample zone onto `(bank, program)`.
/// If `config_ptr` is null or `config_len == 0`, uses `SampleZoneConfig::default()`.
///
/// # Safety
/// `handle` must be valid, and any non-null pointer/length pair must reference valid linear memory.
#[allow(clippy::too_many_arguments)]
#[no_mangle]
pub unsafe extern "C" fn ms_load_sample_wav_slot(
    handle: *mut WasmHandle,
    bank: u32,
    program: u32,
    should_replace: u32,
    config_ptr: *const u8,
    config_len: usize,
    wav_ptr: *const u8,
    wav_len: usize,
) -> i32 {
    let Some(h) = handle.as_mut() else {
        return -1;
    };
    let config: SampleZoneConfig = if config_ptr.is_null() || config_len == 0 {
        SampleZoneConfig::default()
    } else {
        let cfg_bytes = slice::from_raw_parts(config_ptr, config_len);
        match serde_json::from_slice(cfg_bytes) {
            Ok(parsed) => parsed,
            Err(err) => {
                h.set_error(&err.to_string());
                return -1;
            }
        }
    };
    let wav_bytes = if wav_ptr.is_null() || wav_len == 0 {
        &[]
    } else {
        slice::from_raw_parts(wav_ptr, wav_len)
    };
    match h.engine.load_sample_wav_slot(
        bank as u16,
        (program & 0x7F) as u8,
        wav_bytes,
        config,
        should_replace != 0,
    ) {
        Ok(()) => {
            h.clear_error();
            0
        }
        Err(err) => {
            h.set_error(&err.to_string());
            -1
        }
    }
}

/// Loads an interleaved little-endian `i16` PCM sample zone onto `(bank, program)`.
///
/// # Safety
/// `handle` must be valid, and any non-null pointer/length pair must reference valid linear memory.
#[allow(clippy::too_many_arguments)]
#[no_mangle]
pub unsafe extern "C" fn ms_load_sample_pcm_slot(
    handle: *mut WasmHandle,
    bank: u32,
    program: u32,
    should_replace: u32,
    sample_rate: u32,
    channels: u32,
    config_ptr: *const u8,
    config_len: usize,
    pcm_ptr: *const u8,
    pcm_byte_len: usize,
) -> i32 {
    let Some(h) = handle.as_mut() else {
        return -1;
    };
    let config: SampleZoneConfig = if config_ptr.is_null() || config_len == 0 {
        SampleZoneConfig::default()
    } else {
        let cfg_bytes = slice::from_raw_parts(config_ptr, config_len);
        match serde_json::from_slice(cfg_bytes) {
            Ok(parsed) => parsed,
            Err(err) => {
                h.set_error(&err.to_string());
                return -1;
            }
        }
    };
    let raw_bytes = if pcm_ptr.is_null() || pcm_byte_len < 2 {
        &[]
    } else {
        slice::from_raw_parts(pcm_ptr, pcm_byte_len)
    };
    let sample_count = raw_bytes.len() / 2;
    let mut pcm_i16 = Vec::with_capacity(sample_count);
    for chunk in raw_bytes.chunks_exact(2) {
        pcm_i16.push(i16::from_le_bytes([chunk[0], chunk[1]]));
    }

    match h.engine.load_sample_pcm_slot(
        bank as u16,
        (program & 0x7F) as u8,
        &pcm_i16,
        channels.clamp(1, 8) as u16,
        sample_rate,
        config,
        should_replace != 0,
    ) {
        Ok(()) => {
            h.clear_error();
            0
        }
        Err(err) => {
            h.set_error(&err.to_string());
            -1
        }
    }
}

/// # Safety
/// `handle` must be valid.
#[no_mangle]
pub unsafe extern "C" fn ms_unload_sample_slot(
    handle: *mut WasmHandle,
    bank: u32,
    program: u32,
) -> i32 {
    let Some(h) = handle.as_mut() else {
        return -1;
    };
    h.engine
        .unload_sample_slot(bank as u16, (program & 0x7F) as u8);
    h.clear_error();
    0
}

/// Configures maximum retained instrument slot count and byte budget for LRU eviction.
///
/// # Safety
/// `handle` must be valid.
#[no_mangle]
pub unsafe extern "C" fn ms_set_slot_budget(
    handle: *mut WasmHandle,
    max_slot_count: u32,
    max_slot_bytes: u32,
) -> i32 {
    let Some(h) = handle.as_mut() else {
        return -1;
    };
    h.engine
        .set_slot_budget(max_slot_count as usize, max_slot_bytes as usize);
    h.clear_error();
    0
}

/// Serializes `SlotMemoryStats` JSON into `ms_result_ptr` / `ms_result_len`.
///
/// # Safety
/// `handle` must be valid.
#[no_mangle]
pub unsafe extern "C" fn ms_slot_stats_json(handle: *mut WasmHandle) -> i32 {
    let Some(h) = handle.as_mut() else {
        return -1;
    };
    let stats = h.engine.slot_memory_stats();
    h.set_result_json(&stats)
}

/// Registers a named `.sf2` SoundFont into the engine's shared deduplicating registry
/// and writes `RegisteredSoundFontInfo` JSON to `ms_result_ptr` / `ms_result_len`.
///
/// # Safety
/// `handle` must be valid, and pointer/len pairs must reference valid linear memory.
#[no_mangle]
pub unsafe extern "C" fn ms_register_soundfont(
    handle: *mut WasmHandle,
    id_ptr: *const u8,
    id_len: usize,
    sf2_ptr: *const u8,
    sf2_len: usize,
) -> i32 {
    let Some(h) = handle.as_mut() else {
        return -1;
    };
    if id_ptr.is_null() || id_len == 0 {
        h.set_error("SoundFont id must not be empty");
        return -1;
    }
    let Ok(id) = std::str::from_utf8(slice::from_raw_parts(id_ptr, id_len)) else {
        h.set_error("SoundFont id must be valid UTF-8");
        return -1;
    };
    let sf2_bytes = if sf2_ptr.is_null() || sf2_len == 0 {
        &[]
    } else {
        slice::from_raw_parts(sf2_ptr, sf2_len)
    };
    match h.engine.register_soundfont(id, sf2_bytes) {
        Ok(info) => h.set_result_json(&info),
        Err(err) => {
            h.set_error(&err.to_string());
            -1
        }
    }
}

/// Registers a named `.wav` Sampler instrument into the engine's shared registry.
///
/// # Safety
/// `handle` must be valid, and pointer/len pairs must reference valid linear memory.
#[allow(clippy::too_many_arguments)]
#[no_mangle]
pub unsafe extern "C" fn ms_register_sample_wav(
    handle: *mut WasmHandle,
    id_ptr: *const u8,
    id_len: usize,
    should_replace: u32,
    config_ptr: *const u8,
    config_len: usize,
    wav_ptr: *const u8,
    wav_len: usize,
) -> i32 {
    let Some(h) = handle.as_mut() else {
        return -1;
    };
    if id_ptr.is_null() || id_len == 0 {
        h.set_error("Sampler id must not be empty");
        return -1;
    }
    let Ok(id) = std::str::from_utf8(slice::from_raw_parts(id_ptr, id_len)) else {
        h.set_error("Sampler id must be valid UTF-8");
        return -1;
    };
    let config: SampleZoneConfig = if config_ptr.is_null() || config_len == 0 {
        SampleZoneConfig::default()
    } else {
        match serde_json::from_slice(slice::from_raw_parts(config_ptr, config_len)) {
            Ok(parsed) => parsed,
            Err(err) => {
                h.set_error(&err.to_string());
                return -1;
            }
        }
    };
    let wav_bytes = if wav_ptr.is_null() || wav_len == 0 {
        &[]
    } else {
        slice::from_raw_parts(wav_ptr, wav_len)
    };
    match h
        .engine
        .register_sample_wav(id, wav_bytes, config, should_replace != 0)
    {
        Ok(info) => h.set_result_json(&info),
        Err(err) => {
            h.set_error(&err.to_string());
            -1
        }
    }
}

/// Registers a named interleaved little-endian `i16` PCM Sampler instrument into the shared registry.
///
/// # Safety
/// `handle` must be valid, and pointer/len pairs must reference valid linear memory.
#[allow(clippy::too_many_arguments)]
#[no_mangle]
pub unsafe extern "C" fn ms_register_sample_pcm(
    handle: *mut WasmHandle,
    id_ptr: *const u8,
    id_len: usize,
    should_replace: u32,
    sample_rate: u32,
    channels: u32,
    config_ptr: *const u8,
    config_len: usize,
    pcm_ptr: *const u8,
    pcm_byte_len: usize,
) -> i32 {
    let Some(h) = handle.as_mut() else {
        return -1;
    };
    if id_ptr.is_null() || id_len == 0 {
        h.set_error("Sampler id must not be empty");
        return -1;
    }
    let Ok(id) = std::str::from_utf8(slice::from_raw_parts(id_ptr, id_len)) else {
        h.set_error("Sampler id must be valid UTF-8");
        return -1;
    };
    let config: SampleZoneConfig = if config_ptr.is_null() || config_len == 0 {
        SampleZoneConfig::default()
    } else {
        match serde_json::from_slice(slice::from_raw_parts(config_ptr, config_len)) {
            Ok(parsed) => parsed,
            Err(err) => {
                h.set_error(&err.to_string());
                return -1;
            }
        }
    };
    let raw_bytes = if pcm_ptr.is_null() || pcm_byte_len < 2 {
        &[]
    } else {
        slice::from_raw_parts(pcm_ptr, pcm_byte_len)
    };
    let mut pcm_i16 = Vec::with_capacity(raw_bytes.len() / 2);
    for chunk in raw_bytes.chunks_exact(2) {
        pcm_i16.push(i16::from_le_bytes([chunk[0], chunk[1]]));
    }
    match h.engine.register_sample_pcm(
        id,
        &pcm_i16,
        channels.clamp(1, 8) as u16,
        sample_rate,
        config,
        should_replace != 0,
    ) {
        Ok(info) => h.set_result_json(&info),
        Err(err) => {
            h.set_error(&err.to_string());
            -1
        }
    }
}

/// Registers a named declarative algorithmic synth patch (UTF-8 JSON) into the shared registry
/// and writes `RegisteredSoundFontInfo` JSON to `ms_result_ptr` / `ms_result_len`.
///
/// # Safety
/// `handle` must be valid, and pointer/len pairs must reference valid linear memory.
#[no_mangle]
pub unsafe extern "C" fn ms_register_synth(
    handle: *mut WasmHandle,
    id_ptr: *const u8,
    id_len: usize,
    patch_ptr: *const u8,
    patch_len: usize,
) -> i32 {
    let Some(h) = handle.as_mut() else {
        return -1;
    };
    if id_ptr.is_null() || id_len == 0 {
        h.set_error("Synth id must not be empty");
        return -1;
    }
    let Ok(id) = std::str::from_utf8(slice::from_raw_parts(id_ptr, id_len)) else {
        h.set_error("Synth id must be valid UTF-8");
        return -1;
    };
    let patch_bytes = if patch_ptr.is_null() || patch_len == 0 {
        &[]
    } else {
        slice::from_raw_parts(patch_ptr, patch_len)
    };
    match h.engine.register_synth_json(id, patch_bytes) {
        Ok(info) => h.set_result_json(&info),
        Err(err) => {
            h.set_error(&err.to_string());
            -1
        }
    }
}

/// Returns `1` if `id` is currently registered in the shared registry, `0` otherwise.
///
/// # Safety
/// `handle` must be valid, and `(id_ptr, id_len)` must reference valid UTF-8 bytes.
#[no_mangle]
pub unsafe extern "C" fn ms_has_soundfont(
    handle: *const WasmHandle,
    id_ptr: *const u8,
    id_len: usize,
) -> i32 {
    let Some(h) = handle.as_ref() else {
        return 0;
    };
    if id_ptr.is_null() || id_len == 0 {
        return 0;
    }
    let Ok(id) = std::str::from_utf8(slice::from_raw_parts(id_ptr, id_len)) else {
        return 0;
    };
    if h.engine.has_soundfont(id) {
        1
    } else {
        0
    }
}

/// Unregisters a named SoundFont or Sampler from the shared registry.
///
/// # Safety
/// `handle` must be valid, and `(id_ptr, id_len)` must reference valid UTF-8 bytes.
#[no_mangle]
pub unsafe extern "C" fn ms_unregister_soundfont(
    handle: *mut WasmHandle,
    id_ptr: *const u8,
    id_len: usize,
) -> i32 {
    let Some(h) = handle.as_mut() else {
        return -1;
    };
    if id_ptr.is_null() || id_len == 0 {
        return 0;
    }
    let Ok(id) = std::str::from_utf8(slice::from_raw_parts(id_ptr, id_len)) else {
        h.set_error("SoundFont id must be valid UTF-8");
        return -1;
    };
    h.engine.unregister_soundfont(id);
    h.clear_error();
    0
}

/// Serializes `Vec<RegisteredSoundFontInfo>` JSON into `ms_result_ptr` / `ms_result_len`.
///
/// # Safety
/// `handle` must be valid.
#[no_mangle]
pub unsafe extern "C" fn ms_list_soundfonts_json(handle: *mut WasmHandle) -> i32 {
    let Some(h) = handle.as_mut() else {
        return -1;
    };
    let list = h.engine.list_soundfonts();
    h.set_result_json(&list)
}

/// Injects a live MIDI channel voice message (e.g. Web MIDI input or virtual keyboard) directly into the engine.
///
/// # Safety
/// `handle` must be valid.
#[no_mangle]
pub unsafe extern "C" fn ms_send_live_midi(
    handle: *mut WasmHandle,
    status: u32,
    data1: u32,
    data2: u32,
) -> i32 {
    let Some(h) = handle.as_mut() else {
        return -1;
    };
    h.engine
        .send_live_midi((status & 0xFF) as u8, (data1 & 0x7F) as u8, (data2 & 0x7F) as u8);
    0
}

/// Binds a live MIDI input channel (`0..=15`, or `< 0` for all-channel default) to a registered SoundFont/Sampler/Synth ID.
/// Pass `id_len == 0` to clear the binding.
///
/// # Safety
/// `handle` must be valid, and non-empty `(id_ptr, id_len)` must reference valid UTF-8 linear memory.
#[no_mangle]
pub unsafe extern "C" fn ms_set_live_soundfont(
    handle: *mut WasmHandle,
    channel: i32,
    id_ptr: *const u8,
    id_len: usize,
) -> i32 {
    let Some(h) = handle.as_mut() else {
        return -1;
    };
    let ch = if channel < 0 {
        None
    } else {
        Some((channel & 0x0F) as u8)
    };
    if id_ptr.is_null() || id_len == 0 {
        h.engine.set_live_soundfont(ch, None);
        return 0;
    }
    let Ok(id) = std::str::from_utf8(slice::from_raw_parts(id_ptr, id_len)) else {
        h.set_error("SoundFont id must be valid UTF-8");
        return -1;
    };
    h.engine.set_live_soundfont(ch, Some(id));
    0
}

/// # Safety
/// `handle` must be valid.
#[no_mangle]
pub unsafe extern "C" fn ms_play(handle: *mut WasmHandle) -> i32 {
    let Some(h) = handle.as_mut() else {
        return -1;
    };
    h.engine.play();
    0
}

/// # Safety
/// `handle` must be valid.
#[no_mangle]
pub unsafe extern "C" fn ms_pause(handle: *mut WasmHandle) -> i32 {
    let Some(h) = handle.as_mut() else {
        return -1;
    };
    h.engine.pause();
    0
}

/// # Safety
/// `handle` must be valid.
#[no_mangle]
pub unsafe extern "C" fn ms_stop(handle: *mut WasmHandle) -> i32 {
    let Some(h) = handle.as_mut() else {
        return -1;
    };
    h.engine.stop();
    0
}

/// # Safety
/// `handle` must be valid.
#[no_mangle]
pub unsafe extern "C" fn ms_seek_tick(
    handle: *mut WasmHandle,
    tick_lo: u32,
    tick_hi: u32,
) -> i32 {
    let Some(h) = handle.as_mut() else {
        return -1;
    };
    h.engine.seek_tick(combine_u64(tick_lo, tick_hi));
    0
}

/// # Safety
/// `handle` must be valid.
#[no_mangle]
pub unsafe extern "C" fn ms_seek_seconds(handle: *mut WasmHandle, seconds: f64) -> i32 {
    let Some(h) = handle.as_mut() else {
        return -1;
    };
    h.engine.seek_seconds(seconds);
    0
}

/// # Safety
/// `handle` must be valid.
#[no_mangle]
pub unsafe extern "C" fn ms_seek_bar_beat(
    handle: *mut WasmHandle,
    bar: u32,
    beat: u32,
) -> i32 {
    let Some(h) = handle.as_mut() else {
        return -1;
    };
    h.engine.seek_bar_beat(bar, beat);
    0
}

/// # Safety
/// `handle` must be valid.
#[no_mangle]
pub unsafe extern "C" fn ms_set_speed_ratio(handle: *mut WasmHandle, ratio: f64) -> i32 {
    let Some(h) = handle.as_mut() else {
        return -1;
    };
    match h.engine.set_speed_ratio(ratio) {
        Ok(()) => {
            h.clear_error();
            0
        }
        Err(err) => {
            h.set_error(&err.to_string());
            -1
        }
    }
}

/// # Safety
/// `handle` must be valid.
#[no_mangle]
pub unsafe extern "C" fn ms_set_transpose(handle: *mut WasmHandle, semitones: i32) -> i32 {
    let Some(h) = handle.as_mut() else {
        return -1;
    };
    let clamped = semitones.clamp(i32::from(i8::MIN), i32::from(i8::MAX)) as i8;
    match h.engine.set_transpose(clamped) {
        Ok(()) => {
            h.clear_error();
            0
        }
        Err(err) => {
            h.set_error(&err.to_string());
            -1
        }
    }
}

/// # Safety
/// `handle` must be valid.
#[no_mangle]
pub unsafe extern "C" fn ms_set_loop_range(
    handle: *mut WasmHandle,
    is_enabled: u32,
    start_lo: u32,
    start_hi: u32,
    end_lo: u32,
    end_hi: u32,
) -> i32 {
    let Some(h) = handle.as_mut() else {
        return -1;
    };
    let range = if is_enabled == 0 {
        None
    } else {
        Some((combine_u64(start_lo, start_hi), combine_u64(end_lo, end_hi)))
    };
    match h.engine.set_loop_range(range) {
        Ok(()) => {
            h.clear_error();
            0
        }
        Err(err) => {
            h.set_error(&err.to_string());
            -1
        }
    }
}

/// # Safety
/// `handle` must be valid.
#[no_mangle]
pub unsafe extern "C" fn ms_set_track_mute(
    handle: *mut WasmHandle,
    track_index: u32,
    is_muted: u32,
) -> i32 {
    let Some(h) = handle.as_mut() else {
        return -1;
    };
    h.engine.set_track_mute(track_index as usize, is_muted != 0);
    0
}

/// # Safety
/// `handle` must be valid.
#[no_mangle]
pub unsafe extern "C" fn ms_set_track_solo(
    handle: *mut WasmHandle,
    track_index: u32,
    is_solo: u32,
) -> i32 {
    let Some(h) = handle.as_mut() else {
        return -1;
    };
    h.engine.set_track_solo(track_index as usize, is_solo != 0);
    0
}

/// # Safety
/// `handle` must be valid.
#[no_mangle]
pub unsafe extern "C" fn ms_set_metronome(
    handle: *mut WasmHandle,
    is_enabled: u32,
    volume: f32,
) -> i32 {
    let Some(h) = handle.as_mut() else {
        return -1;
    };
    h.engine.set_metronome(is_enabled != 0, volume);
    0
}

/// # Safety
/// `handle` must be valid.
#[no_mangle]
pub unsafe extern "C" fn ms_set_emit_external_midi(
    handle: *mut WasmHandle,
    is_enabled: u32,
) -> i32 {
    let Some(h) = handle.as_mut() else {
        return -1;
    };
    h.engine.set_emit_external_midi(is_enabled != 0);
    0
}

/// # Safety
/// `handle` must be valid.
#[no_mangle]
pub unsafe extern "C" fn ms_set_local_audio_muted(
    handle: *mut WasmHandle,
    is_muted: u32,
) -> i32 {
    let Some(h) = handle.as_mut() else {
        return -1;
    };
    h.engine.set_local_audio_muted(is_muted != 0);
    0
}

/// Renders `frames` stereo samples into internal planar buffers (`ms_left_ptr` / `ms_right_ptr`)
/// and packs any external MIDI packets into `ms_midi_out_ptr` (8 bytes per packet).
///
/// # Safety
/// `handle` must be valid.
#[no_mangle]
pub unsafe extern "C" fn ms_render(handle: *mut WasmHandle, frames: usize) -> i32 {
    let Some(h) = handle.as_mut() else {
        return -1;
    };
    if frames == 0 {
        return 0;
    }
    if h.left.len() < frames {
        h.left.resize(frames, 0.0);
    }
    if h.right.len() < frames {
        h.right.resize(frames, 0.0);
    }
    h.engine
        .render_stereo(&mut h.left[..frames], &mut h.right[..frames]);

    // Pack external MIDI outbox as flat 8-byte records: [sample_offset: u32 LE, status, data1, data2, 0].
    h.midi_out_buf.clear();
    let packets = h.engine.drain_external_midi();
    if !packets.is_empty() {
        h.midi_out_buf.reserve(packets.len() * 8);
        for pkt in packets {
            h.midi_out_buf
                .extend_from_slice(&pkt.sample_offset.to_le_bytes());
            h.midi_out_buf.push(pkt.status);
            h.midi_out_buf.push(pkt.data1);
            h.midi_out_buf.push(pkt.data2);
            h.midi_out_buf.push(0);
        }
    }
    0
}

/// Serializes the current `PlayheadSnapshot` into `ms_result_ptr` / `ms_result_len`.
///
/// # Safety
/// `handle` must be valid.
#[no_mangle]
pub unsafe extern "C" fn ms_snapshot_playhead_json(handle: *mut WasmHandle) -> i32 {
    let Some(h) = handle.as_mut() else {
        return -1;
    };
    let snapshot = h.engine.playhead_snapshot();
    h.set_result_json(&snapshot)
}

/// # Safety
/// `handle` must be valid.
#[no_mangle]
pub unsafe extern "C" fn ms_active_voice_count(handle: *const WasmHandle) -> u32 {
    handle
        .as_ref()
        .map_or(0, |h| h.engine.active_voice_count() as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_c_abi_lifecycle_load_and_render() {
        unsafe {
            let handle = ms_create(48_000);
            assert!(!handle.is_null());

            let score_json = r#"{
                "ppqn": 480,
                "tracks": [{
                    "id": "t0",
                    "name": "Lead",
                    "defaultChannel": 0,
                    "defaultBank": 0,
                    "defaultProgram": 0,
                    "notes": [{
                        "startTick": 0,
                        "durationTicks": 480,
                        "pitch": 69,
                        "velocity": 100,
                        "noteId": "n-a4",
                        "measureId": "m-1"
                    }]
                }]
            }"#;
            let buf = ms_alloc(score_json.len());
            assert!(!buf.is_null());
            ptr::copy_nonoverlapping(score_json.as_ptr(), buf, score_json.len());
            let rc = ms_load_score_json(handle, buf, score_json.len());
            ms_free(buf, score_json.len());
            assert_eq!(rc, 0);

            assert_eq!(ms_play(handle), 0);
            assert_eq!(ms_render(handle, 256), 0);

            let left = slice::from_raw_parts(ms_left_ptr(handle), 256);
            let peak = left.iter().fold(0.0_f32, |acc, &s| acc.max(s.abs()));
            assert!(peak > 0.01);

            assert_eq!(ms_snapshot_playhead_json(handle), 0);
            let snap_bytes = slice::from_raw_parts(ms_result_ptr(handle), ms_result_len(handle));
            let snap_str = std::str::from_utf8(snap_bytes).unwrap();
            assert!(snap_str.contains("\"n-a4\""));

            ms_destroy(handle);
        }
    }

    #[test]
    fn raw_c_abi_registers_and_renders_algorithmic_synth() {
        unsafe {
            let handle = ms_create(44_100);
            assert!(!handle.is_null());

            let id = b"expub/synth/chip-square";
            let patch = br#"{ "version": 1, "name": "Chip Square", "engine": "chiptune", "waveform": "pulse", "dutyCycle": 0.25 }"#;
            let id_buf = ms_alloc(id.len());
            let patch_buf = ms_alloc(patch.len());
            ptr::copy_nonoverlapping(id.as_ptr(), id_buf, id.len());
            ptr::copy_nonoverlapping(patch.as_ptr(), patch_buf, patch.len());
            let rc_reg = ms_register_synth(handle, id_buf, id.len(), patch_buf, patch.len());
            ms_free(id_buf, id.len());
            ms_free(patch_buf, patch.len());
            assert_eq!(rc_reg, 0);

            let res_bytes = slice::from_raw_parts(ms_result_ptr(handle), ms_result_len(handle));
            let res_str = std::str::from_utf8(res_bytes).unwrap();
            assert!(res_str.contains("\"kind\":\"synth\""));

            let score_json = r#"{
                "ppqn": 480,
                "tracks": [{
                    "id": "t0",
                    "name": "Chip",
                    "defaultChannel": 0,
                    "soundFontId": "expub/synth/chip-square",
                    "notes": [{ "startTick": 0, "durationTicks": 480, "pitch": 64, "velocity": 108 }]
                }]
            }"#;
            let s_buf = ms_alloc(score_json.len());
            ptr::copy_nonoverlapping(score_json.as_ptr(), s_buf, score_json.len());
            assert_eq!(ms_load_score_json(handle, s_buf, score_json.len()), 0);
            ms_free(s_buf, score_json.len());

            assert_eq!(ms_play(handle), 0);
            assert_eq!(ms_render(handle, 512), 0);
            let left = slice::from_raw_parts(ms_left_ptr(handle), 512);
            let peak = left.iter().fold(0.0_f32, |acc, &s| acc.max(s.abs()));
            assert!(peak > 0.02, "expected audible synth peak, got {peak}");

            // Also verify live MIDI NoteOn sounds even while transport is paused/stopped!
            assert_eq!(ms_stop(handle), 0);
            let id_live = ms_alloc(id.len());
            ptr::copy_nonoverlapping(id.as_ptr(), id_live, id.len());
            assert_eq!(ms_set_live_soundfont(handle, 0, id_live, id.len()), 0);
            ms_free(id_live, id.len());
            assert_eq!(ms_send_live_midi(handle, 0x90, 60, 110), 0);
            assert_eq!(ms_render(handle, 512), 0);
            let live_left = slice::from_raw_parts(ms_left_ptr(handle), 512);
            let live_peak = live_left.iter().fold(0.0_f32, |acc, &s| acc.max(s.abs()));
            assert!(live_peak > 0.02, "expected audible live MIDI peak, got {live_peak}");
            assert_eq!(ms_send_live_midi(handle, 0x80, 60, 0), 0);

            ms_destroy(handle);
        }
    }
}
