import { defaultTo, has } from "es-toolkit/compat"
import { isFunction, isNil, isNotNil, isString } from "es-toolkit/predicate"

import { decodeMidiMessage, decodeMidiOutputMessage } from "../midi-event.js"
import { isTauriRuntime, toErrorMessage } from "../runtime.js"
import { NullSoundBankProvider } from "../soundbank.js"
import { createSoundFontLibrary } from "../soundfont-library.js"
import type { SoundFontLibrary } from "../soundfont-library.js"
import type {
  BarBeatTarget,
  CapabilityAttempt,
  CapabilityReport,
  InstallWinmmDriverOptions,
  LiveMidiMessage,
  LiveSoundFontBindingOptions,
  LoadSummary,
  LoopRangeOptions,
  MetronomeOptions,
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
  ResolvedNativeManifestResult,
  SampleZoneLoadOptions,
  SelectMidiInputOptions,
  SelectMidiOutputOptions,
  SlotBudgetOptions,
  SlotMemoryStats,
  SoundBankProvider,
  SoundFontSlotTarget,
  SoundFontSource,
  TauriInvokeFn,
  TauriInvokeOptions,
  TauriLocalManifestOptions,
  TrackMuteOptions,
  TrackSoloOptions,
  VirtualMidiInputOptions,
  VirtualMidiOutputOptions,
  VirtualMidiPortInfo,
  WebMidiPermissionMode,
  WinmmDriverStatus,
} from "../types.js"
import { WebMidiManager } from "../web/web-midi.js"

const META_HEADER = "x-midistage-meta"

function encodeMetaHeader(meta: Record<string, unknown>): TauriInvokeOptions {
  return {
    headers: {
      [META_HEADER]: encodeURIComponent(JSON.stringify(meta)),
    },
  }
}

function pcmToLittleEndianBytes(pcm: Int16Array | Float32Array): Uint8Array {
  const out = new Uint8Array(pcm.length * 2)
  const view = new DataView(out.buffer)
  if (pcm instanceof Int16Array) {
    for (let i = 0; i < pcm.length; i += 1) {
      view.setInt16(i * 2, defaultTo(pcm[i], 0), true)
    }
    return out
  }
  for (let i = 0; i < pcm.length; i += 1) {
    const raw = defaultTo(pcm[i], 0)
    const clamped = Number.isFinite(raw) ? Math.max(-1, Math.min(1, raw)) : 0
    view.setInt16(i * 2, Math.round(clamped * 32767), true)
  }
  return out
}

function audioBufferToLittleEndianPcmBytes(buffer: AudioBuffer): {
  bytes: Uint8Array
  channels: number
  sampleRate: number
} {
  const ch = Math.min(2, Math.max(1, buffer.numberOfChannels))
  const left = buffer.getChannelData(0)
  const right = ch > 1 ? buffer.getChannelData(1) : void 0
  const out = new Uint8Array(buffer.length * ch * 2)
  const view = new DataView(out.buffer)

  for (let i = 0; i < buffer.length; i += 1) {
    const lRaw = defaultTo(left[i], 0)
    const lSafe = Number.isFinite(lRaw) ? Math.max(-1, Math.min(1, lRaw)) : 0
    const lSample = Math.round(lSafe * 32767)
    if (ch === 1) {
      view.setInt16(i * 2, lSample, true)
    } else {
      const rRaw = isNotNil(right) ? defaultTo(right[i], 0) : lSafe
      const rSafe = Number.isFinite(rRaw) ? Math.max(-1, Math.min(1, rRaw)) : 0
      view.setInt16(i * 4, lSample, true)
      view.setInt16(i * 4 + 2, Math.round(rSafe * 32767), true)
    }
  }
  return {
    bytes: out,
    channels: ch,
    sampleRate: Math.round(buffer.sampleRate),
  }
}

interface NativeAudioStatus {
  isReady: boolean
  sampleRate: number
  deviceName?: string
  attempts: CapabilityAttempt[]
}

interface NativeMidiStatus {
  isReady: boolean
  activePortName?: string
  ports: MidiOutputPortInfo[]
  canCreateVirtualPorts?: boolean
  attempts: CapabilityAttempt[]
}

interface NativeMidiInputPayload {
  status: number
  data1: number
  data2: number
  timestampMicros: number
}

interface NativeMidiOutputPacketPayload {
  sampleOffset: number
  status: number
  data1: number
  data2: number
}

const MIDISTAGE_MIDI_INPUT_EVENT = "midistage://midi-input"
const MIDISTAGE_MIDI_OUTPUT_EVENT = "midistage://midi-output"

interface TauriInternalsEventBridge {
  transformCallback?: (callback: (event: { payload?: unknown }) => void) => number
}

function resolveTauriEventBridge(): TauriInternalsEventBridge | undefined {
  if (!has(globalThis, "__TAURI_INTERNALS__")) {
    return void 0
  }
  const raw = Reflect.get(globalThis, "__TAURI_INTERNALS__")
  if (isNotNil(raw) && has(raw, "transformCallback")) {
    return raw as TauriInternalsEventBridge
  }
  return void 0
}

export interface TauriPlayerOptions {
  preferredOutputDevice?: string
  shouldEnableNativeMidi?: boolean
  isWebMidiEnabled?: boolean
  webMidiPermissionMode?: WebMidiPermissionMode
  soundBankProvider?: SoundBankProvider
  soundFontLibrary?: SoundFontLibrary
  resolveAssetUrl?: (input: string | URL) => string
  playheadPollIntervalMs?: number
  /** Optional custom Tauri 2 invoke bridge (e.g. passed into an isolated iframe by a host reader). */
  tauriInvoke?: TauriInvokeFn
}

function resolveTauriInvoke(customInvoke?: TauriInvokeFn): TauriInvokeFn {
  if (isFunction(customInvoke)) {
    return customInvoke
  }
  if (!isTauriRuntime()) {
    throw new Error("not running inside a Tauri 2 WebView runtime")
  }
  const internals = Reflect.get(globalThis, "__TAURI_INTERNALS__") as unknown
  if (isNotNil(internals) && has(internals, "invoke")) {
    const nativeInvoke = Reflect.get(internals, "invoke") as unknown
    if (isFunction(nativeInvoke)) {
      /* eslint-disable max-params -- Tauri 2 invoke(cmd, args, options) signature is fixed by runtime */
      return (<T>(
        cmd: string,
        args?: Record<string, unknown> | Uint8Array | ArrayBuffer,
        options?: TauriInvokeOptions,
      ) => (nativeInvoke as TauriInvokeFn).call(internals, cmd, args, options)) as TauriInvokeFn
      /* eslint-enable max-params */
    }
  }
  throw new Error("Tauri 2 __TAURI_INTERNALS__.invoke bridge is unavailable")
}

/**
 * Tauri 2 native plugin client (`midistage/tauri`).
 * Directly calls Tauri 2's built-in `window.__TAURI_INTERNALS__.invoke` with raw binary IPC
 * and zero `@tauri-apps/api` package dependency.
 */
export async function createTauriPlayer(options?: TauriPlayerOptions): Promise<PlayerClient> {
  const opts = defaultTo(options, {})
  const invoke = resolveTauriInvoke(opts.tauriInvoke)

  const audioStatus = await invoke<NativeAudioStatus>("plugin:midistage|init_audio", {
    preferredDevice: opts.preferredOutputDevice,
  })
  if (!audioStatus.isReady) {
    throw new Error("tauri-plugin-midistage audio failed to initialize")
  }

  const midiAttempts: CapabilityAttempt[] = []
  let activeMidiBackend: MidiBackendKind = "none"
  let canCreateVirtualPorts = false
  let fallbackWebMidi: WebMidiManager | undefined = void 0
  let isFallbackWebMidiPortSelected = false
  let activeInputDisplayName: string | undefined = void 0
  const shouldEnableMidi = defaultTo(opts.shouldEnableNativeMidi, true)
  const isWebMidiEnabled = defaultTo(opts.isWebMidiEnabled, true)
  const webMidiPermissionMode: WebMidiPermissionMode = !isWebMidiEnabled
    ? "off"
    : defaultTo(opts.webMidiPermissionMode, "lazy")

  if (shouldEnableMidi) {
    try {
      const midiStatus = await invoke<NativeMidiStatus>("plugin:midistage|init_midi")
      midiAttempts.push(...midiStatus.attempts)
      if (midiStatus.isReady) {
        activeMidiBackend = "tauri-native"
        canCreateVirtualPorts = defaultTo(midiStatus.canCreateVirtualPorts, false)
      }
    } catch (error: unknown) {
      midiAttempts.push({
        backend: "tauri-native-midir",
        isOk: false,
        reason: toErrorMessage(error),
      })
    }
  }

  // Independent capability fallback: if native `midir` is unavailable (e.g. older Android API < 29),
  // gracefully probe the current WebView's Web MIDI API while keeping Rust `cpal` native audio!
  if (activeMidiBackend === "none" && webMidiPermissionMode !== "off") {
    const probe = await WebMidiManager.probe({
      shouldPromptIfNeeded: webMidiPermissionMode === "eager",
    })
    midiAttempts.push(probe.attempt)
    if (isNotNil(probe.manager)) {
      fallbackWebMidi = probe.manager
      activeMidiBackend = "web-midi"
    }
  }

  const capabilities: CapabilityReport = {
    audio: {
      activeBackend: "tauri-native",
      attempts: [...audioStatus.attempts],
    },
    midi: {
      activeBackend: activeMidiBackend,
      canCreateVirtualPorts,
      attempts: midiAttempts,
    },
  }

  const provider: SoundBankProvider = defaultTo(
    opts.soundBankProvider,
    new NullSoundBankProvider(),
  )
  const resolveNativeManifest = (
    nativeOpts: TauriLocalManifestOptions,
  ): Promise<ResolvedNativeManifestResult> =>
    invoke<ResolvedNativeManifestResult>("plugin:midistage|resolve_soundfont_manifest", {
      baseDir: defaultTo(nativeOpts.baseDir, "resource"),
      manifestPath: nativeOpts.manifestPath,
    })

  const library = isNotNil(opts.soundFontLibrary)
    ? opts.soundFontLibrary
    : createSoundFontLibrary({
        resolveAssetUrl: opts.resolveAssetUrl,
        resolveNativeManifest,
      })
  if (isNotNil(opts.soundFontLibrary)) {
    library.setNativeManifestResolver(resolveNativeManifest)
  }
  const listeners = new Set<PlayheadListener>()
  const midiInputListeners = new Set<MidiInputListener>()
  const midiOutputListeners = new Set<MidiOutputListener>()
  let nativeMidiEventId: number | undefined = void 0
  let isSubscribingMidiEvent = false
  let nativeMidiOutEventId: number | undefined = void 0
  let isSubscribingMidiOutEvent = false
  let isObservingNativeMidiOut = false

  const ensureNativeMidiEventListener = (): void => {
    if (isNotNil(nativeMidiEventId) || isSubscribingMidiEvent || midiInputListeners.size === 0) {
      return
    }
    const bridge = resolveTauriEventBridge()
    if (isNil(bridge) || !isFunction(bridge.transformCallback)) {
      return
    }
    isSubscribingMidiEvent = true
    const handlerId = bridge.transformCallback((event) => {
      const payload = event.payload as NativeMidiInputPayload | undefined
      if (isNil(payload)) {
        return
      }
      const msg = decodeMidiMessage({
        status: payload.status,
        data1: payload.data1,
        data2: payload.data2,
        timestampMs: payload.timestampMicros / 1000,
        portName: activeInputDisplayName,
      })
      for (const listener of midiInputListeners) {
        listener(msg)
      }
    })
    void invoke<number>("plugin:event|listen", {
      event: MIDISTAGE_MIDI_INPUT_EVENT,
      target: { kind: "Any" },
      handler: handlerId,
    })
      .then((eventId) => {
        nativeMidiEventId = eventId
      })
      .catch(() => void 0)
      .finally(() => {
        isSubscribingMidiEvent = false
      })
  }

  const unlistenNativeMidiEventIfIdle = (): void => {
    if (midiInputListeners.size > 0 || isNil(nativeMidiEventId)) {
      return
    }
    const eventId = nativeMidiEventId
    nativeMidiEventId = void 0
    void invoke<void>("plugin:event|unlisten", {
      event: MIDISTAGE_MIDI_INPUT_EVENT,
      eventId,
    }).catch(() => void 0)
  }

  const ensureNativeMidiOutEventListener = (): void => {
    if (isNotNil(nativeMidiOutEventId) || isSubscribingMidiOutEvent) {
      return
    }
    const bridge = resolveTauriEventBridge()
    if (isNil(bridge) || !isFunction(bridge.transformCallback)) {
      return
    }
    isSubscribingMidiOutEvent = true
    const handlerId = bridge.transformCallback((event) => {
      const batch = event.payload as NativeMidiOutputPacketPayload[] | undefined
      if (isNil(batch) || !Array.isArray(batch) || batch.length === 0) {
        return
      }
      if (isNotNil(fallbackWebMidi) && fallbackWebMidi.hasSelectedPort()) {
        fallbackWebMidi.sendPackets(batch)
      }
      if (midiOutputListeners.size > 0) {
        const nowMs = Date.now()
        for (const pkt of batch) {
          const decoded = decodeMidiOutputMessage({
            sampleOffset: pkt.sampleOffset,
            status: pkt.status,
            data1: pkt.data1,
            data2: pkt.data2,
            timestampMs: nowMs,
          })
          for (const listener of midiOutputListeners) {
            listener(decoded)
          }
        }
      }
    })
    void invoke<number>("plugin:event|listen", {
      event: MIDISTAGE_MIDI_OUTPUT_EVENT,
      target: { kind: "Any" },
      handler: handlerId,
    })
      .then((eventId) => {
        nativeMidiOutEventId = eventId
      })
      .catch(() => void 0)
      .finally(() => {
        isSubscribingMidiOutEvent = false
      })
  }

  const unlistenNativeMidiOutEventIfIdle = (): void => {
    if (midiOutputListeners.size > 0 || isFallbackWebMidiPortSelected || isNil(nativeMidiOutEventId)) {
      return
    }
    const eventId = nativeMidiOutEventId
    nativeMidiOutEventId = void 0
    void invoke<void>("plugin:event|unlisten", {
      event: MIDISTAGE_MIDI_OUTPUT_EVENT,
      eventId,
    }).catch(() => void 0)
  }

  const syncNativeMidiOutObservation = async (): Promise<void> => {
    const shouldObserve = midiOutputListeners.size > 0 ? true : isFallbackWebMidiPortSelected
    if (shouldObserve) {
      ensureNativeMidiOutEventListener()
    } else {
      unlistenNativeMidiOutEventIfIdle()
    }
    if (shouldObserve === isObservingNativeMidiOut) {
      return
    }
    isObservingNativeMidiOut = shouldObserve
    await invoke<void>("plugin:midistage|set_observe_midi_output", {
      isEnabled: shouldObserve,
    }).catch(() => void 0)
  }

  const pollMs = defaultTo(opts.playheadPollIntervalMs, 33)
  let pollTimer: ReturnType<typeof setInterval> | undefined = void 0

  const ensurePolling = (): void => {
    if (isNotNil(pollTimer) || listeners.size === 0) {
      return
    }
    pollTimer = setInterval(() => {
      void invoke<PlayheadSnapshot>("plugin:midistage|get_playhead")
        .then((snap) => {
          for (const listener of listeners) {
            listener(snap)
          }
        })
        .catch(() => void 0)
    }, pollMs)
  }

  const stopPollingIfIdle = (): void => {
    if (listeners.size === 0 && isNotNil(pollTimer)) {
      clearInterval(pollTimer)
      pollTimer = void 0
    }
  }

  const loadSoundFontFull = async (bytes: Uint8Array): Promise<void> => {
    await invoke<number>("plugin:midistage|load_soundfont_bytes", bytes)
  }

  const loadSoundFontSlot = async (slot: SoundFontSlotTarget): Promise<void> => {
    await invoke<void>(
      "plugin:midistage|load_soundfont_slot",
      slot.bytes,
      encodeMetaHeader({ bank: slot.bank, program: slot.program }),
    )
  }

  const loadSoundFont = async (source: SoundFontSource): Promise<RegisteredSoundFontInfo> => {
    const id = source.id.trim()
    if (id.length === 0) {
      throw new Error("loadSoundFont requires a non-empty id")
    }
    library.register(source)
    const kind = defaultTo(source.kind, "sf2")

    if (kind === "sf2" && (await invoke<boolean>("plugin:midistage|has_soundfont", { id }))) {
      const existingList = await invoke<RegisteredSoundFontInfo[]>("plugin:midistage|list_soundfonts")
      const existing = existingList.find((item) => item.id === id)
      if (isNotNil(existing)) {
        return { ...existing, isReusedFromCache: true }
      }
    }

    if (kind === "sf2" && isNotNil(source.filePath)) {
      try {
        return await invoke<RegisteredSoundFontInfo>("plugin:midistage|register_soundfont_file", {
          id,
          filePath: source.filePath,
        })
      } catch (nativeErr: unknown) {
        const hasFallbackList =
          isNotNil(source.fallbackUrls) && source.fallbackUrls.length > 0
        const hasFallback = isNotNil(source.bytes)
          ? true
          : isNotNil(source.url)
            ? true
            : hasFallbackList
              ? true
              : isFunction(source.load)
        if (!hasFallback) {
          throw nativeErr
        }
      }
    }

    if (kind === "synth") {
      if (isNotNil(source.synthPatch)) {
        return invoke<RegisteredSoundFontInfo>("plugin:midistage|register_synth_json", {
          id,
          patch: source.synthPatch,
        })
      }
      if (isNotNil(source.filePath)) {
        try {
          return await invoke<RegisteredSoundFontInfo>("plugin:midistage|register_synth_file", {
            id,
            filePath: source.filePath,
          })
        } catch (nativeErr: unknown) {
          const hasFallbackList =
            isNotNil(source.fallbackUrls) && source.fallbackUrls.length > 0
          const hasFallback = isNotNil(source.bytes)
            ? true
            : isNotNil(source.url)
              ? true
              : hasFallbackList
                ? true
                : isFunction(source.load)
          if (!hasFallback) {
            throw nativeErr
          }
        }
      }
      const jsonBytes = await library.resolveBytes(source)
      return invoke<RegisteredSoundFontInfo>(
        "plugin:midistage|register_synth_json",
        jsonBytes,
        encodeMetaHeader({ id }),
      )
    }

    if (kind === "sample") {
      if (isNotNil(source.pcm)) {
        const rawPcm = pcmToLittleEndianBytes(source.pcm)
        return invoke<RegisteredSoundFontInfo>(
          "plugin:midistage|register_sample_pcm",
          rawPcm,
          encodeMetaHeader({
            id,
            channels: defaultTo(source.channels, 1),
            sampleRate: defaultTo(source.sampleRate, 48_000),
            config: source.sampleConfig,
            shouldReplace: defaultTo(source.shouldReplace, true),
          }),
        )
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
      if (isWav) {
        return invoke<RegisteredSoundFontInfo>(
          "plugin:midistage|register_sample_wav",
          bytes,
          encodeMetaHeader({
            id,
            config: source.sampleConfig,
            shouldReplace: defaultTo(source.shouldReplace, true),
          }),
        )
      }
      const ctx = new globalThis.AudioContext()
      try {
        const decoded = await ctx.decodeAudioData(bytes.slice().buffer)
        const encoded = audioBufferToLittleEndianPcmBytes(decoded)
        return await invoke<RegisteredSoundFontInfo>(
          "plugin:midistage|register_sample_pcm",
          encoded.bytes,
          encodeMetaHeader({
            id,
            channels: encoded.channels,
            sampleRate: encoded.sampleRate,
            config: source.sampleConfig,
            shouldReplace: defaultTo(source.shouldReplace, true),
          }),
        )
      } finally {
        await ctx.close().catch(() => void 0)
      }
    }

    const sf2Bytes = await library.resolveBytes(source)
    return invoke<RegisteredSoundFontInfo>(
      "plugin:midistage|register_soundfont_bytes",
      sf2Bytes,
      encodeMetaHeader({ id }),
    )
  }

  const hydrate = async (summary: LoadSummary): Promise<LoadSummary> => {
    const missing = defaultTo(summary.missingSoundFonts, [])
    const remainingMissing: string[] = []
    const tasks: Promise<void>[] = []
    for (const id of missing) {
      const src = library.get(id)
      if (isNil(src)) {
        remainingMissing.push(id)
        continue
      }
      tasks.push(
        loadSoundFont(src)
          .then(() => void 0)
          .catch(() => {
            remainingMissing.push(id)
          }),
      )
    }
    await Promise.all(tasks)

    await provider.hydrate({
      requiredPrograms: summary.requiredPrograms,
      loadFullSoundFont: loadSoundFontFull,
      loadSoundFontSlot,
      getSlotStats: () => invoke<SlotMemoryStats>("plugin:midistage|get_slot_stats"),
    })
    return {
      ...summary,
      missingSoundFonts: remainingMissing,
    }
  }

  const getMidiPermissionState = async (): Promise<MidiPermissionState> => {
    if (capabilities.midi.activeBackend === "tauri-native") {
      return "native"
    }
    if (isNotNil(fallbackWebMidi)) {
      return "granted"
    }
    return WebMidiManager.queryPermissionState()
  }

  const requestMidiAccess = async (): Promise<MidiPermissionResult> => {
    if (capabilities.midi.activeBackend === "tauri-native") {
      return {
        state: "native",
        activeBackend: "tauri-native",
        isReady: true,
      }
    }
    if (isNotNil(fallbackWebMidi)) {
      return {
        state: "granted",
        activeBackend: "web-midi",
        isReady: true,
      }
    }
    const probe = await WebMidiManager.probe({ shouldPromptIfNeeded: true })
    capabilities.midi.attempts.push(probe.attempt)
    if (isNotNil(probe.manager)) {
      fallbackWebMidi = probe.manager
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
    if (capabilities.midi.activeBackend === "tauri-native") {
      ensureNativeMidiEventListener()
    }
    return () => {
      midiInputListeners.delete(listener)
      unlistenNativeMidiEventIfIdle()
    }
  }

  const subscribeMidiOutput = (listener: MidiOutputListener): (() => void) => {
    midiOutputListeners.add(listener)
    void syncNativeMidiOutObservation()
    return () => {
      midiOutputListeners.delete(listener)
      void syncNativeMidiOutObservation()
    }
  }

  const sendMidiOut = async (message: LiveMidiMessage): Promise<void> => {
    const cleanMsg = {
      status: message.status & 0xff,
      data1: message.data1 & 0x7f,
      data2: message.data2 & 0x7f,
    }
    if (capabilities.midi.activeBackend === "tauri-native") {
      await invoke<void>("plugin:midistage|send_midi_out", cleanMsg)
      return
    }
    if (
      capabilities.midi.activeBackend === "web-midi" &&
      isNotNil(fallbackWebMidi) &&
      fallbackWebMidi.hasSelectedPort()
    ) {
      fallbackWebMidi.sendPackets([cleanMsg])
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
        canCreateVirtualPorts: capabilities.midi.canCreateVirtualPorts,
        attempts: [...capabilities.midi.attempts],
      },
    }),
    loadMidi: async (bytes: Uint8Array) => {
      const summary = await invoke<LoadSummary>("plugin:midistage|load_midi", bytes)
      return hydrate(summary)
    },
    loadScore: async (score: PlaybackScore) => {
      const summary = await invoke<LoadSummary>("plugin:midistage|load_score", { score })
      return hydrate(summary)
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
    hasSoundFont: (id: string) => invoke<boolean>("plugin:midistage|has_soundfont", { id }),
    unregisterSoundFont: async (id: string) => {
      library.unregister(id)
      await invoke<void>("plugin:midistage|unregister_soundfont", { id })
    },
    listSoundFonts: () => invoke<RegisteredSoundFontInfo[]>("plugin:midistage|list_soundfonts"),
    loadSoundFontFull,
    clearSoundFontFull: () => invoke<void>("plugin:midistage|clear_soundfont"),
    loadSoundFontSlot,
    unloadSoundFontSlot: (slot: { bank: number; program: number }) =>
      invoke<void>("plugin:midistage|unload_soundfont_slot", {
        bank: slot.bank,
        program: slot.program,
      }),
    loadSampleZone: async (sampleOpts: SampleZoneLoadOptions) => {
      const shouldReplaceSlot = defaultTo(sampleOpts.shouldReplaceSlot, true)
      if (isNotNil(sampleOpts.wavBytes)) {
        await invoke<void>(
          "plugin:midistage|load_sample_wav_slot",
          sampleOpts.wavBytes,
          encodeMetaHeader({
            bank: sampleOpts.bank,
            program: sampleOpts.program,
            config: sampleOpts.config,
            shouldReplaceSlot,
          }),
        )
        return
      }
      if (isNotNil(sampleOpts.pcm)) {
        const rawPcm = pcmToLittleEndianBytes(sampleOpts.pcm)
        await invoke<void>(
          "plugin:midistage|load_sample_pcm_slot",
          rawPcm,
          encodeMetaHeader({
            bank: sampleOpts.bank,
            program: sampleOpts.program,
            channels: defaultTo(sampleOpts.channels, 1),
            sampleRate: defaultTo(sampleOpts.sampleRate, 48_000),
            config: sampleOpts.config,
            shouldReplaceSlot,
          }),
        )
        return
      }
      if (isNotNil(sampleOpts.audioBytes)) {
        const ctx = new globalThis.AudioContext()
        try {
          const decoded = await ctx.decodeAudioData(sampleOpts.audioBytes.slice().buffer)
          const encoded = audioBufferToLittleEndianPcmBytes(decoded)
          await invoke<void>(
            "plugin:midistage|load_sample_pcm_slot",
            encoded.bytes,
            encodeMetaHeader({
              bank: sampleOpts.bank,
              program: sampleOpts.program,
              channels: encoded.channels,
              sampleRate: encoded.sampleRate,
              config: sampleOpts.config,
              shouldReplaceSlot,
            }),
          )
        } finally {
          await ctx.close().catch(() => void 0)
        }
        return
      }
      throw new Error("loadSampleZone requires one of wavBytes, audioBytes, or pcm")
    },
    unloadSampleSlot: (slot: { bank: number; program: number }) =>
      invoke<void>("plugin:midistage|unload_sample_slot", {
        bank: slot.bank,
        program: slot.program,
      }),
    setSlotBudget: (budget: SlotBudgetOptions) =>
      invoke<void>("plugin:midistage|set_slot_budget", {
        maxSlotCount: budget.maxSlotCount,
        maxSlotBytes: budget.maxSlotBytes,
      }),
    getSlotStats: () => invoke<SlotMemoryStats>("plugin:midistage|get_slot_stats"),
    play: () => invoke<void>("plugin:midistage|play"),
    pause: () => invoke<void>("plugin:midistage|pause"),
    stop: () => invoke<void>("plugin:midistage|stop"),
    seekTick: (tick: number) => invoke<void>("plugin:midistage|seek_tick", { tick }),
    seekSeconds: (seconds: number) => invoke<void>("plugin:midistage|seek_seconds", { seconds }),
    seekBarBeat: (target: BarBeatTarget) =>
      invoke<void>("plugin:midistage|seek_bar_beat", { bar: target.bar, beat: target.beat }),
    setSpeedRatio: (ratio: number) => invoke<void>("plugin:midistage|set_speed_ratio", { ratio }),
    setTranspose: (semitones: number) =>
      invoke<void>("plugin:midistage|set_transpose", { semitones }),
    setLoopRange: (range?: LoopRangeOptions) => {
      if (isNil(range)) {
        return invoke<void>("plugin:midistage|set_loop_range", {
          startTick: void 0,
          endTick: void 0,
        })
      }
      return invoke<void>("plugin:midistage|set_loop_range", {
        startTick: range.startTick,
        endTick: range.endTick,
      })
    },
    setTrackMute: (muteOpts: TrackMuteOptions) =>
      invoke<void>("plugin:midistage|set_track_mute", {
        trackIndex: muteOpts.trackIndex,
        isMuted: muteOpts.isMuted,
      }),
    setTrackSolo: (soloOpts: TrackSoloOptions) =>
      invoke<void>("plugin:midistage|set_track_solo", {
        trackIndex: soloOpts.trackIndex,
        isSolo: soloOpts.isSolo,
      }),
    setMetronome: (metroOpts: MetronomeOptions) =>
      invoke<void>("plugin:midistage|set_metronome", {
        isEnabled: metroOpts.isEnabled,
        volume: defaultTo(metroOpts.volume, 0.8),
      }),
    setLocalAudioMuted: (isMuted: boolean) =>
      invoke<void>("plugin:midistage|set_local_audio_muted", { isMuted }),
    getMidiPermissionState,
    requestMidiAccess,
    getWinmmDriverStatus: () =>
      invoke<WinmmDriverStatus>("plugin:midistage|get_winmm_driver_status"),
    installWinmmDriver: (installOpts?: InstallWinmmDriverOptions) =>
      invoke<WinmmDriverStatus>("plugin:midistage|install_winmm_driver", {
        portName: installOpts?.portName,
      }),
    uninstallWinmmDriver: () =>
      invoke<WinmmDriverStatus>("plugin:midistage|uninstall_winmm_driver"),
    listMidiPorts: async () => {
      if (capabilities.midi.activeBackend === "web-midi" && isNotNil(fallbackWebMidi)) {
        return fallbackWebMidi.listPorts()
      }
      if (capabilities.midi.activeBackend === "none") {
        return []
      }
      return invoke<MidiOutputPortInfo[]>("plugin:midistage|list_midi_ports")
    },
    selectMidiPort: async (target?: string | SelectMidiOutputOptions) => {
      const portId = isString(target) ? target : target?.portId
      const displayName = isString(target) ? void 0 : target?.displayName
      const clientName = isString(target) ? void 0 : target?.clientName
      if (capabilities.midi.activeBackend === "web-midi" && isNotNil(fallbackWebMidi)) {
        isFallbackWebMidiPortSelected = fallbackWebMidi.selectPort(portId)
        await syncNativeMidiOutObservation()
        return
      }
      if (capabilities.midi.activeBackend === "none") {
        return
      }
      if (isNil(portId)) {
        await invoke<string | null>("plugin:midistage|select_midi_port", {
          portIndex: void 0,
          displayName: void 0,
          clientName: void 0,
        })
        return
      }
      const ports = await invoke<MidiOutputPortInfo[]>("plugin:midistage|list_midi_ports")
      const matched = ports.find((p) => p.id === portId)
      if (isNil(matched)) {
        throw new Error(`native MIDI port not found: ${portId}`)
      }
      await invoke<string | null>("plugin:midistage|select_midi_port", {
        portIndex: matched.index,
        displayName,
        clientName,
      })
    },
    createVirtualMidiOutput: async (
      virtualOpts?: VirtualMidiOutputOptions,
    ): Promise<VirtualMidiPortInfo> => {
      if (capabilities.midi.activeBackend !== "tauri-native") {
        throw new Error(
          "virtual_midi_requires_tauri_native: creating virtual OS MIDI output ports requires active Tauri native MIDI backend",
        )
      }
      return invoke<VirtualMidiPortInfo>("plugin:midistage|create_virtual_midi_output", {
        name: virtualOpts?.name,
        clientName: virtualOpts?.clientName,
      })
    },
    listMidiInputPorts: async () => {
      if (capabilities.midi.activeBackend === "web-midi" && isNotNil(fallbackWebMidi)) {
        return fallbackWebMidi.listInputPorts()
      }
      if (capabilities.midi.activeBackend === "none") {
        return []
      }
      return invoke<MidiInputPortInfo[]>("plugin:midistage|list_midi_input_ports")
    },
    selectMidiInputPort: async (inputOpts?: SelectMidiInputOptions) => {
      const portId = inputOpts?.portId
      const displayName = inputOpts?.displayName
      const clientName = inputOpts?.clientName
      const shouldRouteToAudio = defaultTo(inputOpts?.shouldRouteToAudio, true)
      const shouldForwardToMidiOut = defaultTo(inputOpts?.shouldForwardToMidiOut, false)
      if (capabilities.midi.activeBackend === "web-midi" && isNotNil(fallbackWebMidi)) {
        const isConnected = fallbackWebMidi.selectInputPort({
          portId,
          displayName,
          onMessage: (message) => {
            if (shouldRouteToAudio) {
              void invoke<void>("plugin:midistage|send_live_midi", {
                status: message.status,
                data1: message.data1,
                data2: message.data2,
              }).catch(() => void 0)
            }
            if (shouldForwardToMidiOut) {
              void sendMidiOut({
                status: message.status,
                data1: message.data1,
                data2: message.data2,
              }).catch(() => void 0)
            }
            for (const listener of midiInputListeners) {
              listener(message)
            }
          },
        })
        activeInputDisplayName = isConnected ? displayName : void 0
        return
      }
      if (capabilities.midi.activeBackend === "none") {
        activeInputDisplayName = void 0
        return
      }
      if (isNil(portId)) {
        activeInputDisplayName = void 0
        await invoke<string | null>("plugin:midistage|select_midi_input_port", {
          portIndex: void 0,
          displayName: void 0,
          clientName: void 0,
          shouldRouteToAudio,
          shouldForwardToMidiOut: false,
        })
        return
      }
      const ports = await invoke<MidiInputPortInfo[]>("plugin:midistage|list_midi_input_ports")
      const matched = ports.find((p) => p.id === portId)
      if (isNil(matched)) {
        throw new Error(`native MIDI input port not found: ${portId}`)
      }
      const selectedName = await invoke<string | null>("plugin:midistage|select_midi_input_port", {
        portIndex: matched.index,
        displayName,
        clientName,
        shouldRouteToAudio,
        shouldForwardToMidiOut,
      })
      activeInputDisplayName = isNotNil(selectedName) ? selectedName : matched.name
    },
    createVirtualMidiInput: async (
      virtualOpts?: VirtualMidiInputOptions,
    ): Promise<VirtualMidiPortInfo> => {
      if (capabilities.midi.activeBackend !== "tauri-native") {
        throw new Error(
          "virtual_midi_requires_tauri_native: creating virtual OS MIDI input ports requires active Tauri native MIDI backend",
        )
      }
      const shouldRouteToAudio = defaultTo(virtualOpts?.shouldRouteToAudio, true)
      const shouldForwardToMidiOut = defaultTo(virtualOpts?.shouldForwardToMidiOut, false)
      const created = await invoke<VirtualMidiPortInfo>(
        "plugin:midistage|create_virtual_midi_input",
        {
          name: virtualOpts?.name,
          clientName: virtualOpts?.clientName,
          shouldRouteToAudio,
          shouldForwardToMidiOut,
        },
      )
      activeInputDisplayName = created.name
      if (midiInputListeners.size > 0) {
        ensureNativeMidiEventListener()
      }
      return created
    },
    subscribeMidiInput,
    onMidiIn: subscribeMidiInput,
    subscribeMidiOutput,
    onMidiOut: subscribeMidiOutput,
    sendMidiOut,
    sendLiveMidi: (message: LiveMidiMessage) =>
      invoke<void>("plugin:midistage|send_live_midi", {
        status: message.status,
        data1: message.data1,
        data2: message.data2,
      }),
    setLiveSoundFont: (bindingOpts: LiveSoundFontBindingOptions) =>
      invoke<void>("plugin:midistage|set_live_soundfont", {
        channel: bindingOpts.channel,
        soundFontId: bindingOpts.soundFontId,
      }),
    getPlayhead: () => invoke<PlayheadSnapshot>("plugin:midistage|get_playhead"),
    subscribePlayhead: (listener: PlayheadListener) => {
      listeners.add(listener)
      ensurePolling()
      return () => {
        listeners.delete(listener)
        stopPollingIfIdle()
      }
    },
    dispose: async () => {
      if (isNotNil(pollTimer)) {
        clearInterval(pollTimer)
        pollTimer = void 0
      }
      listeners.clear()
      midiInputListeners.clear()
      midiOutputListeners.clear()
      activeInputDisplayName = void 0
      isFallbackWebMidiPortSelected = false
      if (isNotNil(fallbackWebMidi)) {
        fallbackWebMidi.disconnectInput()
      }
      unlistenNativeMidiEventIfIdle()
      await syncNativeMidiOutObservation()
      await invoke<string | null>("plugin:midistage|select_midi_input_port", {
        portIndex: void 0,
        shouldRouteToAudio: false,
        shouldForwardToMidiOut: false,
      }).catch(() => void 0)
      await invoke<void>("plugin:midistage|stop").catch(() => void 0)
    },
  }
}
