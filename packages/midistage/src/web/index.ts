import { defaultTo } from "es-toolkit/compat"
import { isNotNil } from "es-toolkit/predicate"

import { toErrorMessage } from "../runtime.js"
import { NullSoundBankProvider } from "../soundbank.js"
import type {
  AudioBackendKind,
  CapabilityAttempt,
  CapabilityReport,
  LoadSummary,
  MidiBackendKind,
  MidiOutputPortInfo,
  PlaybackScore,
  PlayerClient,
  PlayheadListener,
  PlayheadSnapshot,
  SampleZoneLoadOptions,
  SoundBankProvider,
  SoundFontSlotTarget,
  WebPlayerOptions,
} from "../types.js"
import { SilentClockBackend } from "./silent-clock.js"
import { WebWasmBackend } from "./wasm-backend.js"
import { WebMidiManager } from "./web-midi.js"

export { SilentClockBackend } from "./silent-clock.js"
export { WebWasmBackend } from "./wasm-backend.js"
export { WebMidiManager } from "./web-midi.js"
export {
  NullSoundBankProvider,
  SingleFileSoundBankProvider,
  SplitManifestSoundBankProvider,
} from "../soundbank.js"
export {
  BrowserCacheApiSoundBankCache,
  createDefaultSoundBankCache,
  IndexedDbSoundBankCache,
  MemorySoundBankCache,
} from "../soundbank-cache.js"
export type {
  SoundBankCache,
  SoundBankCacheEntry,
  SoundBankCacheOptions,
} from "../soundbank-cache.js"
export type * from "../types.js"

export interface WebPlayerInternalOptions extends WebPlayerOptions {
  priorAudioAttempts?: CapabilityAttempt[]
  priorMidiAttempts?: CapabilityAttempt[]
}

/**
 * Pure Web entry (`midistage/web`):
 * Strictly isolated from Tauri desktop packages and cross-origin isolated shared memory.
 * Negotiates Audio (`web-wasm-worklet` -> `silent-clock`) and Hardware MIDI (`web-midi` -> `none`) independently.
 */
export async function createWebPlayer(options?: WebPlayerInternalOptions): Promise<PlayerClient> {
  const opts = defaultTo(options, {})
  const audioAttempts: CapabilityAttempt[] = [...defaultTo(opts.priorAudioAttempts, [])]
  const midiAttempts: CapabilityAttempt[] = [...defaultTo(opts.priorMidiAttempts, [])]

  // 1. Negotiate Web MIDI independently (safe on Safari/WKWebView where Web MIDI is unsupported).
  let midiManager: WebMidiManager | undefined = void 0
  let activeMidiBackend: MidiBackendKind = "none"
  const isWebMidiEnabled = defaultTo(opts.isWebMidiEnabled, true)

  if (isWebMidiEnabled) {
    const probe = await WebMidiManager.probe()
    midiAttempts.push(probe.attempt)
    if (isNotNil(probe.manager)) {
      midiManager = probe.manager
      activeMidiBackend = "web-midi"
    }
  } else {
    midiAttempts.push({
      backend: "web-midi",
      isOk: false,
      reason: "disabled by caller options",
    })
  }

  // 2. Negotiate Web WASM AudioWorklet -> SilentClockBackend fallback.
  let wasmBackend: WebWasmBackend | undefined = void 0
  let silentBackend: SilentClockBackend | undefined = void 0
  let activeAudioBackend: AudioBackendKind = "silent-clock"

  try {
    wasmBackend = await WebWasmBackend.create({
      ...opts,
      onMidiOutBatch: (buffer: ArrayBuffer) => {
        if (isNotNil(midiManager)) {
          midiManager.sendPackedBatch(buffer)
        }
      },
    })
    audioAttempts.push({
      backend: "web-wasm-worklet",
      isOk: true,
    })
    activeAudioBackend = "web-wasm-worklet"
  } catch (error: unknown) {
    audioAttempts.push({
      backend: "web-wasm-worklet",
      isOk: false,
      reason: toErrorMessage(error),
    })
    silentBackend = new SilentClockBackend()
    audioAttempts.push({
      backend: "silent-clock",
      isOk: true,
    })
    activeAudioBackend = "silent-clock"
  }

  const capabilities: CapabilityReport = {
    audio: {
      activeBackend: activeAudioBackend,
      attempts: audioAttempts,
    },
    midi: {
      activeBackend: activeMidiBackend,
      attempts: midiAttempts,
    },
  }

  const provider: SoundBankProvider = defaultTo(
    opts.soundBankProvider,
    new NullSoundBankProvider(),
  )
  const activeEngine = isNotNil(wasmBackend) ? wasmBackend : (silentBackend as SilentClockBackend)

  const hydrateSoundBank = async (summary: LoadSummary): Promise<void> => {
    await provider.hydrate({
      requiredPrograms: summary.requiredPrograms,
      loadFullSoundFont: (bytes: Uint8Array) => activeEngine.loadSoundFontFull(bytes),
      loadSoundFontSlot: (slot: SoundFontSlotTarget) => activeEngine.loadSoundFontSlot(slot),
      getSlotStats: () => activeEngine.getSlotStats(),
    })
  }

  return {
    getCapabilities: () => ({
      audio: {
        activeBackend: capabilities.audio.activeBackend,
        attempts: [...capabilities.audio.attempts],
      },
      midi: {
        activeBackend: capabilities.midi.activeBackend,
        attempts: [...capabilities.midi.attempts],
      },
    }),
    loadMidi: async (bytes: Uint8Array) => {
      const summary = await activeEngine.loadMidi(bytes)
      await hydrateSoundBank(summary)
      return summary
    },
    loadScore: async (score: PlaybackScore) => {
      const summary = await activeEngine.loadScore(score)
      await hydrateSoundBank(summary)
      return summary
    },
    loadSoundFontFull: (bytes: Uint8Array) => activeEngine.loadSoundFontFull(bytes),
    clearSoundFontFull: () => activeEngine.clearSoundFontFull(),
    loadSoundFontSlot: (slot: SoundFontSlotTarget) => activeEngine.loadSoundFontSlot(slot),
    unloadSoundFontSlot: (slot: { bank: number; program: number }) =>
      activeEngine.unloadSoundFontSlot(slot),
    loadSampleZone: (sampleOpts: SampleZoneLoadOptions) => activeEngine.loadSampleZone(sampleOpts),
    unloadSampleSlot: (slot: { bank: number; program: number }) =>
      activeEngine.unloadSampleSlot(slot),
    setSlotBudget: (budget) => activeEngine.setSlotBudget(budget),
    getSlotStats: () => activeEngine.getSlotStats(),
    play: () => activeEngine.play(),
    pause: () => activeEngine.pause(),
    stop: () => activeEngine.stop(),
    seekTick: (tick: number) => activeEngine.seekTick(tick),
    seekSeconds: (seconds: number) => activeEngine.seekSeconds(seconds),
    seekBarBeat: (target) => activeEngine.seekBarBeat(target),
    setSpeedRatio: (ratio: number) => activeEngine.setSpeedRatio(ratio),
    setTranspose: (semitones: number) => activeEngine.setTranspose(semitones),
    setLoopRange: (range) => activeEngine.setLoopRange(range),
    setTrackMute: (muteOpts) => activeEngine.setTrackMute(muteOpts),
    setTrackSolo: (soloOpts) => activeEngine.setTrackSolo(soloOpts),
    setMetronome: (metroOpts) => activeEngine.setMetronome(metroOpts),
    listMidiPorts: async (): Promise<MidiOutputPortInfo[]> => {
      if (isNotNil(midiManager)) {
        return midiManager.listPorts()
      }
      return []
    },
    selectMidiPort: async (portId?: string): Promise<void> => {
      if (isNotNil(midiManager)) {
        const isSelected = midiManager.selectPort(portId)
        if (isNotNil(wasmBackend)) {
          await wasmBackend.setEmitExternalMidi(isSelected)
        }
      }
    },
    getPlayhead: (): Promise<PlayheadSnapshot> => activeEngine.getPlayhead(),
    subscribePlayhead: (listener: PlayheadListener) => activeEngine.subscribePlayhead(listener),
    dispose: () => activeEngine.dispose(),
  }
}
