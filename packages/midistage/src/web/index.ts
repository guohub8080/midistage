import { defaultTo } from "es-toolkit/compat"
import { isNil, isNotNil, isString } from "es-toolkit/predicate"

import { decodeMidiOutputMessage, decodePackedMidiOutBatch } from "../midi-event.js"
import { toErrorMessage } from "../runtime.js"
import { NullSoundBankProvider } from "../soundbank.js"
import { createSoundFontLibrary } from "../soundfont-library.js"
import type {
  AudioBackendKind,
  CapabilityAttempt,
  CapabilityReport,
  InstallWinmmDriverOptions,
  LiveMidiMessage,
  LiveSoundFontBindingOptions,
  LoadSummary,
  MidiBackendKind,
  MidiInputListener,
  MidiInputPortInfo,
  MidiOutputListener,
  MidiOutputPortInfo,
  MidiPermissionResult,
  MidiPermissionState,
  PlaybackScore,
  PlayerClient,
  PlayheadListener,
  PlayheadSnapshot,
  RegisteredSoundFontInfo,
  SampleZoneLoadOptions,
  SelectMidiInputOptions,
  SelectMidiOutputOptions,
  SoundBankProvider,
  SoundFontSlotTarget,
  SoundFontSource,
  VirtualMidiInputOptions,
  VirtualMidiOutputOptions,
  VirtualMidiPortInfo,
  WebMidiPermissionMode,
  WebPlayerOptions,
  WinmmDriverStatus,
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
export {
  createSoundFontLibrary,
  SoundFontLibrary,
} from "../soundfont-library.js"
export type {
  AssetUrlResolver,
  ResolveBytesWithProgressOptions,
  ResolvedBytesResult,
  SoundFontLibraryOptions,
  SoundFontLibraryStats,
} from "../soundfont-library.js"
export {
  BUILTIN_SYNTH_IDS,
  BUILTIN_SYNTH_PRESETS,
  isBuiltinSynthId,
} from "../builtins.js"
export type {
  BuiltinSynthCategory,
  BuiltinSynthEngine,
  BuiltinSynthId,
  BuiltinSynthPresetInfo,
} from "../builtins.js"
export {
  decodeMidiMessage,
  decodeMidiOutputMessage,
  decodePackedMidiOutBatch,
} from "../midi-event.js"
export { computeSha256Hex, computeSha256HexSync } from "../sha256.js"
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

  // 1. Negotiate Web MIDI independently (safe on Safari/WKWebView; defaults to non-intrusive "lazy" mode
  //    so opening a page never triggers an unsolicited browser permission popup).
  let midiManager: WebMidiManager | undefined = void 0
  let activeMidiBackend: MidiBackendKind = "none"
  const isWebMidiEnabled = defaultTo(opts.isWebMidiEnabled, true)
  const permissionMode: WebMidiPermissionMode = !isWebMidiEnabled
    ? "off"
    : defaultTo(opts.webMidiPermissionMode, "lazy")

  if (permissionMode === "off") {
    midiAttempts.push({
      backend: "web-midi",
      isOk: false,
      reason: "disabled by caller options",
    })
  } else {
    const probe = await WebMidiManager.probe({
      shouldPromptIfNeeded: permissionMode === "eager",
    })
    midiAttempts.push(probe.attempt)
    if (isNotNil(probe.manager)) {
      midiManager = probe.manager
      activeMidiBackend = "web-midi"
    }
  }

  const midiInputListeners = new Set<MidiInputListener>()
  const midiOutputListeners = new Set<MidiOutputListener>()
  let isExternalMidiPortSelected = false

  // 2. Negotiate Web WASM AudioWorklet -> SilentClockBackend fallback.
  let wasmBackend: WebWasmBackend | undefined = void 0
  let silentBackend: SilentClockBackend | undefined = void 0
  let activeAudioBackend: AudioBackendKind = "silent-clock"

  try {
    wasmBackend = await WebWasmBackend.create({
      ...opts,
      onMidiOutBatch: (buffer: ArrayBuffer) => {
        if (isNotNil(midiManager) && midiManager.hasSelectedPort()) {
          midiManager.sendPackedBatch(buffer)
        }
        if (midiOutputListeners.size > 0) {
          const decodedBatch = decodePackedMidiOutBatch({ buffer })
          for (const msg of decodedBatch) {
            for (const listener of midiOutputListeners) {
              listener(msg)
            }
          }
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
      canCreateVirtualPorts: false,
      attempts: midiAttempts,
    },
  }

  const provider: SoundBankProvider = defaultTo(
    opts.soundBankProvider,
    new NullSoundBankProvider(),
  )
  const library = defaultTo(
    opts.soundFontLibrary,
    createSoundFontLibrary({ resolveAssetUrl: opts.resolveAssetUrl }),
  )
  const activeEngine = isNotNil(wasmBackend) ? wasmBackend : (silentBackend as SilentClockBackend)

  const loadSoundFont = async (source: SoundFontSource): Promise<RegisteredSoundFontInfo> => {
    const id = source.id.trim()
    if (id.length === 0) {
      throw new Error("loadSoundFont requires a non-empty id")
    }
    library.register(source)
    const kind = defaultTo(source.kind, "sf2")

    // Fast path: if this exact named SF2 is already registered in shared engine memory, skip all I/O.
    if (kind === "sf2" && (await activeEngine.hasSoundFont(id))) {
      const existingList = await activeEngine.listSoundFonts()
      const existing = existingList.find((item) => item.id === id)
      if (isNotNil(existing)) {
        return { ...existing, isReusedFromCache: true }
      }
    }

    if (kind === "synth") {
      if (isNotNil(source.synthPatch)) {
        const jsonBytes = new TextEncoder().encode(JSON.stringify(source.synthPatch))
        return activeEngine.registerSynthJson({ id, jsonBytes })
      }
      if (await activeEngine.hasSoundFont(id)) {
        const existingList = await activeEngine.listSoundFonts()
        const existing = existingList.find((item) => item.id === id)
        if (isNotNil(existing) && existing.kind === "synth") {
          return { ...existing, isReusedFromCache: true }
        }
      }
      const jsonBytes = await library.resolveBytes(source)
      return activeEngine.registerSynthJson({ id, jsonBytes })
    }

    if (kind === "sample") {
      if (isNotNil(source.pcm)) {
        return activeEngine.registerSampleZone({
          id,
          shouldReplace: source.shouldReplace,
          config: source.sampleConfig,
          pcm: source.pcm,
          sampleRate: source.sampleRate,
          channels: source.channels,
        })
      }
      const bytes = await library.resolveBytes(source)
      const hasRiffHeader =
        bytes.byteLength >= 12 &&
        bytes[0] === 0x52 &&
        bytes[1] === 0x49 &&
        bytes[2] === 0x46 &&
        bytes[3] === 0x46
      const isWav =
        source.sampleFormat === "wav" ? true : isNil(source.sampleFormat) ? hasRiffHeader : false
      return activeEngine.registerSampleZone({
        id,
        shouldReplace: source.shouldReplace,
        config: source.sampleConfig,
        ...(isWav ? { wavBytes: bytes } : { audioBytes: bytes }),
      })
    }

    const sf2Bytes = await library.resolveBytes(source)
    return activeEngine.registerSoundFontBytes({ id, bytes: sf2Bytes })
  }

  const hydrateNamedSoundFonts = async (summary: LoadSummary): Promise<LoadSummary> => {
    const missing = defaultTo(summary.missingSoundFonts, [])
    if (missing.length === 0) {
      return summary
    }
    const remainingMissing: string[] = []
    const tasks: Promise<void>[] = []

    for (const id of missing) {
      const registeredSource = library.get(id)
      if (isNil(registeredSource)) {
        remainingMissing.push(id)
        continue
      }
      tasks.push(
        loadSoundFont(registeredSource)
          .then(() => void 0)
          .catch(() => {
            remainingMissing.push(id)
          }),
      )
    }

    await Promise.all(tasks)
    return {
      ...summary,
      missingSoundFonts: remainingMissing,
    }
  }

  const hydrateSoundBank = async (summary: LoadSummary): Promise<LoadSummary> => {
    const afterNamed = await hydrateNamedSoundFonts(summary)
    await provider.hydrate({
      requiredPrograms: afterNamed.requiredPrograms,
      loadFullSoundFont: (bytes: Uint8Array) => activeEngine.loadSoundFontFull(bytes),
      loadSoundFontSlot: (slot: SoundFontSlotTarget) => activeEngine.loadSoundFontSlot(slot),
      getSlotStats: () => activeEngine.getSlotStats(),
    })
    return afterNamed
  }

  const syncEmitExternalMidi = async (): Promise<void> => {
    if (isNil(wasmBackend)) {
      return
    }
    const shouldEmit = isExternalMidiPortSelected ? true : midiOutputListeners.size > 0
    await wasmBackend.setEmitExternalMidi(shouldEmit)
  }

  const getMidiPermissionState = async (): Promise<MidiPermissionState> => {
    if (isNotNil(midiManager)) {
      return "granted"
    }
    return WebMidiManager.queryPermissionState()
  }

  const requestMidiAccess = async (): Promise<MidiPermissionResult> => {
    if (isNotNil(midiManager)) {
      return {
        state: "granted",
        activeBackend: "web-midi",
        isReady: true,
      }
    }
    const probe = await WebMidiManager.probe({ shouldPromptIfNeeded: true })
    capabilities.midi.attempts.push(probe.attempt)
    if (isNotNil(probe.manager)) {
      midiManager = probe.manager
      capabilities.midi.activeBackend = "web-midi"
      return {
        state: probe.permissionState,
        activeBackend: "web-midi",
        isReady: true,
      }
    }
    return {
      state: probe.permissionState,
      activeBackend: capabilities.midi.activeBackend,
      isReady: false,
      reason: probe.attempt.reason,
    }
  }

  const subscribeMidiInput = (listener: MidiInputListener): (() => void) => {
    midiInputListeners.add(listener)
    return () => {
      midiInputListeners.delete(listener)
    }
  }

  const subscribeMidiOutput = (listener: MidiOutputListener): (() => void) => {
    const hasExistingListeners = midiOutputListeners.size > 0
    midiOutputListeners.add(listener)
    if (!hasExistingListeners) {
      void syncEmitExternalMidi().catch(() => void 0)
    }
    return () => {
      midiOutputListeners.delete(listener)
      if (midiOutputListeners.size === 0) {
        void syncEmitExternalMidi().catch(() => void 0)
      }
    }
  }

  const sendMidiOut = async (message: LiveMidiMessage): Promise<void> => {
    const cleanMsg = {
      status: message.status & 0xff,
      data1: message.data1 & 0x7f,
      data2: message.data2 & 0x7f,
    }
    if (isNotNil(midiManager) && midiManager.hasSelectedPort()) {
      midiManager.sendPackets([cleanMsg])
    }
    if (midiOutputListeners.size > 0) {
      const decoded = decodeMidiOutputMessage({
        sampleOffset: 0,
        status: cleanMsg.status,
        data1: cleanMsg.data1,
        data2: cleanMsg.data2,
        timestampMs: Date.now(),
      })
      for (const listener of midiOutputListeners) {
        listener(decoded)
      }
    }
  }

  return {
    getCapabilities: () => ({
      audio: {
        activeBackend: capabilities.audio.activeBackend,
        attempts: [...capabilities.audio.attempts],
      },
      midi: {
        activeBackend: capabilities.midi.activeBackend,
        canCreateVirtualPorts: false,
        attempts: [...capabilities.midi.attempts],
      },
    }),
    loadMidi: async (bytes: Uint8Array) => {
      const summary = await activeEngine.loadMidi(bytes)
      return hydrateSoundBank(summary)
    },
    loadScore: async (score: PlaybackScore) => {
      const summary = await activeEngine.loadScore(score)
      return hydrateSoundBank(summary)
    },
    loadSoundFont,
    registerSoundFonts: (sources) => {
      library.register(sources)
    },
    registerSoundFontManifest: (input) => library.registerManifest(input),
    loadSoundFontManifest: (input) => library.loadManifest(input),
    preloadSoundFonts: (preloadOpts) => {
      const shouldWarmEngine = defaultTo(preloadOpts?.shouldWarmEngine, true)
      return library.preload({
        ids: preloadOpts?.ids,
        concurrency: preloadOpts?.concurrency,
        shouldVerifySha256: preloadOpts?.shouldVerifySha256,
        signal: preloadOpts?.signal,
        onProgress: preloadOpts?.onProgress,
        onWarm: shouldWarmEngine
          ? async (source) => {
              await loadSoundFont(source)
            }
          : void 0,
      })
    },
    inspectSoundFontsOffline: (ids) => library.inspectOfflineStatus(ids),
    hasSoundFont: (id: string) => activeEngine.hasSoundFont(id),
    unregisterSoundFont: async (id: string) => {
      library.unregister(id)
      await activeEngine.unregisterSoundFont(id)
    },
    listSoundFonts: () => activeEngine.listSoundFonts(),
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
    setLocalAudioMuted: (isMuted: boolean) => activeEngine.setLocalAudioMuted(isMuted),
    getMidiPermissionState,
    requestMidiAccess,
    getWinmmDriverStatus: async (): Promise<WinmmDriverStatus> => ({
      isSupportedOs: false,
      hasEmbeddedDll: false,
      isRegistered: false,
      portName: "MidiStage",
    }),
    installWinmmDriver: async (
      _options?: InstallWinmmDriverOptions,
    ): Promise<WinmmDriverStatus> => {
      throw new Error(
        "winmm_driver_requires_tauri_windows: installing the embedded pure-Rust Windows WinMM driver requires running inside Tauri 2 on Windows",
      )
    },
    uninstallWinmmDriver: async (): Promise<WinmmDriverStatus> => {
      throw new Error(
        "winmm_driver_requires_tauri_windows: uninstalling the Windows WinMM driver requires running inside Tauri 2 on Windows",
      )
    },
    listMidiPorts: async (): Promise<MidiOutputPortInfo[]> => {
      if (isNotNil(midiManager)) {
        return midiManager.listPorts()
      }
      return []
    },
    selectMidiPort: async (target?: string | SelectMidiOutputOptions): Promise<void> => {
      if (isNotNil(midiManager)) {
        const portId = isString(target) ? target : target?.portId
        isExternalMidiPortSelected = midiManager.selectPort(portId)
        await syncEmitExternalMidi()
      }
    },
    createVirtualMidiOutput: async (
      _options?: VirtualMidiOutputOptions,
    ): Promise<VirtualMidiPortInfo> => {
      throw new Error(
        "virtual_midi_unsupported_in_web_midi: browser Web MIDI API cannot create OS virtual MIDI ports; run inside Tauri 2 (macOS/Linux/iOS/Windows) or select an existing virtual MIDI port with selectMidiPort()",
      )
    },
    listMidiInputPorts: async (): Promise<MidiInputPortInfo[]> => {
      if (isNotNil(midiManager)) {
        return midiManager.listInputPorts()
      }
      return []
    },
    selectMidiInputPort: async (inputOpts?: SelectMidiInputOptions): Promise<void> => {
      if (isNil(midiManager)) {
        return
      }
      const shouldRouteToAudio = defaultTo(inputOpts?.shouldRouteToAudio, true)
      const shouldForwardToMidiOut = defaultTo(inputOpts?.shouldForwardToMidiOut, false)
      midiManager.selectInputPort({
        portId: inputOpts?.portId,
        displayName: inputOpts?.displayName,
        onMessage: (message) => {
          if (shouldRouteToAudio) {
            void activeEngine.sendLiveMidi({
              status: message.status,
              data1: message.data1,
              data2: message.data2,
            })
          }
          if (shouldForwardToMidiOut) {
            void sendMidiOut({
              status: message.status,
              data1: message.data1,
              data2: message.data2,
            })
          }
          for (const listener of midiInputListeners) {
            listener(message)
          }
        },
      })
    },
    createVirtualMidiInput: async (
      _options?: VirtualMidiInputOptions,
    ): Promise<VirtualMidiPortInfo> => {
      throw new Error(
        "virtual_midi_unsupported_in_web_midi: browser Web MIDI API cannot create OS virtual MIDI ports; run inside Tauri 2 (macOS/Linux/iOS/Windows) or select an existing virtual MIDI port with selectMidiInputPort({ portId, displayName })",
      )
    },
    subscribeMidiInput,
    onMidiIn: subscribeMidiInput,
    subscribeMidiOutput,
    onMidiOut: subscribeMidiOutput,
    sendMidiOut,
    sendLiveMidi: (message: LiveMidiMessage) => activeEngine.sendLiveMidi(message),
    setLiveSoundFont: (bindingOpts: LiveSoundFontBindingOptions) =>
      activeEngine.setLiveSoundFont(bindingOpts),
    getPlayhead: (): Promise<PlayheadSnapshot> => activeEngine.getPlayhead(),
    subscribePlayhead: (listener: PlayheadListener) => activeEngine.subscribePlayhead(listener),
    dispose: async () => {
      midiInputListeners.clear()
      midiOutputListeners.clear()
      isExternalMidiPortSelected = false
      if (isNotNil(midiManager)) {
        midiManager.disconnectInput()
      }
      await activeEngine.dispose()
    },
  }
}
