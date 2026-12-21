import { defaultTo, has } from "es-toolkit/compat"
import { isFunction, isNil, isNotNil, isString } from "es-toolkit/predicate"

import { createDeferred, toErrorMessage } from "../runtime.js"
import type { Deferred } from "../runtime.js"
import type {
  BarBeatTarget,
  LiveMidiMessage,
  LiveSoundFontBindingOptions,
  LoadSummary,
  LoopRangeOptions,
  MetronomeOptions,
  PlaybackScore,
  PlayheadListener,
  PlayheadSnapshot,
  RegisteredSoundFontInfo,
  SampleZoneConfig,
  SampleZoneLoadOptions,
  SlotBudgetOptions,
  SlotMemoryStats,
  SoundFontSlotTarget,
  TrackMuteOptions,
  TrackSoloOptions,
  WebPlayerOptions,
} from "../types.js"
import { MIDISTAGE_WORKLET_PROCESSOR_NAME } from "../constants.js"

// Injected at build time by tsup (`tsup.config.mjs`) with the minified `dist/worklet.js` source.
// Eliminates cross-origin / 404 failures for `worklet.js` inside ExPubBook standalone & remote bundles.
declare const __MIDISTAGE_INLINE_WORKLET_CODE__: string | undefined

const DEFAULT_PROBE_TIMEOUT_MS = 3000

interface WorkletIncomingMessage {
  type: string
  id?: number
  isOk?: boolean
  result?: unknown
  error?: string
  json?: string
  buffer?: ArrayBuffer
  message?: string
}

export interface WebWasmBackendInitOptions extends WebPlayerOptions {
  onMidiOutBatch?: (buffer: ArrayBuffer) => void
}

/**
 * Single-thread WASM AudioWorklet backend using only `MessagePort` + Transferable `ArrayBuffer`.
 * Requires no COOP/COEP cross-origin isolation headers and zero native desktop packages.
 */
export class WebWasmBackend {
  readonly #audioContext: AudioContext
  readonly #shouldCloseAudioContext: boolean
  readonly #workletNode: AudioWorkletNode
  readonly #listeners = new Set<PlayheadListener>()
  readonly #pending = new Map<number, Deferred<unknown>>()
  readonly #onMidiOutBatch?: (buffer: ArrayBuffer) => void
  #nextRpcId = 1

  private constructor(args: {
    audioContext: AudioContext
    shouldCloseAudioContext: boolean
    workletNode: AudioWorkletNode
    onMidiOutBatch?: (buffer: ArrayBuffer) => void
  }) {
    this.#audioContext = args.audioContext
    this.#shouldCloseAudioContext = args.shouldCloseAudioContext
    this.#workletNode = args.workletNode
    this.#onMidiOutBatch = args.onMidiOutBatch

    this.#workletNode.port.onmessage = (event: MessageEvent<WorkletIncomingMessage>) => {
      this.#handleIncoming(event.data)
    }
    this.#workletNode.port.onmessageerror = () => {
      this.#rejectAllPending(new Error("messageerror on midistage-worklet (main side)"))
    }
  }

  static async create(options: WebWasmBackendInitOptions): Promise<WebWasmBackend> {
    if (!has(globalThis, "AudioContext") && !has(globalThis, "webkitAudioContext")) {
      throw new Error("Web Audio AudioContext is unavailable in this runtime")
    }
    if (!has(globalThis, "AudioWorkletNode")) {
      throw new Error("AudioWorkletNode is unavailable in this runtime")
    }
    if (!has(globalThis, "WebAssembly")) {
      throw new Error("WebAssembly is unavailable in this runtime")
    }

    const shouldCloseAudioContext = isNil(options.audioContext)
    const audioContext = isNotNil(options.audioContext)
      ? options.audioContext
      : new globalThis.AudioContext()

    try {
      const workletTarget = resolveWorkletModuleUrl(options)
      try {
        await audioContext.audioWorklet.addModule(workletTarget.url)
      } finally {
        if (workletTarget.shouldRevoke && has(globalThis, "URL") && isFunction(globalThis.URL.revokeObjectURL)) {
          globalThis.URL.revokeObjectURL(workletTarget.url)
        }
      }

      const wasmBuffer = await resolveWasmBytes(options)

      const workletNode = new globalThis.AudioWorkletNode(
        audioContext,
        MIDISTAGE_WORKLET_PROCESSOR_NAME,
        {
          numberOfInputs: 0,
          numberOfOutputs: 1,
          outputChannelCount: [2],
        },
      )
      workletNode.connect(audioContext.destination)

      const backend = new WebWasmBackend({
        audioContext,
        shouldCloseAudioContext,
        workletNode,
        onMidiOutBatch: options.onMidiOutBatch,
      })

      // Explicit startup probe to catch Chromium/ChromeOS worklet boot hangs fast.
      const timeoutMs = defaultTo(options.probeTimeoutMs, DEFAULT_PROBE_TIMEOUT_MS)
      await backend.#probeWithTimeout(timeoutMs)

      // Transfer WASM bytes once into the AudioWorklet linear memory (zero redundant copies).
      await backend.#call({
        command: "init-wasm",
        payload: { wasmBuffer },
        transfer: [wasmBuffer],
      })

      return backend
    } catch (error: unknown) {
      if (shouldCloseAudioContext) {
        await audioContext.close().catch(() => void 0)
      }
      throw new Error(`web-wasm-worklet init failed: ${toErrorMessage(error)}`)
    }
  }

  async loadMidi(bytes: Uint8Array): Promise<LoadSummary> {
    const copy = bytes.slice()
    const result = await this.#call({
      command: "load-midi",
      payload: { buffer: copy.buffer },
      transfer: [copy.buffer],
    })
    return result as LoadSummary
  }

  async loadScore(score: PlaybackScore): Promise<LoadSummary> {
    const result = await this.#call({
      command: "load-score",
      payload: score,
    })
    return result as LoadSummary
  }

  async loadSoundFontFull(bytes: Uint8Array): Promise<void> {
    const copy = bytes.slice()
    await this.#call({
      command: "load-sf2-full",
      payload: { buffer: copy.buffer },
      transfer: [copy.buffer],
    })
  }

  async clearSoundFontFull(): Promise<void> {
    await this.#call({ command: "clear-sf2-full" })
  }

  async loadSoundFontSlot(slot: SoundFontSlotTarget): Promise<void> {
    const copy = slot.bytes.slice()
    await this.#call({
      command: "load-sf2-slot",
      payload: { bank: slot.bank, program: slot.program, buffer: copy.buffer },
      transfer: [copy.buffer],
    })
  }

  async unloadSoundFontSlot(slot: { bank: number; program: number }): Promise<void> {
    await this.#call({
      command: "unload-sf2-slot",
      payload: slot,
    })
  }

  async loadSampleZone(options: SampleZoneLoadOptions): Promise<void> {
    const shouldReplaceSlot = defaultTo(options.shouldReplaceSlot, true)
    const configJson = isNotNil(options.config) ? JSON.stringify(options.config) : ""

    if (isNotNil(options.wavBytes)) {
      const copy = options.wavBytes.slice()
      await this.#call({
        command: "load-sample-wav-slot",
        payload: {
          bank: options.bank,
          program: options.program,
          shouldReplaceSlot,
          configJson,
          buffer: copy.buffer,
        },
        transfer: [copy.buffer],
      })
      return
    }

    if (isNotNil(options.audioBytes)) {
      const decoded = await this.#audioContext.decodeAudioData(options.audioBytes.slice().buffer)
      const pcm = audioBufferToInterleavedI16(decoded)
      await this.#call({
        command: "load-sample-pcm-slot",
        payload: {
          bank: options.bank,
          program: options.program,
          shouldReplaceSlot,
          sampleRate: Math.round(decoded.sampleRate),
          channels: Math.min(2, Math.max(1, decoded.numberOfChannels)),
          configJson,
          buffer: pcm.buffer,
        },
        transfer: [pcm.buffer],
      })
      return
    }

    if (isNotNil(options.pcm)) {
      const sampleRate = defaultTo(options.sampleRate, Math.round(this.#audioContext.sampleRate))
      const channels = defaultTo(options.channels, 1)
      const pcmI16 = toInt16Copy(options.pcm)
      await this.#call({
        command: "load-sample-pcm-slot",
        payload: {
          bank: options.bank,
          program: options.program,
          shouldReplaceSlot,
          sampleRate,
          channels,
          configJson,
          buffer: pcmI16.buffer,
        },
        transfer: [pcmI16.buffer],
      })
      return
    }

    throw new Error("loadSampleZone requires one of wavBytes, audioBytes, or pcm")
  }

  async unloadSampleSlot(slot: { bank: number; program: number }): Promise<void> {
    await this.#call({
      command: "unload-sample-slot",
      payload: slot,
    })
  }

  async setSlotBudget(budget: SlotBudgetOptions): Promise<void> {
    await this.#call({
      command: "set-slot-budget",
      payload: budget,
    })
  }

  async getSlotStats(): Promise<SlotMemoryStats> {
    const result = await this.#call({ command: "get-slot-stats" })
    return result as SlotMemoryStats
  }

  async registerSoundFontBytes(args: {
    id: string
    bytes: Uint8Array
  }): Promise<RegisteredSoundFontInfo> {
    const copy = args.bytes.slice()
    const result = await this.#call({
      command: "register-soundfont",
      payload: { id: args.id, buffer: copy.buffer },
      transfer: [copy.buffer],
    })
    return result as RegisteredSoundFontInfo
  }

  async registerSynthJson(args: {
    id: string
    jsonBytes: Uint8Array
  }): Promise<RegisteredSoundFontInfo> {
    const copy = args.jsonBytes.slice()
    const result = await this.#call({
      command: "register-synth",
      payload: { id: args.id, buffer: copy.buffer },
      transfer: [copy.buffer],
    })
    return result as RegisteredSoundFontInfo
  }

  async registerSampleZone(args: {
    id: string
    shouldReplace?: boolean
    config?: SampleZoneConfig
    wavBytes?: Uint8Array
    audioBytes?: Uint8Array
    pcm?: Int16Array | Float32Array
    sampleRate?: number
    channels?: number
  }): Promise<RegisteredSoundFontInfo> {
    const shouldReplace = defaultTo(args.shouldReplace, true)
    const configJson = isNotNil(args.config) ? JSON.stringify(args.config) : ""

    if (isNotNil(args.wavBytes)) {
      const copy = args.wavBytes.slice()
      const result = await this.#call({
        command: "register-sample-wav",
        payload: {
          id: args.id,
          shouldReplace,
          configJson,
          buffer: copy.buffer,
        },
        transfer: [copy.buffer],
      })
      return result as RegisteredSoundFontInfo
    }

    if (isNotNil(args.audioBytes)) {
      const decoded = await this.#audioContext.decodeAudioData(args.audioBytes.slice().buffer)
      const pcm = audioBufferToInterleavedI16(decoded)
      const result = await this.#call({
        command: "register-sample-pcm",
        payload: {
          id: args.id,
          shouldReplace,
          sampleRate: Math.round(decoded.sampleRate),
          channels: Math.min(2, Math.max(1, decoded.numberOfChannels)),
          configJson,
          buffer: pcm.buffer,
        },
        transfer: [pcm.buffer],
      })
      return result as RegisteredSoundFontInfo
    }

    if (isNotNil(args.pcm)) {
      const sampleRate = defaultTo(args.sampleRate, Math.round(this.#audioContext.sampleRate))
      const channels = defaultTo(args.channels, 1)
      const pcmI16 = toInt16Copy(args.pcm)
      const result = await this.#call({
        command: "register-sample-pcm",
        payload: {
          id: args.id,
          shouldReplace,
          sampleRate,
          channels,
          configJson,
          buffer: pcmI16.buffer,
        },
        transfer: [pcmI16.buffer],
      })
      return result as RegisteredSoundFontInfo
    }

    throw new Error("registerSampleZone requires one of wavBytes, audioBytes, or pcm")
  }

  async hasSoundFont(id: string): Promise<boolean> {
    const result = await this.#call({
      command: "has-soundfont",
      payload: { id },
    })
    return result === true
  }

  async unregisterSoundFont(id: string): Promise<void> {
    await this.#call({
      command: "unregister-soundfont",
      payload: { id },
    })
  }

  async listSoundFonts(): Promise<RegisteredSoundFontInfo[]> {
    const result = await this.#call({ command: "list-soundfonts" })
    return result as RegisteredSoundFontInfo[]
  }

  async play(): Promise<void> {
    if (this.#audioContext.state === "suspended") {
      await this.#audioContext.resume()
    }
    await this.#call({ command: "play" })
  }

  async pause(): Promise<void> {
    await this.#call({ command: "pause" })
  }

  async stop(): Promise<void> {
    await this.#call({ command: "stop" })
  }

  async seekTick(tick: number): Promise<void> {
    await this.#call({ command: "seek-tick", payload: { tick } })
  }

  async seekSeconds(seconds: number): Promise<void> {
    await this.#call({ command: "seek-seconds", payload: { seconds } })
  }

  async seekBarBeat(target: BarBeatTarget): Promise<void> {
    await this.#call({ command: "seek-bar-beat", payload: target })
  }

  async setSpeedRatio(ratio: number): Promise<void> {
    await this.#call({ command: "set-speed-ratio", payload: { ratio } })
  }

  async setTranspose(semitones: number): Promise<void> {
    await this.#call({ command: "set-transpose", payload: { semitones } })
  }

  async setLoopRange(range?: LoopRangeOptions): Promise<void> {
    if (isNil(range)) {
      await this.#call({ command: "set-loop-range", payload: { isEnabled: false } })
      return
    }
    await this.#call({
      command: "set-loop-range",
      payload: {
        isEnabled: true,
        startTick: range.startTick,
        endTick: range.endTick,
      },
    })
  }

  async setTrackMute(options: TrackMuteOptions): Promise<void> {
    await this.#call({ command: "set-track-mute", payload: options })
  }

  async setTrackSolo(options: TrackSoloOptions): Promise<void> {
    await this.#call({ command: "set-track-solo", payload: options })
  }

  async setMetronome(options: MetronomeOptions): Promise<void> {
    await this.#call({
      command: "set-metronome",
      payload: {
        isEnabled: options.isEnabled,
        volume: defaultTo(options.volume, 0.8),
      },
    })
  }

  async setEmitExternalMidi(isEnabled: boolean): Promise<void> {
    await this.#call({
      command: "set-emit-external-midi",
      payload: { isEnabled },
    })
  }

  async setLocalAudioMuted(isMuted: boolean): Promise<void> {
    await this.#call({
      command: "set-local-audio-muted",
      payload: { isMuted },
    })
  }

  async sendLiveMidi(message: LiveMidiMessage): Promise<void> {
    if (this.#audioContext.state === "suspended") {
      await this.#audioContext.resume()
    }
    await this.#call({
      command: "send-live-midi",
      payload: message,
    })
  }

  async setLiveSoundFont(options: LiveSoundFontBindingOptions): Promise<void> {
    const channel = isNotNil(options.channel) ? options.channel : -1
    const id = isNotNil(options.soundFontId) ? options.soundFontId.trim() : ""
    await this.#call({
      command: "set-live-soundfont",
      payload: { channel, id },
    })
  }

  async getPlayhead(): Promise<PlayheadSnapshot> {
    const result = await this.#call({ command: "get-playhead" })
    return result as PlayheadSnapshot
  }

  subscribePlayhead(listener: PlayheadListener): () => void {
    this.#listeners.add(listener)
    return () => {
      this.#listeners.delete(listener)
    }
  }

  async dispose(): Promise<void> {
    await this.#call({ command: "dispose" }).catch(() => void 0)
    this.#workletNode.disconnect()
    this.#workletNode.port.close()
    this.#listeners.clear()
    this.#rejectAllPending(new Error("WebWasmBackend disposed"))
    if (this.#shouldCloseAudioContext) {
      await this.#audioContext.close().catch(() => void 0)
    }
  }

  async #probeWithTimeout(timeoutMs: number): Promise<void> {
    const timeoutDeferred = createDeferred<void>()
    const timer = setTimeout(() => {
      timeoutDeferred.reject(
        new Error(`worklet_probe_timeout: AudioWorklet did not respond within ${timeoutMs} ms`),
      )
    }, timeoutMs)

    try {
      await Promise.race([this.#call({ command: "probe" }), timeoutDeferred.promise])
    } finally {
      clearTimeout(timer)
    }
  }

  #call(args: {
    command: string
    payload?: unknown
    transfer?: Transferable[]
  }): Promise<unknown> {
    const id = this.#nextRpcId
    this.#nextRpcId += 1
    const deferred = createDeferred<unknown>()
    this.#pending.set(id, deferred)
    const msg = {
      id,
      command: args.command,
      payload: args.payload,
    }
    if (isNotNil(args.transfer) && args.transfer.length > 0) {
      this.#workletNode.port.postMessage(msg, args.transfer)
    } else {
      this.#workletNode.port.postMessage(msg)
    }
    return deferred.promise
  }

  #handleIncoming(msg: WorkletIncomingMessage): void {
    if (msg.type === "reply" && isNotNil(msg.id)) {
      const pending = this.#pending.get(msg.id)
      if (isNil(pending)) {
        return
      }
      this.#pending.delete(msg.id)
      if (msg.isOk === true) {
        pending.resolve(msg.result)
      } else {
        pending.reject(new Error(defaultTo(msg.error, "worklet command failed")))
      }
      return
    }

    if (msg.type === "midi-out" && isNotNil(msg.buffer) && isFunction(this.#onMidiOutBatch)) {
      this.#onMidiOutBatch(msg.buffer)
      return
    }

    if (msg.type === "playhead" && isNotNil(msg.json) && this.#listeners.size > 0) {
      try {
        const snapshot = JSON.parse(msg.json) as PlayheadSnapshot
        for (const listener of this.#listeners) {
          listener(snapshot)
        }
      } catch {
        // Ignore malformed snapshot frame.
      }
    }
  }

  #rejectAllPending(error: Error): void {
    for (const pending of this.#pending.values()) {
      pending.reject(error)
    }
    this.#pending.clear()
  }
}

function readInlineWorkletCode(): string | undefined {
  try {
    return isString(__MIDISTAGE_INLINE_WORKLET_CODE__) &&
      __MIDISTAGE_INLINE_WORKLET_CODE__.length > 0
      ? __MIDISTAGE_INLINE_WORKLET_CODE__
      : void 0
  } catch {
    return void 0
  }
}

function resolveWorkletModuleUrl(options: WebPlayerOptions): {
  url: string
  shouldRevoke: boolean
} {
  if (isNotNil(options.workletUrl)) {
    const resolved = isFunction(options.resolveAssetUrl)
      ? options.resolveAssetUrl(options.workletUrl)
      : options.workletUrl instanceof URL
        ? options.workletUrl.toString()
        : options.workletUrl
    return { url: resolved, shouldRevoke: false }
  }

  const inlineCode = readInlineWorkletCode()
  if (
    isNotNil(inlineCode) &&
    has(globalThis, "Blob") &&
    has(globalThis, "URL") &&
    isFunction(globalThis.URL.createObjectURL)
  ) {
    const blob = new globalThis.Blob([inlineCode], { type: "application/javascript" })
    return { url: globalThis.URL.createObjectURL(blob), shouldRevoke: true }
  }

  return {
    url: new URL("./worklet.js", import.meta.url).toString(),
    shouldRevoke: false,
  }
}

async function resolveWasmBytes(options: WebPlayerOptions): Promise<ArrayBuffer> {
  if (isNotNil(options.wasmBytes)) {
    if (options.wasmBytes instanceof ArrayBuffer) {
      return options.wasmBytes.slice(0)
    }
    return options.wasmBytes.slice().buffer
  }

  // Keep static literal `new URL("./wasm/midistage_wasm.wasm", import.meta.url)` verbatim so
  // bundlers (Vite / ExPubBook buildStandalone) automatically rewrite & bundle the `.wasm` asset.
  const defaultWasmUrl = new URL("./wasm/midistage_wasm.wasm", import.meta.url)
  const wasmUrl: string | URL = isNotNil(options.wasmUrl)
    ? isFunction(options.resolveAssetUrl)
      ? options.resolveAssetUrl(options.wasmUrl)
      : options.wasmUrl
    : defaultWasmUrl
  const fetchImpl = globalThis.fetch
  if (!isFunction(fetchImpl)) {
    throw new Error("fetch is unavailable to load midistage_wasm.wasm")
  }
  const response = await fetchImpl(wasmUrl)
  if (!response.ok) {
    throw new Error(`failed to fetch midistage_wasm.wasm (${response.status})`)
  }
  return response.arrayBuffer()
}

function toInt16Copy(pcm: Int16Array | Float32Array): Int16Array {
  if (pcm instanceof Int16Array) {
    return pcm.slice()
  }
  const out = new Int16Array(pcm.length)
  for (let i = 0; i < pcm.length; i += 1) {
    const raw = defaultTo(pcm[i], 0)
    const clamped = Number.isFinite(raw) ? Math.max(-1, Math.min(1, raw)) : 0
    out[i] = Math.round(clamped * 32767)
  }
  return out
}

function audioBufferToInterleavedI16(buffer: AudioBuffer): Int16Array {
  const frames = buffer.length
  const ch = Math.min(2, Math.max(1, buffer.numberOfChannels))
  const out = new Int16Array(frames * ch)
  const left = buffer.getChannelData(0)
  const right = ch > 1 ? buffer.getChannelData(1) : void 0

  for (let i = 0; i < frames; i += 1) {
    const lRaw = defaultTo(left[i], 0)
    const lSafe = Number.isFinite(lRaw) ? Math.max(-1, Math.min(1, lRaw)) : 0
    if (ch === 1) {
      out[i] = Math.round(lSafe * 32767)
    } else {
      const rRaw = isNotNil(right) ? defaultTo(right[i], 0) : lSafe
      const rSafe = Number.isFinite(rRaw) ? Math.max(-1, Math.min(1, rRaw)) : 0
      out[i * 2] = Math.round(lSafe * 32767)
      out[i * 2 + 1] = Math.round(rSafe * 32767)
    }
  }
  return out
}
