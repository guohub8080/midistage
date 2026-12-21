import { defaultTo } from "es-toolkit/compat"
import { isFunction } from "es-toolkit/predicate"

import { isTauriRuntime, toErrorMessage } from "./runtime.js"
import type { CapabilityAttempt, CreatePlayerOptions, PlayerClient } from "./types.js"
import { createWebPlayer } from "./web/index.js"

export { isTauriRuntime } from "./runtime.js"
export {
  NullSoundBankProvider,
  SingleFileSoundBankProvider,
  SplitManifestSoundBankProvider,
} from "./soundbank.js"
export {
  BrowserCacheApiSoundBankCache,
  createDefaultSoundBankCache,
  IndexedDbSoundBankCache,
  MemorySoundBankCache,
} from "./soundbank-cache.js"
export type {
  SoundBankCache,
  SoundBankCacheEntry,
  SoundBankCacheOptions,
} from "./soundbank-cache.js"
export {
  createSoundFontLibrary,
  SoundFontLibrary,
} from "./soundfont-library.js"
export type {
  AssetUrlResolver,
  ResolveBytesWithProgressOptions,
  ResolvedBytesResult,
  SoundFontLibraryOptions,
  SoundFontLibraryStats,
} from "./soundfont-library.js"
export {
  BUILTIN_SYNTH_IDS,
  BUILTIN_SYNTH_PRESETS,
  isBuiltinSynthId,
} from "./builtins.js"
export type {
  BuiltinSynthCategory,
  BuiltinSynthEngine,
  BuiltinSynthId,
  BuiltinSynthPresetInfo,
} from "./builtins.js"
export {
  decodeMidiMessage,
  decodeMidiOutputMessage,
  decodePackedMidiOutBatch,
} from "./midi-event.js"
export { computeSha256Hex, computeSha256HexSync } from "./sha256.js"
export { createWebPlayer } from "./web/index.js"
export type * from "./types.js"

/**
 * Unified framework-agnostic entry (`midistage`):
 * Negotiates capabilities in strict priority order on the frontend SDK layer:
 *   Audio: `tauri-native` (cpal) -> `web-wasm-worklet` -> `silent-clock`
 *   MIDI:  `tauri-native` (midir) -> `web-midi` -> `none`
 *
 * Every attempted backend and failure reason is preserved in `player.getCapabilities()`.
 */
export async function createPlayer(options?: CreatePlayerOptions): Promise<PlayerClient> {
  const opts = defaultTo(options, {})
  const priorAudioAttempts: CapabilityAttempt[] = []
  const priorMidiAttempts: CapabilityAttempt[] = []

  const shouldPreferNativeAudio = defaultTo(opts.shouldPreferNativeAudio, true)
  const shouldPreferNativeMidi = defaultTo(opts.shouldPreferNativeMidi, true)

  if (shouldPreferNativeAudio && (isTauriRuntime() || isFunction(opts.tauriInvoke))) {
    try {
      const tauriMod = await import("./tauri/index.js")
      return await tauriMod.createTauriPlayer({
        preferredOutputDevice: opts.preferredNativeOutputDevice,
        shouldEnableNativeMidi: shouldPreferNativeMidi,
        isWebMidiEnabled: opts.isWebMidiEnabled,
        webMidiPermissionMode: opts.webMidiPermissionMode,
        soundBankProvider: opts.soundBankProvider,
        soundFontLibrary: opts.soundFontLibrary,
        resolveAssetUrl: opts.resolveAssetUrl,
        tauriInvoke: opts.tauriInvoke,
      })
    } catch (error: unknown) {
      const reason = toErrorMessage(error)
      priorAudioAttempts.push({
        backend: "tauri-native",
        isOk: false,
        reason,
      })
      if (shouldPreferNativeMidi) {
        priorMidiAttempts.push({
          backend: "tauri-native",
          isOk: false,
          reason,
        })
      }
    }
  } else if (shouldPreferNativeAudio) {
    priorAudioAttempts.push({
      backend: "tauri-native",
      isOk: false,
      reason: "not running inside a Tauri 2 WebView runtime",
    })
    if (shouldPreferNativeMidi) {
      priorMidiAttempts.push({
        backend: "tauri-native",
        isOk: false,
        reason: "not running inside a Tauri 2 WebView runtime",
      })
    }
  }

  return createWebPlayer({
    ...opts,
    priorAudioAttempts,
    priorMidiAttempts,
  })
}
