import { defaultTo } from "es-toolkit/compat"
import { isNil, isNotNil } from "es-toolkit/predicate"

import { isTauriRuntime, toErrorMessage } from "../runtime.js"
import { NullSoundBankProvider } from "../soundbank.js"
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
  SoundBankProvider,
  SoundFontSlotTarget,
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

  const hydrate = async (summary: LoadSummary): Promise<void> => {
    await provider.hydrate({
      requiredPrograms: summary.requiredPrograms,
      loadFullSoundFont: loadSoundFontFull,
      loadSoundFontSlot,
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
      const summary = await invoke<LoadSummary>("plugin:midistage|load_midi", {
        bytes: Array.from(bytes),
      })
      await hydrate(summary)
      return summary
    },
    loadScore: async (score: PlaybackScore) => {
      const summary = await invoke<LoadSummary>("plugin:midistage|load_score", { score })
      await hydrate(summary)
      return summary
    },
    loadSoundFontFull,
    clearSoundFontFull: () => invoke<void>("plugin:midistage|clear_soundfont"),
    loadSoundFontSlot,
    unloadSoundFontSlot: (slot: { bank: number; program: number }) =>
      invoke<void>("plugin:midistage|unload_soundfont_slot", {
        bank: slot.bank,
        program: slot.program,
      }),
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
