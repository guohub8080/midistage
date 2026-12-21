import fs from "node:fs"
import path from "node:path"
import { fileURLToPath } from "node:url"
import { defaultTo } from "es-toolkit/compat"
import { describe, expect, it } from "vitest"

import { BUILTIN_SYNTH_PRESETS } from "../src/builtins.js"

/* eslint-disable max-params -- WebAssembly extern "C" ABI exports take flat scalar parameters */
interface RawWasmExports {
  memory: WebAssembly.Memory
  ms_alloc: (len: number) => number
  ms_free: (ptr: number, len: number) => void
  ms_create: (sampleRate: number) => number
  ms_destroy: (handle: number) => void
  ms_left_ptr: (handle: number) => number
  ms_right_ptr: (handle: number) => number
  ms_result_ptr: (handle: number) => number
  ms_result_len: (handle: number) => number
  ms_midi_out_ptr: (handle: number) => number
  ms_midi_out_len: (handle: number) => number
  ms_load_score_json: (handle: number, ptr: number, len: number) => number
  ms_load_sample_pcm_slot: (
    handle: number,
    bank: number,
    program: number,
    shouldReplace: number,
    sampleRate: number,
    channels: number,
    configPtr: number,
    configLen: number,
    pcmPtr: number,
    pcmByteLen: number,
  ) => number
  ms_unload_sample_slot: (handle: number, bank: number, program: number) => number
  ms_register_soundfont: (
    handle: number,
    idPtr: number,
    idLen: number,
    sf2Ptr: number,
    sf2Len: number,
  ) => number
  ms_register_sample_pcm: (
    handle: number,
    idPtr: number,
    idLen: number,
    shouldReplace: number,
    sampleRate: number,
    channels: number,
    configPtr: number,
    configLen: number,
    pcmPtr: number,
    pcmByteLen: number,
  ) => number
  ms_has_soundfont: (handle: number, idPtr: number, idLen: number) => number
  ms_unregister_soundfont: (handle: number, idPtr: number, idLen: number) => number
  ms_list_soundfonts_json: (handle: number) => number
  ms_set_transpose: (handle: number, semitones: number) => number
  ms_set_emit_external_midi: (handle: number, isEnabled: number) => number
  ms_set_local_audio_muted: (handle: number, isMuted: number) => number
  ms_set_live_soundfont: (handle: number, channel: number, idPtr: number, idLen: number) => number
  ms_send_live_midi: (handle: number, status: number, data1: number, data2: number) => number
  ms_play: (handle: number) => number
  ms_stop: (handle: number) => number
  ms_render: (handle: number, frames: number) => number
  ms_snapshot_playhead_json: (handle: number) => number
}
/* eslint-enable max-params */

describe("compiled midistage_wasm.wasm end-to-end", () => {
  it("instantiates with zero JS glue imports, renders audible PCM, and enforces drum transpose exemption", async () => {
    const testDir = path.dirname(fileURLToPath(import.meta.url))
    const wasmPath = path.resolve(testDir, "..", "dist", "wasm", "midistage_wasm.wasm")
    expect(fs.existsSync(wasmPath)).toBe(true)

    const wasmBytes = fs.readFileSync(wasmPath)
    // Passing empty imports `{}` proves zero wasm-bindgen / zero browser global glue dependency.
    const instantiated = await WebAssembly.instantiate(wasmBytes, {})
    const wasm = instantiated.instance.exports as unknown as RawWasmExports

    const handle = wasm.ms_create(48_000)
    expect(handle).toBeGreaterThan(0)

    try {
      const scoreJson = JSON.stringify({
        ppqn: 480,
        timeSignatures: [
          { tick: 0, numerator: 4, denominator: 4 },
          { tick: 1920, numerator: 7, denominator: 8 },
        ],
        tempoEvents: [
          { tick: 0, bpm: 120, curve: "linear_bpm" },
          { tick: 1920, bpm: 120, curve: "step" },
        ],
        tracks: [
          {
            id: "piano",
            name: "Piano",
            defaultChannel: 0,
            defaultBank: 0,
            defaultProgram: 0,
            notes: [
              {
                startTick: 0,
                durationTicks: 480,
                pitch: 60,
                velocity: 100,
                noteId: "piano-c4",
                measureId: "bar-1",
              },
            ],
          },
          {
            id: "drums",
            name: "Drums",
            defaultChannel: 9,
            defaultBank: 128,
            defaultProgram: 0,
            notes: [
              {
                startTick: 0,
                durationTicks: 240,
                pitch: 36,
                velocity: 110,
                channel: 9,
                noteId: "kick-1",
                measureId: "bar-1",
              },
            ],
          },
        ],
      })

      const payload = new TextEncoder().encode(scoreJson)
      const ptr = wasm.ms_alloc(payload.byteLength)
      expect(ptr).toBeGreaterThan(0)
      new Uint8Array(wasm.memory.buffer, ptr, payload.byteLength).set(payload)
      const loadRc = wasm.ms_load_score_json(handle, ptr, payload.byteLength)
      wasm.ms_free(ptr, payload.byteLength)
      expect(loadRc).toBe(0)

      expect(wasm.ms_set_emit_external_midi(handle, 1)).toBe(0)
      expect(wasm.ms_set_transpose(handle, 5)).toBe(0)
      expect(wasm.ms_play(handle)).toBe(0)
      expect(wasm.ms_render(handle, 256)).toBe(0)

      // Verify audible, finite stereo output from 0 KB built-in fallback synth.
      const left = new Float32Array(wasm.memory.buffer, wasm.ms_left_ptr(handle), 256)
      const right = new Float32Array(wasm.memory.buffer, wasm.ms_right_ptr(handle), 256)
      let peak = 0
      for (let i = 0; i < 256; i += 1) {
        const l = defaultTo(left[i], 0)
        const r = defaultTo(right[i], 0)
        expect(Number.isFinite(l)).toBe(true)
        expect(Number.isFinite(r)).toBe(true)
        peak = Math.max(peak, Math.abs(l), Math.abs(r))
      }
      expect(peak).toBeGreaterThan(0.01)

      // Verify packed external MIDI outbox: piano transposed 60 -> 65, drums (ch9) stay 36.
      const midiLen = wasm.ms_midi_out_len(handle)
      expect(midiLen).toBeGreaterThanOrEqual(16)
      const midiBytes = new Uint8Array(wasm.memory.buffer, wasm.ms_midi_out_ptr(handle), midiLen)
      const noteOns: Array<{ status: number; pitch: number }> = []
      for (let off = 0; off + 8 <= midiBytes.byteLength; off += 8) {
        const status = defaultTo(midiBytes[off + 4], 0)
        const pitch = defaultTo(midiBytes[off + 5], 0)
        if ((status & 0xf0) === 0x90) {
          noteOns.push({ status, pitch })
        }
      }
      expect(noteOns).toContainEqual({ status: 0x90, pitch: 65 })
      expect(noteOns).toContainEqual({ status: 0x99, pitch: 36 })

      // Verify playhead snapshot carries active note IDs and measure ID.
      expect(wasm.ms_snapshot_playhead_json(handle)).toBe(0)
      const resBytes = new Uint8Array(
        wasm.memory.buffer,
        wasm.ms_result_ptr(handle),
        wasm.ms_result_len(handle),
      )
      const snap = JSON.parse(new TextDecoder().decode(resBytes)) as {
        isPlaying: boolean
        activeNoteIds: string[]
        activeMeasureId?: string
      }
      expect(snap.isPlaying).toBe(true)
      expect(snap.activeNoteIds).toContain("piano-c4")
      expect(snap.activeMeasureId).toBe("bar-1")

      // Hot-mount a custom PCM sampler onto Piano (0:0) with rootPitch=60 and render pitch-shifted audio!
      const sampleFrames = 2400
      const sampleI16 = new Int16Array(sampleFrames)
      for (let i = 0; i < sampleFrames; i += 1) {
        sampleI16[i] = Math.round(Math.sin((i * 2 * Math.PI * 261.63) / 48_000) * 24_000)
      }
      const cfgBytes = new TextEncoder().encode(
        JSON.stringify({ rootPitch: 60, loopMode: "sustain_loop", loopStart: 64, loopEnd: 2300 }),
      )
      const cfgPtr = wasm.ms_alloc(cfgBytes.byteLength)
      const pcmBytes = new Uint8Array(sampleI16.buffer)
      const pcmPtr = wasm.ms_alloc(pcmBytes.byteLength)
      new Uint8Array(wasm.memory.buffer, cfgPtr, cfgBytes.byteLength).set(cfgBytes)
      new Uint8Array(wasm.memory.buffer, pcmPtr, pcmBytes.byteLength).set(pcmBytes)
      const samplerRc = wasm.ms_load_sample_pcm_slot(
        handle,
        0,
        0,
        1,
        48_000,
        1,
        cfgPtr,
        cfgBytes.byteLength,
        pcmPtr,
        pcmBytes.byteLength,
      )
      wasm.ms_free(pcmPtr, pcmBytes.byteLength)
      wasm.ms_free(cfgPtr, cfgBytes.byteLength)
      expect(samplerRc).toBe(0)

      expect(wasm.ms_render(handle, 256)).toBe(0)
      const samplerOut = new Float32Array(wasm.memory.buffer, wasm.ms_left_ptr(handle), 256)
      let samplerPeak = 0
      for (let i = 0; i < 256; i += 1) {
        samplerPeak = Math.max(samplerPeak, Math.abs(defaultTo(samplerOut[i], 0)))
      }
      expect(samplerPeak).toBeGreaterThan(0.01)
      expect(wasm.ms_unload_sample_slot(handle, 0, 0)).toBe(0)

      // Verify ms_set_local_audio_muted silences PCM while preserving playhead & MIDI OUT packets.
      expect(wasm.ms_stop(handle)).toBe(0)
      expect(wasm.ms_set_local_audio_muted(handle, 1)).toBe(0)
      expect(wasm.ms_play(handle)).toBe(0)
      expect(wasm.ms_render(handle, 256)).toBe(0)
      const mutedLeft = new Float32Array(wasm.memory.buffer, wasm.ms_left_ptr(handle), 256)
      const mutedRight = new Float32Array(wasm.memory.buffer, wasm.ms_right_ptr(handle), 256)
      let mutedPeak = 0
      for (let i = 0; i < 256; i += 1) {
        mutedPeak = Math.max(
          mutedPeak,
          Math.abs(defaultTo(mutedLeft[i], 0)),
          Math.abs(defaultTo(mutedRight[i], 0)),
        )
      }
      expect(mutedPeak).toBe(0)
      expect(wasm.ms_midi_out_len(handle)).toBeGreaterThanOrEqual(16)
      expect(wasm.ms_set_local_audio_muted(handle, 0)).toBe(0)
    } finally {
      wasm.ms_destroy(handle)
    }
  })

  it("supports named SoundFont/Sampler registry IDs and mixes them per-track in compiled WASM", async () => {
    const testDir = path.dirname(fileURLToPath(import.meta.url))
    const wasmPath = path.resolve(testDir, "..", "dist", "wasm", "midistage_wasm.wasm")
    const wasmBytes = fs.readFileSync(wasmPath)
    const instantiated = await WebAssembly.instantiate(wasmBytes, {})
    const wasm = instantiated.instance.exports as unknown as RawWasmExports

    const handle = wasm.ms_create(48_000)
    expect(handle).toBeGreaterThan(0)

    const encoder = new TextEncoder()
    const decoder = new TextDecoder()

    const writeBytes = (bytes: Uint8Array): { ptr: number; len: number } => {
      const ptr = wasm.ms_alloc(bytes.byteLength)
      new Uint8Array(wasm.memory.buffer, ptr, bytes.byteLength).set(bytes)
      return { ptr, len: bytes.byteLength }
    }

    try {
      // 1. Register a named sampler ("guohub/guzheng-solo") into the shared WASM registry.
      const idBytes = encoder.encode("guohub/guzheng-solo")
      const cfgBytes = encoder.encode(
        JSON.stringify({ rootPitch: 60, loopMode: "sustain_loop", loopStart: 64, loopEnd: 2300 }),
      )
      const pcmI16 = new Int16Array(2400)
      for (let i = 0; i < pcmI16.length; i += 1) {
        pcmI16[i] = Math.round(Math.sin((i * 2 * Math.PI * 392.0) / 48_000) * 26_000)
      }
      const idMem = writeBytes(idBytes)
      const cfgMem = writeBytes(cfgBytes)
      const pcmMem = writeBytes(new Uint8Array(pcmI16.buffer))

      const regRc = wasm.ms_register_sample_pcm(
        handle,
        idMem.ptr,
        idMem.len,
        1,
        48_000,
        1,
        cfgMem.ptr,
        cfgMem.len,
        pcmMem.ptr,
        pcmMem.len,
      )
      wasm.ms_free(pcmMem.ptr, pcmMem.len)
      wasm.ms_free(cfgMem.ptr, cfgMem.len)
      expect(regRc).toBe(0)

      expect(wasm.ms_has_soundfont(handle, idMem.ptr, idMem.len)).toBe(1)

      expect(wasm.ms_list_soundfonts_json(handle)).toBe(0)
      const listJson = decoder.decode(
        new Uint8Array(wasm.memory.buffer, wasm.ms_result_ptr(handle), wasm.ms_result_len(handle)),
      )
      const list = JSON.parse(listJson) as Array<{ id: string; kind: string }>
      expect(list.some((item) => item.id === "guohub/guzheng-solo" && item.kind === "sampler")).toBe(
        true,
      )

      // 2. Load a score referencing both the registered sampler ID and an unregistered SF2 ID.
      const scoreJson = JSON.stringify({
        ppqn: 480,
        timeSignatures: [{ tick: 0, numerator: 4, denominator: 4 }],
        tempoEvents: [{ tick: 0, bpm: 120, curve: "step" }],
        tracks: [
          {
            id: "t-guzheng",
            name: "Guzheng",
            defaultChannel: 0,
            soundFontId: "guohub/guzheng-solo",
            notes: [{ startTick: 0, durationTicks: 480, pitch: 64, velocity: 100 }],
          },
          {
            id: "t-piano",
            name: "Piano",
            defaultChannel: 1,
            soundFontId: "guohub/missing-piano",
            notes: [{ startTick: 0, durationTicks: 480, pitch: 60, velocity: 100 }],
          },
        ],
      })
      const scoreMem = writeBytes(encoder.encode(scoreJson))
      const loadRc = wasm.ms_load_score_json(handle, scoreMem.ptr, scoreMem.len)
      wasm.ms_free(scoreMem.ptr, scoreMem.len)
      expect(loadRc).toBe(0)

      const summaryJson = decoder.decode(
        new Uint8Array(wasm.memory.buffer, wasm.ms_result_ptr(handle), wasm.ms_result_len(handle)),
      )
      const summary = JSON.parse(summaryJson) as {
        requiredSoundFonts: string[]
        missingSoundFonts: string[]
      }
      expect(summary.requiredSoundFonts).toEqual(["guohub/guzheng-solo", "guohub/missing-piano"])
      expect(summary.missingSoundFonts).toEqual(["guohub/missing-piano"])

      // 3. Render audio and confirm finite audible PCM.
      expect(wasm.ms_play(handle)).toBe(0)
      expect(wasm.ms_render(handle, 256)).toBe(0)
      const left = new Float32Array(wasm.memory.buffer, wasm.ms_left_ptr(handle), 256)
      let peak = 0
      for (let i = 0; i < 256; i += 1) {
        peak = Math.max(peak, Math.abs(defaultTo(left[i], 0)))
      }
      expect(peak).toBeGreaterThan(0.01)

      // 4. Unregister named sampler cleanly.
      expect(wasm.ms_unregister_soundfont(handle, idMem.ptr, idMem.len)).toBe(0)
      expect(wasm.ms_has_soundfont(handle, idMem.ptr, idMem.len)).toBe(0)
      wasm.ms_free(idMem.ptr, idMem.len)
    } finally {
      wasm.ms_destroy(handle)
    }
  })

  it("ships all 24 zero-config built-in midistage/* synth IDs ready to play in compiled WASM", async () => {
    const testDir = path.dirname(fileURLToPath(import.meta.url))
    const wasmPath = path.resolve(testDir, "..", "dist", "wasm", "midistage_wasm.wasm")
    const wasmBytes = fs.readFileSync(wasmPath)
    const instantiated = await WebAssembly.instantiate(wasmBytes, {})
    const wasm = instantiated.instance.exports as unknown as RawWasmExports

    expect(BUILTIN_SYNTH_PRESETS.length).toBe(24)
    const handle = wasm.ms_create(48_000)
    expect(handle).toBeGreaterThan(0)
    const encoder = new TextEncoder()

    try {
      for (const preset of BUILTIN_SYNTH_PRESETS) {
        const idBytes = encoder.encode(preset.id)
        const idPtr = wasm.ms_alloc(idBytes.byteLength)
        new Uint8Array(wasm.memory.buffer, idPtr, idBytes.byteLength).set(idBytes)

        expect(wasm.ms_has_soundfont(handle, idPtr, idBytes.byteLength)).toBe(1)

        const ch = preset.engine === "drum_kit" ? 9 : 0
        const note = preset.engine === "drum_kit" ? 36 : 60
        expect(wasm.ms_set_live_soundfont(handle, ch, idPtr, idBytes.byteLength)).toBe(0)
        wasm.ms_free(idPtr, idBytes.byteLength)

        expect(wasm.ms_send_live_midi(handle, 0x90 | ch, note, 110)).toBe(0)
        let peak = 0
        for (let b = 0; b < 4; b += 1) {
          expect(wasm.ms_render(handle, 256)).toBe(0)
          const left = new Float32Array(wasm.memory.buffer, wasm.ms_left_ptr(handle), 256)
          const right = new Float32Array(wasm.memory.buffer, wasm.ms_right_ptr(handle), 256)
          for (let i = 0; i < 256; i += 1) {
            const l = defaultTo(left[i], 0)
            const r = defaultTo(right[i], 0)
            expect(Number.isFinite(l)).toBe(true)
            expect(Number.isFinite(r)).toBe(true)
            peak = Math.max(peak, Math.abs(l), Math.abs(r))
          }
        }
        expect(peak).toBeGreaterThan(0.01)
        expect(wasm.ms_send_live_midi(handle, 0x80 | ch, note, 0)).toBe(0)
      }
    } finally {
      wasm.ms_destroy(handle)
    }
  })
})
