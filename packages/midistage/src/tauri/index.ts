import { defaultTo } from "es-toolkit/compat"
import { isNil, isNotNil } from "es-toolkit/predicate"

import { isTauriRuntime, toErrorMessage } from "../runtime.js"
import { NullSoundBankProvider } from "../soundbank.js"
import { createSoundFontLibrary } from "../soundfont-library.js"
import type { SoundFontLibrary } from "../soundfont-library.js"
import type {
  BarBeatTarget,
  CapabilityAttempt,
  CapabilityReport,
  LoadSummary,
  LoopRangeOptions,
  MetronomeOptions,
  MidiBackendKind,
  MidiOutputPortInfo,
  PlaybackScore,
  PlayerClient,
  PlayheadListener,
  PlayheadSnapshot,
  RegisteredSoundFontInfo,
  SampleZoneLoadOptions,
  SlotBudgetOptions,
  SlotMemoryStats,
  SoundBankProvider,
  SoundFontSlotTarget,
  SoundFontSource,
  TrackMuteOptions,
  TrackSoloOptions,
} from "../types.js"

// eslint-disable-next-line max-params -- Tauri invoke(cmd, args) signature is fixed by @tauri-apps/api/core
type TauriInvokeFn = <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>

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
  attempts: CapabilityAttempt[]
}

export interface TauriPlayerOptions {
  preferredOutputDevice?: string
  shouldEnableNativeMidi?: boolean
  soundBankProvider?: SoundBankProvider
  soundFontLibrary?: SoundFontLibrary
  resolveAssetUrl?: (input: string | URL) => string
  playheadPollIntervalMs?: number
}

async function loadTauriInvoke(): Promise<TauriInvokeFn> {
  if (!isTauriRuntime()) {
    throw new Error("not running inside a Tauri 2 WebView runtime")
  }
  const coreModule = (await import("@tauri-apps/api/core")) as { invoke: TauriInvokeFn }
  return coreModule.invoke
}

/**
 * Tauri 2 native plugin client (`midistage/tauri`).
 * Requires `tauri-plugin-midistage` registered in the host's `src-tauri` app.
 */
export async function createTauriPlayer(options?: TauriPlayerOptions): Promise<PlayerClient> {
  const opts = defaultTo(options, {})
  const invoke = await loadTauriInvoke()

  const audioStatus = await invoke<NativeAudioStatus>("plugin:midistage|init_audio", {
    preferredDevice: opts.preferredOutputDevice,
  })
  if (!audioStatus.isReady) {
    throw new Error("tauri-plugin-midistage audio failed to initialize")
  }

  const midiAttempts: CapabilityAttempt[] = []
  let activeMidiBackend: MidiBackendKind = "none"
  const shouldEnableMidi = defaultTo(opts.shouldEnableNativeMidi, true)

  if (shouldEnableMidi) {
    try {
      const midiStatus = await invoke<NativeMidiStatus>("plugin:midistage|init_midi")
      midiAttempts.push(...midiStatus.attempts)
      if (midiStatus.isReady) {
        activeMidiBackend = "tauri-native"
      }
    } catch (error: unknown) {
      midiAttempts.push({
        backend: "tauri-native-midir",
        isOk: false,
        reason: toErrorMessage(error),
      })
    }
  }

  const capabilities: CapabilityReport = {
    audio: {
      activeBackend: "tauri-native",
      attempts: [...audioStatus.attempts],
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
  const library = defaultTo(
    opts.soundFontLibrary,
    createSoundFontLibrary({ resolveAssetUrl: opts.resolveAssetUrl }),
  )
  const listeners = new Set<PlayheadListener>()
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
    await invoke<number>("plugin:midistage|load_soundfont_bytes", {
      bytes: Array.from(bytes),
    })
  }

  const loadSoundFontSlot = async (slot: SoundFontSlotTarget): Promise<void> => {
    await invoke<void>("plugin:midistage|load_soundfont_slot", {
      bank: slot.bank,
      program: slot.program,
      bytes: Array.from(slot.bytes),
    })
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
      return invoke<RegisteredSoundFontInfo>("plugin:midistage|register_soundfont_file", {
        id,
        filePath: source.filePath,
      })
    }

    if (kind === "sample") {
      if (isNotNil(source.pcm)) {
        const pcmArr: number[] = []
        if (source.pcm instanceof Int16Array) {
          for (let i = 0; i < source.pcm.length; i += 1) {
            pcmArr.push(defaultTo(source.pcm[i], 0))
          }
        } else {
          for (let i = 0; i < source.pcm.length; i += 1) {
            const raw = defaultTo(source.pcm[i], 0)
            const clamped = Number.isFinite(raw) ? Math.max(-1, Math.min(1, raw)) : 0
            pcmArr.push(Math.round(clamped * 32767))
          }
        }
        return invoke<RegisteredSoundFontInfo>("plugin:midistage|register_sample_pcm", {
          id,
          pcmI16: pcmArr,
          channels: defaultTo(source.channels, 1),
          sampleRate: defaultTo(source.sampleRate, 48_000),
          config: source.sampleConfig,
          shouldReplace: defaultTo(source.shouldReplace, true),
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
      if (isWav) {
        return invoke<RegisteredSoundFontInfo>("plugin:midistage|register_sample_wav", {
          id,
          bytes: Array.from(bytes),
          config: source.sampleConfig,
          shouldReplace: defaultTo(source.shouldReplace, true),
        })
      }
      const ctx = new globalThis.AudioContext()
      try {
        const decoded = await ctx.decodeAudioData(bytes.slice().buffer)
        const ch = Math.min(2, Math.max(1, decoded.numberOfChannels))
        const left = decoded.getChannelData(0)
        const right = ch > 1 ? decoded.getChannelData(1) : void 0
        const pcmArr: number[] = []
        for (let i = 0; i < decoded.length; i += 1) {
          const l = defaultTo(left[i], 0)
          pcmArr.push(Math.round((Number.isFinite(l) ? Math.max(-1, Math.min(1, l)) : 0) * 32767))
          if (ch > 1) {
            const r = isNotNil(right) ? defaultTo(right[i], 0) : l
            pcmArr.push(Math.round((Number.isFinite(r) ? Math.max(-1, Math.min(1, r)) : 0) * 32767))
          }
        }
        return await invoke<RegisteredSoundFontInfo>("plugin:midistage|register_sample_pcm", {
          id,
          pcmI16: pcmArr,
          channels: ch,
          sampleRate: Math.round(decoded.sampleRate),
          config: source.sampleConfig,
          shouldReplace: defaultTo(source.shouldReplace, true),
        })
      } finally {
        await ctx.close().catch(() => void 0)
      }
    }

    const sf2Bytes = await library.resolveBytes(source)
    return invoke<RegisteredSoundFontInfo>("plugin:midistage|register_soundfont_bytes", {
      id,
      bytes: Array.from(sf2Bytes),
    })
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
      const summary = await invoke<LoadSummary>("plugin:midistage|load_midi", {
        bytes: Array.from(bytes),
      })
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
        await invoke<void>("plugin:midistage|load_sample_wav_slot", {
          bank: sampleOpts.bank,
          program: sampleOpts.program,
          bytes: Array.from(sampleOpts.wavBytes),
          config: sampleOpts.config,
          shouldReplaceSlot,
        })
        return
      }
      if (isNotNil(sampleOpts.pcm)) {
        const pcmArr: number[] = []
        if (sampleOpts.pcm instanceof Int16Array) {
          for (let i = 0; i < sampleOpts.pcm.length; i += 1) {
            pcmArr.push(defaultTo(sampleOpts.pcm[i], 0))
          }
        } else {
          for (let i = 0; i < sampleOpts.pcm.length; i += 1) {
            const raw = defaultTo(sampleOpts.pcm[i], 0)
            const clamped = Number.isFinite(raw) ? Math.max(-1, Math.min(1, raw)) : 0
            pcmArr.push(Math.round(clamped * 32767))
          }
        }
        await invoke<void>("plugin:midistage|load_sample_pcm_slot", {
          bank: sampleOpts.bank,
          program: sampleOpts.program,
          pcmI16: pcmArr,
          channels: defaultTo(sampleOpts.channels, 1),
          sampleRate: defaultTo(sampleOpts.sampleRate, 48_000),
          config: sampleOpts.config,
          shouldReplaceSlot,
        })
        return
      }
      if (isNotNil(sampleOpts.audioBytes)) {
        const ctx = new globalThis.AudioContext()
        try {
          const decoded = await ctx.decodeAudioData(sampleOpts.audioBytes.slice().buffer)
          const ch = Math.min(2, Math.max(1, decoded.numberOfChannels))
          const left = decoded.getChannelData(0)
          const right = ch > 1 ? decoded.getChannelData(1) : void 0
          const pcmArr: number[] = []
          for (let i = 0; i < decoded.length; i += 1) {
            const l = defaultTo(left[i], 0)
            pcmArr.push(Math.round((Number.isFinite(l) ? Math.max(-1, Math.min(1, l)) : 0) * 32767))
            if (ch > 1) {
              const r = isNotNil(right) ? defaultTo(right[i], 0) : l
              pcmArr.push(Math.round((Number.isFinite(r) ? Math.max(-1, Math.min(1, r)) : 0) * 32767))
            }
          }
          await invoke<void>("plugin:midistage|load_sample_pcm_slot", {
            bank: sampleOpts.bank,
            program: sampleOpts.program,
            pcmI16: pcmArr,
            channels: ch,
            sampleRate: Math.round(decoded.sampleRate),
            config: sampleOpts.config,
            shouldReplaceSlot,
          })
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
    listMidiPorts: () => invoke<MidiOutputPortInfo[]>("plugin:midistage|list_midi_ports"),
    selectMidiPort: async (portId?: string) => {
      if (isNil(portId)) {
        await invoke<string | null>("plugin:midistage|select_midi_port", { portIndex: void 0 })
        return
      }
      const ports = await invoke<MidiOutputPortInfo[]>("plugin:midistage|list_midi_ports")
      const matched = ports.find((p) => p.id === portId)
      if (isNil(matched)) {
        throw new Error(`native MIDI port not found: ${portId}`)
      }
      await invoke<string | null>("plugin:midistage|select_midi_port", {
        portIndex: matched.index,
      })
    },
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
      await invoke<void>("plugin:midistage|stop").catch(() => void 0)
    },
  }
}
