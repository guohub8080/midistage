import { has } from "es-toolkit/compat"
import { isFunction, isNil, isNotNil } from "es-toolkit/predicate"

import { MIDISTAGE_WORKLET_PROCESSOR_NAME } from "../constants.js"

export { MIDISTAGE_WORKLET_PROCESSOR_NAME }

/* eslint-disable max-params -- WebAssembly extern "C" ABI exports take flat scalar parameters */
interface MidiStageWasmExports {
  memory: WebAssembly.Memory
  ms_alloc: (len: number) => number
  ms_free: (ptr: number, len: number) => void
  ms_create: (sampleRate: number) => number
  ms_destroy: (handle: number) => void
  ms_left_ptr: (handle: number) => number
  ms_right_ptr: (handle: number) => number
  ms_result_ptr: (handle: number) => number
  ms_result_len: (handle: number) => number
  ms_error_ptr: (handle: number) => number
  ms_error_len: (handle: number) => number
  ms_midi_out_ptr: (handle: number) => number
  ms_midi_out_len: (handle: number) => number
  ms_load_midi: (handle: number, ptr: number, len: number) => number
  ms_load_score_json: (handle: number, ptr: number, len: number) => number
  ms_load_soundfont_full: (handle: number, ptr: number, len: number) => number
  ms_clear_soundfont_full: (handle: number) => number
  ms_load_soundfont_slot: (
    handle: number,
    bank: number,
    program: number,
    ptr: number,
    len: number,
  ) => number
  ms_unload_soundfont_slot: (handle: number, bank: number, program: number) => number
  ms_load_sample_wav_slot: (
    handle: number,
    bank: number,
    program: number,
    shouldReplace: number,
    configPtr: number,
    configLen: number,
    wavPtr: number,
    wavLen: number,
  ) => number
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
  ms_set_slot_budget: (handle: number, maxSlotCount: number, maxSlotBytes: number) => number
  ms_slot_stats_json: (handle: number) => number
  ms_register_soundfont: (
    handle: number,
    idPtr: number,
    idLen: number,
    sf2Ptr: number,
    sf2Len: number,
  ) => number
  ms_register_sample_wav: (
    handle: number,
    idPtr: number,
    idLen: number,
    shouldReplace: number,
    cfgPtr: number,
    cfgLen: number,
    wavPtr: number,
    wavLen: number,
  ) => number
  ms_register_sample_pcm: (
    handle: number,
    idPtr: number,
    idLen: number,
    shouldReplace: number,
    sampleRate: number,
    channels: number,
    cfgPtr: number,
    cfgLen: number,
    pcmPtr: number,
    pcmByteLen: number,
  ) => number
  ms_register_synth: (
    handle: number,
    idPtr: number,
    idLen: number,
    patchPtr: number,
    patchLen: number,
  ) => number
  ms_has_soundfont: (handle: number, idPtr: number, idLen: number) => number
  ms_unregister_soundfont: (handle: number, idPtr: number, idLen: number) => number
  ms_list_soundfonts_json: (handle: number) => number
  ms_send_live_midi: (handle: number, status: number, data1: number, data2: number) => number
  ms_set_live_soundfont: (handle: number, channel: number, idPtr: number, idLen: number) => number
  ms_play: (handle: number) => number
  ms_pause: (handle: number) => number
  ms_stop: (handle: number) => number
  ms_seek_tick: (handle: number, lo: number, hi: number) => number
  ms_seek_seconds: (handle: number, seconds: number) => number
  ms_seek_bar_beat: (handle: number, bar: number, beat: number) => number
  ms_set_speed_ratio: (handle: number, ratio: number) => number
  ms_set_transpose: (handle: number, semitones: number) => number
  ms_set_loop_range: (
    handle: number,
    isEnabled: number,
    startLo: number,
    startHi: number,
    endLo: number,
    endHi: number,
  ) => number
  ms_set_track_mute: (handle: number, trackIndex: number, isMuted: number) => number
  ms_set_track_solo: (handle: number, trackIndex: number, isSolo: number) => number
  ms_set_metronome: (handle: number, isEnabled: number, volume: number) => number
  ms_set_emit_external_midi: (handle: number, isEnabled: number) => number
  ms_set_local_audio_muted: (handle: number, isMuted: number) => number
  ms_render: (handle: number, frames: number) => number
  ms_snapshot_playhead_json: (handle: number) => number
}
/* eslint-enable max-params */

interface WorkletRpcMessage {
  id: number
  command: string
  payload?: unknown
}

declare class AudioWorkletProcessor {
  readonly port: MessagePort
  constructor(options?: unknown)
  process(inputs: Float32Array[][], outputs: Float32Array[][]): boolean
}

declare const sampleRate: number

// Pure JS UTF-8 encode/decode so AudioWorkletGlobalScope works even when TextEncoder/TextDecoder is absent.
function encodeUtf8(input: string): Uint8Array {
  const bytes: number[] = []
  for (let i = 0; i < input.length; i += 1) {
    let code = input.charCodeAt(i)
    if (code >= 0xd800 && code <= 0xdbff && i + 1 < input.length) {
      const low = input.charCodeAt(i + 1)
      if (low >= 0xdc00 && low <= 0xdfff) {
        code = ((code - 0xd800) << 10) + (low - 0xdc00) + 0x10000
        i += 1
      }
    }
    if (code < 0x80) {
      bytes.push(code)
    } else if (code < 0x800) {
      bytes.push(0xc0 | (code >> 6), 0x80 | (code & 0x3f))
    } else if (code < 0x10000) {
      bytes.push(0xe0 | (code >> 12), 0x80 | ((code >> 6) & 0x3f), 0x80 | (code & 0x3f))
    } else {
      bytes.push(
        0xf0 | (code >> 18),
        0x80 | ((code >> 12) & 0x3f),
        0x80 | ((code >> 6) & 0x3f),
        0x80 | (code & 0x3f),
      )
    }
  }
  return new Uint8Array(bytes)
}

function decodeUtf8(bytes: Uint8Array): string {
  let out = ""
  let i = 0
  while (i < bytes.length) {
    const b0 = bytes[i]
    if (isNil(b0)) {
      break
    }
    if (b0 < 0x80) {
      out += String.fromCharCode(b0)
      i += 1
    } else if ((b0 & 0xe0) === 0xc0 && i + 1 < bytes.length) {
      const b1 = bytes[i + 1]
      if (isNil(b1)) {
        break
      }
      out += String.fromCharCode(((b0 & 0x1f) << 6) | (b1 & 0x3f))
      i += 2
    } else if ((b0 & 0xf0) === 0xe0 && i + 2 < bytes.length) {
      const b1 = bytes[i + 1]
      const b2 = bytes[i + 2]
      if (isNil(b1) || isNil(b2)) {
        break
      }
      out += String.fromCharCode(((b0 & 0x0f) << 12) | ((b1 & 0x3f) << 6) | (b2 & 0x3f))
      i += 3
    } else if ((b0 & 0xf8) === 0xf0 && i + 3 < bytes.length) {
      const b1 = bytes[i + 1]
      const b2 = bytes[i + 2]
      const b3 = bytes[i + 3]
      if (isNil(b1) || isNil(b2) || isNil(b3)) {
        break
      }
      const cp =
        (((b0 & 0x07) << 18) | ((b1 & 0x3f) << 12) | ((b2 & 0x3f) << 6) | (b3 & 0x3f)) - 0x10000
      out += String.fromCharCode(0xd800 + (cp >> 10), 0xdc00 + (cp & 0x3ff))
      i += 4
    } else {
      i += 1
    }
  }
  return out
}

function splitU64(value: number): { lo: number; hi: number } {
  const safe = Math.max(0, Math.floor(value))
  const lo = safe >>> 0
  const hi = Math.floor(safe / 0x1_0000_0000) >>> 0
  return { lo, hi }
}

const BaseWorkletProcessor: typeof AudioWorkletProcessor = has(globalThis, "AudioWorkletProcessor")
  ? (Reflect.get(globalThis, "AudioWorkletProcessor") as typeof AudioWorkletProcessor)
  : (class FallbackBaseProcessor {
      readonly port: MessagePort = void 0 as unknown as MessagePort
      // eslint-disable-next-line max-params -- Web Audio AudioWorkletProcessor.process signature is fixed by spec
      process(_inputs: Float32Array[][], _outputs: Float32Array[][]): boolean {
        return false
      }
    } as unknown as typeof AudioWorkletProcessor)

class MidiStageWorkletProcessor extends BaseWorkletProcessor {
  #wasm: MidiStageWasmExports | undefined = void 0
  #handle = 0
  #isDisposed = false
  #blocksSinceSnapshot = 0

  constructor() {
    super()
    this.port.onmessage = (event: MessageEvent<WorkletRpcMessage>) => {
      void this.#handleMessage(event.data)
    }
    this.port.onmessageerror = () => {
      this.port.postMessage({
        type: "error",
        message: "messageerror on midistage-worklet (worklet side)",
      })
    }
  }

  // eslint-disable-next-line max-params -- Web Audio AudioWorkletProcessor.process signature is fixed by spec
  override process(_inputs: Float32Array[][], outputs: Float32Array[][]): boolean {
    if (this.#isDisposed) {
      return false
    }
    const firstOutput = outputs[0]
    if (isNil(firstOutput)) {
      return true
    }
    const outLeft = firstOutput[0]
    if (isNil(outLeft)) {
      return true
    }
    const outRight = firstOutput[1]
    const frames = outLeft.length

    if (isNil(this.#wasm) || this.#handle === 0) {
      outLeft.fill(0)
      if (isNotNil(outRight)) {
        outRight.fill(0)
      }
      return true
    }

    const rc = this.#wasm.ms_render(this.#handle, frames)
    if (rc !== 0) {
      outLeft.fill(0)
      if (isNotNil(outRight)) {
        outRight.fill(0)
      }
      return true
    }

    // Re-create typed-array views after render so any WASM memory growth never leaves detached views.
    const memoryBuffer = this.#wasm.memory.buffer
    const leftPtr = this.#wasm.ms_left_ptr(this.#handle)
    const rightPtr = this.#wasm.ms_right_ptr(this.#handle)
    const wasmLeft = new Float32Array(memoryBuffer, leftPtr, frames)
    const wasmRight = new Float32Array(memoryBuffer, rightPtr, frames)

    outLeft.set(wasmLeft)
    if (isNotNil(outRight)) {
      outRight.set(wasmRight)
    }

    // Forward packed external MIDI packets if present (8 bytes per packet).
    const midiLen = this.#wasm.ms_midi_out_len(this.#handle)
    if (midiLen > 0) {
      const midiPtr = this.#wasm.ms_midi_out_ptr(this.#handle)
      const packetCopy = new Uint8Array(memoryBuffer, midiPtr, midiLen).slice()
      this.port.postMessage({ type: "midi-out", buffer: packetCopy.buffer }, [packetCopy.buffer])
    }

    // Emit playhead snapshot ~30 Hz (every 12 blocks at 48 kHz / 128 frames).
    this.#blocksSinceSnapshot += 1
    if (this.#blocksSinceSnapshot >= 12) {
      this.#blocksSinceSnapshot = 0
      const snapRc = this.#wasm.ms_snapshot_playhead_json(this.#handle)
      if (snapRc === 0) {
        const json = this.#readResultString()
        this.port.postMessage({ type: "playhead", json })
      }
    }

    return true
  }

  async #handleMessage(msg: WorkletRpcMessage): Promise<void> {
    try {
      const result = await this.#dispatchCommand(msg)
      this.port.postMessage({ type: "reply", id: msg.id, isOk: true, result })
    } catch (error: unknown) {
      const message = error instanceof Error ? error.message : String(error)
      this.port.postMessage({ type: "reply", id: msg.id, isOk: false, error: message })
    }
  }

  async #dispatchCommand(msg: WorkletRpcMessage): Promise<unknown> {
    if (msg.command === "probe") {
      return { isAlive: true, sampleRate }
    }

    if (msg.command === "init-wasm") {
      const payload = msg.payload as { wasmBuffer: ArrayBuffer }
      const instantiated = await WebAssembly.instantiate(payload.wasmBuffer, {})
      const exportsObj = instantiated.instance.exports as unknown as MidiStageWasmExports
      const handle = exportsObj.ms_create(Math.round(sampleRate))
      if (handle === 0) {
        throw new Error(`ms_create failed for sample rate ${sampleRate}`)
      }
      if (isNotNil(this.#wasm) && this.#handle !== 0) {
        this.#wasm.ms_destroy(this.#handle)
      }
      this.#wasm = exportsObj
      this.#handle = handle
      return { sampleRate }
    }

    if (msg.command === "dispose") {
      this.#isDisposed = true
      if (isNotNil(this.#wasm) && this.#handle !== 0) {
        this.#wasm.ms_destroy(this.#handle)
        this.#handle = 0
      }
      this.#wasm = void 0
      return void 0
    }

    const wasm = this.#requireWasm()

    switch (msg.command) {
      case "load-midi": {
        const buffer = (msg.payload as { buffer: ArrayBuffer }).buffer
        const rc = this.#withBytes({
          bytes: new Uint8Array(buffer),
          fn: (args) => wasm.ms_load_midi(this.#handle, args.ptr, args.len),
        })
        this.#assertRc(rc)
        return JSON.parse(this.#readResultString())
      }
      case "load-score": {
        const jsonBytes = encodeUtf8(JSON.stringify(msg.payload))
        const rc = this.#withBytes({
          bytes: jsonBytes,
          fn: (args) => wasm.ms_load_score_json(this.#handle, args.ptr, args.len),
        })
        this.#assertRc(rc)
        return JSON.parse(this.#readResultString())
      }
      case "load-sf2-full": {
        const buffer = (msg.payload as { buffer: ArrayBuffer }).buffer
        const rc = this.#withBytes({
          bytes: new Uint8Array(buffer),
          fn: (args) => wasm.ms_load_soundfont_full(this.#handle, args.ptr, args.len),
        })
        this.#assertRc(rc)
        return rc
      }
      case "clear-sf2-full": {
        this.#assertRc(wasm.ms_clear_soundfont_full(this.#handle))
        return void 0
      }
      case "load-sf2-slot": {
        const payload = msg.payload as { bank: number; program: number; buffer: ArrayBuffer }
        const rc = this.#withBytes({
          bytes: new Uint8Array(payload.buffer),
          fn: (args) =>
            wasm.ms_load_soundfont_slot(
              this.#handle,
              payload.bank,
              payload.program,
              args.ptr,
              args.len,
            ),
        })
        this.#assertRc(rc)
        return void 0
      }
      case "unload-sf2-slot": {
        const payload = msg.payload as { bank: number; program: number }
        this.#assertRc(wasm.ms_unload_soundfont_slot(this.#handle, payload.bank, payload.program))
        return void 0
      }
      case "load-sample-wav-slot": {
        const payload = msg.payload as {
          bank: number
          program: number
          shouldReplaceSlot: boolean
          configJson: string
          buffer: ArrayBuffer
        }
        const cfgBytes = payload.configJson.length > 0 ? encodeUtf8(payload.configJson) : new Uint8Array(0)
        const rc = this.#withTwoBytes({
          first: cfgBytes,
          second: new Uint8Array(payload.buffer),
          fn: (slices) =>
            wasm.ms_load_sample_wav_slot(
              this.#handle,
              payload.bank,
              payload.program,
              payload.shouldReplaceSlot ? 1 : 0,
              slices.firstPtr,
              slices.firstLen,
              slices.secondPtr,
              slices.secondLen,
            ),
        })
        this.#assertRc(rc)
        return void 0
      }
      case "load-sample-pcm-slot": {
        const payload = msg.payload as {
          bank: number
          program: number
          shouldReplaceSlot: boolean
          sampleRate: number
          channels: number
          configJson: string
          buffer: ArrayBuffer
        }
        const cfgBytes = payload.configJson.length > 0 ? encodeUtf8(payload.configJson) : new Uint8Array(0)
        const rc = this.#withTwoBytes({
          first: cfgBytes,
          second: new Uint8Array(payload.buffer),
          fn: (slices) =>
            wasm.ms_load_sample_pcm_slot(
              this.#handle,
              payload.bank,
              payload.program,
              payload.shouldReplaceSlot ? 1 : 0,
              payload.sampleRate,
              payload.channels,
              slices.firstPtr,
              slices.firstLen,
              slices.secondPtr,
              slices.secondLen,
            ),
        })
        this.#assertRc(rc)
        return void 0
      }
      case "unload-sample-slot": {
        const payload = msg.payload as { bank: number; program: number }
        this.#assertRc(wasm.ms_unload_sample_slot(this.#handle, payload.bank, payload.program))
        return void 0
      }
      case "set-slot-budget": {
        const payload = msg.payload as { maxSlotCount: number; maxSlotBytes: number }
        this.#assertRc(
          wasm.ms_set_slot_budget(this.#handle, payload.maxSlotCount, payload.maxSlotBytes),
        )
        return void 0
      }
      case "get-slot-stats": {
        this.#assertRc(wasm.ms_slot_stats_json(this.#handle))
        return JSON.parse(this.#readResultString())
      }
      case "register-soundfont": {
        const payload = msg.payload as { id: string; buffer: ArrayBuffer }
        const idBytes = encodeUtf8(payload.id)
        const rc = this.#withTwoBytes({
          first: idBytes,
          second: new Uint8Array(payload.buffer),
          fn: (slices) =>
            wasm.ms_register_soundfont(
              this.#handle,
              slices.firstPtr,
              slices.firstLen,
              slices.secondPtr,
              slices.secondLen,
            ),
        })
        this.#assertRc(rc)
        return JSON.parse(this.#readResultString())
      }
      case "register-sample-wav": {
        const payload = msg.payload as {
          id: string
          shouldReplace: boolean
          configJson: string
          buffer: ArrayBuffer
        }
        const idBytes = encodeUtf8(payload.id)
        const cfgBytes = payload.configJson.length > 0 ? encodeUtf8(payload.configJson) : new Uint8Array(0)
        const rc = this.#withThreeBytes({
          first: idBytes,
          second: cfgBytes,
          third: new Uint8Array(payload.buffer),
          fn: (s) =>
            wasm.ms_register_sample_wav(
              this.#handle,
              s.firstPtr,
              s.firstLen,
              payload.shouldReplace ? 1 : 0,
              s.secondPtr,
              s.secondLen,
              s.thirdPtr,
              s.thirdLen,
            ),
        })
        this.#assertRc(rc)
        return JSON.parse(this.#readResultString())
      }
      case "register-sample-pcm": {
        const payload = msg.payload as {
          id: string
          shouldReplace: boolean
          sampleRate: number
          channels: number
          configJson: string
          buffer: ArrayBuffer
        }
        const idBytes = encodeUtf8(payload.id)
        const cfgBytes = payload.configJson.length > 0 ? encodeUtf8(payload.configJson) : new Uint8Array(0)
        const rc = this.#withThreeBytes({
          first: idBytes,
          second: cfgBytes,
          third: new Uint8Array(payload.buffer),
          fn: (s) =>
            wasm.ms_register_sample_pcm(
              this.#handle,
              s.firstPtr,
              s.firstLen,
              payload.shouldReplace ? 1 : 0,
              payload.sampleRate,
              payload.channels,
              s.secondPtr,
              s.secondLen,
              s.thirdPtr,
              s.thirdLen,
            ),
        })
        this.#assertRc(rc)
        return JSON.parse(this.#readResultString())
      }
      case "register-synth": {
        const payload = msg.payload as { id: string; buffer: ArrayBuffer }
        const idBytes = encodeUtf8(payload.id)
        const patchBytes = new Uint8Array(payload.buffer)
        const rc = this.#withTwoBytes({
          first: idBytes,
          second: patchBytes,
          fn: (s) =>
            wasm.ms_register_synth(
              this.#handle,
              s.firstPtr,
              s.firstLen,
              s.secondPtr,
              s.secondLen,
            ),
        })
        this.#assertRc(rc)
        return JSON.parse(this.#readResultString())
      }
      case "has-soundfont": {
        const idBytes = encodeUtf8((msg.payload as { id: string }).id)
        const rc = this.#withBytes({
          bytes: idBytes,
          fn: (s) => wasm.ms_has_soundfont(this.#handle, s.ptr, s.len),
        })
        return rc === 1
      }
      case "unregister-soundfont": {
        const idBytes = encodeUtf8((msg.payload as { id: string }).id)
        const rc = this.#withBytes({
          bytes: idBytes,
          fn: (s) => wasm.ms_unregister_soundfont(this.#handle, s.ptr, s.len),
        })
        this.#assertRc(rc)
        return void 0
      }
      case "list-soundfonts": {
        this.#assertRc(wasm.ms_list_soundfonts_json(this.#handle))
        return JSON.parse(this.#readResultString())
      }
      case "send-live-midi": {
        const payload = msg.payload as { status: number; data1: number; data2: number }
        this.#assertRc(
          wasm.ms_send_live_midi(this.#handle, payload.status, payload.data1, payload.data2),
        )
        return void 0
      }
      case "set-live-soundfont": {
        const payload = msg.payload as { channel: number; id: string }
        const idBytes = payload.id.length > 0 ? encodeUtf8(payload.id) : new Uint8Array(0)
        const rc = this.#withBytes({
          bytes: idBytes,
          fn: (s) => wasm.ms_set_live_soundfont(this.#handle, payload.channel, s.ptr, s.len),
        })
        this.#assertRc(rc)
        return void 0
      }
      case "play":
        this.#assertRc(wasm.ms_play(this.#handle))
        return void 0
      case "pause":
        this.#assertRc(wasm.ms_pause(this.#handle))
        return void 0
      case "stop":
        this.#assertRc(wasm.ms_stop(this.#handle))
        return void 0
      case "seek-tick": {
        const parts = splitU64((msg.payload as { tick: number }).tick)
        this.#assertRc(wasm.ms_seek_tick(this.#handle, parts.lo, parts.hi))
        return void 0
      }
      case "seek-seconds": {
        this.#assertRc(wasm.ms_seek_seconds(this.#handle, (msg.payload as { seconds: number }).seconds))
        return void 0
      }
      case "seek-bar-beat": {
        const payload = msg.payload as { bar: number; beat: number }
        this.#assertRc(wasm.ms_seek_bar_beat(this.#handle, payload.bar, payload.beat))
        return void 0
      }
      case "set-speed-ratio": {
        this.#assertRc(wasm.ms_set_speed_ratio(this.#handle, (msg.payload as { ratio: number }).ratio))
        return void 0
      }
      case "set-transpose": {
        this.#assertRc(
          wasm.ms_set_transpose(this.#handle, (msg.payload as { semitones: number }).semitones),
        )
        return void 0
      }
      case "set-loop-range": {
        const payload = msg.payload as
          | { isEnabled: false }
          | { isEnabled: true; startTick: number; endTick: number }
        if (!payload.isEnabled) {
          this.#assertRc(wasm.ms_set_loop_range(this.#handle, 0, 0, 0, 0, 0))
          return void 0
        }
        const s = splitU64(payload.startTick)
        const e = splitU64(payload.endTick)
        this.#assertRc(wasm.ms_set_loop_range(this.#handle, 1, s.lo, s.hi, e.lo, e.hi))
        return void 0
      }
      case "set-track-mute": {
        const payload = msg.payload as { trackIndex: number; isMuted: boolean }
        this.#assertRc(
          wasm.ms_set_track_mute(this.#handle, payload.trackIndex, payload.isMuted ? 1 : 0),
        )
        return void 0
      }
      case "set-track-solo": {
        const payload = msg.payload as { trackIndex: number; isSolo: boolean }
        this.#assertRc(
          wasm.ms_set_track_solo(this.#handle, payload.trackIndex, payload.isSolo ? 1 : 0),
        )
        return void 0
      }
      case "set-metronome": {
        const payload = msg.payload as { isEnabled: boolean; volume: number }
        this.#assertRc(
          wasm.ms_set_metronome(this.#handle, payload.isEnabled ? 1 : 0, payload.volume),
        )
        return void 0
      }
      case "set-emit-external-midi": {
        const payload = msg.payload as { isEnabled: boolean }
        this.#assertRc(wasm.ms_set_emit_external_midi(this.#handle, payload.isEnabled ? 1 : 0))
        return void 0
      }
      case "set-local-audio-muted": {
        const payload = msg.payload as { isMuted: boolean }
        this.#assertRc(wasm.ms_set_local_audio_muted(this.#handle, payload.isMuted ? 1 : 0))
        return void 0
      }
      case "get-playhead": {
        this.#assertRc(wasm.ms_snapshot_playhead_json(this.#handle))
        return JSON.parse(this.#readResultString())
      }
      default:
        throw new Error(`unknown worklet command: ${msg.command}`)
    }
  }

  #requireWasm(): MidiStageWasmExports {
    if (isNil(this.#wasm) || this.#handle === 0) {
      throw new Error("midistage WASM engine is not initialized")
    }
    return this.#wasm
  }

  #withBytes(args: {
    bytes: Uint8Array
    fn: (slice: { ptr: number; len: number }) => number
  }): number {
    const wasm = this.#requireWasm()
    const len = args.bytes.byteLength
    const ptr = len > 0 ? wasm.ms_alloc(len) : 0
    if (len > 0 && ptr === 0) {
      throw new Error(`WASM allocation failed for ${len} bytes`)
    }
    try {
      if (len > 0) {
        new Uint8Array(wasm.memory.buffer, ptr, len).set(args.bytes)
      }
      return args.fn({ ptr, len })
    } finally {
      if (len > 0 && ptr !== 0) {
        wasm.ms_free(ptr, len)
      }
    }
  }

  #withTwoBytes(args: {
    first: Uint8Array
    second: Uint8Array
    fn: (slices: {
      firstPtr: number
      firstLen: number
      secondPtr: number
      secondLen: number
    }) => number
  }): number {
    const wasm = this.#requireWasm()
    const firstLen = args.first.byteLength
    const secondLen = args.second.byteLength
    const firstPtr = firstLen > 0 ? wasm.ms_alloc(firstLen) : 0
    if (firstLen > 0 && firstPtr === 0) {
      throw new Error(`WASM allocation failed for ${firstLen} bytes`)
    }
    let secondPtr = 0
    try {
      if (secondLen > 0) {
        secondPtr = wasm.ms_alloc(secondLen)
        if (secondPtr === 0) {
          throw new Error(`WASM allocation failed for ${secondLen} bytes`)
        }
      }
      if (firstLen > 0) {
        new Uint8Array(wasm.memory.buffer, firstPtr, firstLen).set(args.first)
      }
      if (secondLen > 0) {
        new Uint8Array(wasm.memory.buffer, secondPtr, secondLen).set(args.second)
      }
      return args.fn({ firstPtr, firstLen, secondPtr, secondLen })
    } finally {
      if (secondLen > 0 && secondPtr !== 0) {
        wasm.ms_free(secondPtr, secondLen)
      }
      if (firstLen > 0 && firstPtr !== 0) {
        wasm.ms_free(firstPtr, firstLen)
      }
    }
  }

  #withThreeBytes(args: {
    first: Uint8Array
    second: Uint8Array
    third: Uint8Array
    fn: (slices: {
      firstPtr: number
      firstLen: number
      secondPtr: number
      secondLen: number
      thirdPtr: number
      thirdLen: number
    }) => number
  }): number {
    const wasm = this.#requireWasm()
    const firstLen = args.first.byteLength
    const secondLen = args.second.byteLength
    const thirdLen = args.third.byteLength
    const firstPtr = firstLen > 0 ? wasm.ms_alloc(firstLen) : 0
    if (firstLen > 0 && firstPtr === 0) {
      throw new Error(`WASM allocation failed for ${firstLen} bytes`)
    }
    let secondPtr = 0
    let thirdPtr = 0
    try {
      if (secondLen > 0) {
        secondPtr = wasm.ms_alloc(secondLen)
        if (secondPtr === 0) {
          throw new Error(`WASM allocation failed for ${secondLen} bytes`)
        }
      }
      if (thirdLen > 0) {
        thirdPtr = wasm.ms_alloc(thirdLen)
        if (thirdPtr === 0) {
          throw new Error(`WASM allocation failed for ${thirdLen} bytes`)
        }
      }
      if (firstLen > 0) {
        new Uint8Array(wasm.memory.buffer, firstPtr, firstLen).set(args.first)
      }
      if (secondLen > 0) {
        new Uint8Array(wasm.memory.buffer, secondPtr, secondLen).set(args.second)
      }
      if (thirdLen > 0) {
        new Uint8Array(wasm.memory.buffer, thirdPtr, thirdLen).set(args.third)
      }
      return args.fn({ firstPtr, firstLen, secondPtr, secondLen, thirdPtr, thirdLen })
    } finally {
      if (thirdLen > 0 && thirdPtr !== 0) {
        wasm.ms_free(thirdPtr, thirdLen)
      }
      if (secondLen > 0 && secondPtr !== 0) {
        wasm.ms_free(secondPtr, secondLen)
      }
      if (firstLen > 0 && firstPtr !== 0) {
        wasm.ms_free(firstPtr, firstLen)
      }
    }
  }

  #assertRc(rc: number): void {
    if (rc < 0) {
      const wasm = this.#requireWasm()
      const errLen = wasm.ms_error_len(this.#handle)
      if (errLen > 0) {
        const errPtr = wasm.ms_error_ptr(this.#handle)
        const errBytes = new Uint8Array(wasm.memory.buffer, errPtr, errLen)
        throw new Error(decodeUtf8(errBytes))
      }
      throw new Error(`WASM call failed with code ${rc}`)
    }
  }

  #readResultString(): string {
    const wasm = this.#requireWasm()
    const len = wasm.ms_result_len(this.#handle)
    if (len === 0) {
      return "{}"
    }
    const ptr = wasm.ms_result_ptr(this.#handle)
    return decodeUtf8(new Uint8Array(wasm.memory.buffer, ptr, len))
  }
}

if (has(globalThis, "registerProcessor")) {
  const regFn = Reflect.get(globalThis, "registerProcessor")
  if (isFunction(regFn)) {
    regFn(MIDISTAGE_WORKLET_PROCESSOR_NAME, MidiStageWorkletProcessor)
  }
}
