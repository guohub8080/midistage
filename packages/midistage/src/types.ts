export type TempoCurveKind = "step" | "linear_bpm"

export interface TempoPoint {
  tick: number
  bpm: number
  curve?: TempoCurveKind
}

export interface TimeSignaturePoint {
  tick: number
  numerator: number
  denominator: number
  customBarTicks?: number
}

export interface ScoreNote {
  startTick: number
  durationTicks: number
  pitch: number
  velocity: number
  channel?: number
  noteId?: string
  measureId?: string
}

export type ScoreControlKind =
  | { type: "bank_select_msb"; value: number }
  | { type: "bank_select_lsb"; value: number }
  | { type: "program_change"; program: number }
  | { type: "control_change"; controller: number; value: number }
  | { type: "pitch_bend"; value: number }

export interface ScoreControlEvent {
  tick: number
  channel?: number
  kind: ScoreControlKind
}

export interface ScoreTrack {
  id?: string
  name?: string
  defaultChannel?: number
  defaultBank?: number
  defaultProgram?: number
  /** Optional named SoundFont or Sampler ID registered via `loadSoundFont` / `registerSoundFonts`. */
  soundFontId?: string
  notes: ScoreNote[]
  controls?: ScoreControlEvent[]
}

export interface PlaybackScore {
  ppqn: number
  /** Optional score-wide default SoundFont or Sampler ID for tracks without an explicit `soundFontId`. */
  defaultSoundFontId?: string
  timeSignatures?: TimeSignaturePoint[]
  tempoEvents?: TempoPoint[]
  tracks: ScoreTrack[]
}

export interface RequiredProgram {
  bank: number
  program: number
  minNote: number
  maxNote: number
}

export interface TrackSummary {
  trackIndex: number
  name: string
  channels: number[]
  noteCount: number
  isMuted: boolean
  isSolo: boolean
  soundFontId?: string
}

export interface LoadSummary {
  ppqn: number
  durationTicks: number
  durationSeconds: number
  tracks: TrackSummary[]
  requiredPrograms: RequiredProgram[]
  requiredSoundFonts: string[]
  missingSoundFonts: string[]
}

export type SynthWaveShape = "sine" | "triangle" | "saw" | "pulse" | "noise"
export type SynthFilterKind = "lowpass" | "bandpass" | "highpass"
export type SynthFmAlgorithm = "stack" | "dual_pair" | "branch" | "parallel"

export interface SynthAdsrConfig {
  attackSec?: number
  decaySec?: number
  sustainLevel?: number
  releaseSec?: number
}

export interface SynthFmOperatorConfig {
  ratio?: number
  detuneCents?: number
  level?: number
  velocitySens?: number
  envelope?: SynthAdsrConfig
}

export interface SynthPatchBase {
  version?: 1
  name?: string
  gain?: number
  polyphony?: number
  pitchBendSemitones?: number
  stereoSpread?: number
}

export interface ChiptuneSynthPatch extends SynthPatchBase {
  engine: "chiptune"
  waveform?: SynthWaveShape
  dutyCycle?: number
  pwmDepth?: number
  pwmRateHz?: number
  vibratoDepthCents?: number
  vibratoRateHz?: number
  arpeggioSemitones?: number[]
  arpeggioRateHz?: number
  bitCrushSteps?: number
  envelope?: SynthAdsrConfig
}

export interface SubtractiveSynthPatch extends SynthPatchBase {
  engine: "subtractive"
  osc1Wave?: SynthWaveShape
  osc2Wave?: SynthWaveShape
  osc2Semitones?: number
  osc2DetuneCents?: number
  osc2Mix?: number
  pulseWidth?: number
  subMix?: number
  noiseMix?: number
  filterKind?: SynthFilterKind
  cutoffHz?: number
  resonance?: number
  filterEnvAmountHz?: number
  keyTrack?: number
  filterEnvelope?: SynthAdsrConfig
  lfoRateHz?: number
  lfoPitchCents?: number
  lfoFilterHz?: number
  lfoDelaySec?: number
  bodyFormantHz?: number
  bodyFormantMix?: number
  envelope?: SynthAdsrConfig
}

export interface FmSynthPatch extends SynthPatchBase {
  engine: "fm"
  algorithm?: SynthFmAlgorithm
  feedback?: number
  modulationIndex?: number
  operators?: [
    SynthFmOperatorConfig,
    SynthFmOperatorConfig,
    SynthFmOperatorConfig,
    SynthFmOperatorConfig,
  ]
}

export interface PluckSynthPatch extends SynthPatchBase {
  engine: "pluck"
  pickPosition?: number
  damping?: number
  decay?: number
  brightness?: number
  excitationNoise?: number
  excitationSaw?: number
  bodyResonanceHz?: number
  bodyResonanceMix?: number
  unisonDetuneCents?: number
  hammerSoftness?: number
  releaseSec?: number
}

export interface DrumKitSynthPatch extends SynthPatchBase {
  engine: "drum_kit"
  punch?: number
  tone?: number
  decayScale?: number
  snareSnap?: number
  hatBrightness?: number
  metallicMix?: number
}

export type SynthPatch =
  | ChiptuneSynthPatch
  | SubtractiveSynthPatch
  | FmSynthPatch
  | PluckSynthPatch
  | DrumKitSynthPatch

export interface RegisteredSoundFontInfo {
  id: string
  kind: "sf2" | "sampler" | "synth"
  sha256: string
  approxBytes: number
  presetCount: number
  isReusedFromCache: boolean
}

export interface SoundFontSource {
  /** Custom unique ID inside midistage (e.g. `"expub/piano-ydp"` or `"expub/synth/va-warm-pad"`). */
  id: string
  /** `"sf2"` (default) for SoundFont 2/3 banks, `"sample"` for Sampler instruments, or `"synth"` for 0 KB algorithmic synths. */
  kind?: "sf2" | "sample" | "synth"
  /** Remote CDN URL, relative book path (via `resolveAssetUrl`), or decrypted `blob:` URL. */
  url?: string | URL
  /**
   * Ordered fallback URLs tried automatically if the primary `url` fails (HTTP error, network error,
   * or SHA-256 mismatch). Used by local-first -> CDN-fallback layered manifests.
   */
  fallbackUrls?: readonly (string | URL)[]
  /**
   * True when this source originates from a locally bundled offline asset directory
   * (e.g. materialized via `expub-soundfont/scripts/bundle-offline.mjs`).
   */
  isBundledLocal?: boolean
  /** Raw `.sf2` / `.wav` / audio bytes (e.g. bundled asset or user drag-and-drop). */
  bytes?: Uint8Array
  /** Optional local filesystem path for Tauri native zero-JS-copy loading. */
  filePath?: string
  /** Lazy async loader (e.g. reading from an ExPubBook or custom virtual archive on demand). */
  load?: () => Promise<Uint8Array | ArrayBuffer>
  /** Optional SHA-256 content fingerprint for immutable cross-score caching & deduplication. */
  sha256?: string
  /** Optional known size in bytes (used for aggregate progress bars before HTTP headers arrive). */
  sizeBytes?: number
  /** Optional human-readable instrument label (e.g. "Steinway Model D"). */
  label?: string
  /** Whether this asset is required for full playback (default true). */
  isRequired?: boolean
  /**
   * Whether to persist fetched bytes in the local `SoundBankCache`.
   * Automatically `false` for `blob:` / `data:` URLs (safe for ExPubBook encrypted `assets-enc/`).
   */
  shouldPersistCache?: boolean
  /** Sampler options when `kind === "sample"`. */
  sampleConfig?: SampleZoneConfig
  /** Hint for `"sample"` bytes when using `bytes` / `url` / `load`: `"wav"` (Rust WAV) or `"audio"` (AudioContext decode). */
  sampleFormat?: "wav" | "audio"
  /** Pre-decoded interleaved PCM when `kind === "sample"`. */
  pcm?: Int16Array | Float32Array
  sampleRate?: number
  channels?: number
  /** When `kind === "sample"`, whether to replace existing zones under `id` (default `true`; `false` layers zones). */
  shouldReplace?: boolean
  /** Inline declarative algorithmic synth patch when `kind === "synth"`. */
  synthPatch?: SynthPatch
}

/**
 * Declarative entry inside a `SoundAssetManifest` JSON document (can be bundled inside a book
 * such as `assets/soundfonts.json` or hosted on a shared CDN).
 */
export interface SoundAssetManifestEntry {
  /** Custom namespaced ID in midistage (e.g. `"expub/piano-ydp"` or `"expub/synth/pluck-pipa"`). */
  id: string
  kind?: "sf2" | "sample" | "synth"
  /** Relative path (resolved via manifest `baseUrl` / `resolveAssetUrl`) or absolute CDN/blob URL. */
  url?: string
  /** Alias for relative path inside a manifest directory. */
  file?: string
  /** Expected lowercase/uppercase hex SHA-256 digest for immutable caching & integrity verification. */
  sha256?: string
  /** Optional byte-size hint for accurate aggregate progress bars before headers arrive. */
  sizeBytes?: number
  /** Optional human-readable label for UI display. */
  label?: string
  /** Whether this asset is required for full playback (default `true`). */
  isRequired?: boolean
  shouldPersistCache?: boolean
  sampleConfig?: SampleZoneConfig
  sampleFormat?: "wav" | "audio"
  shouldReplace?: boolean
  synthPatch?: SynthPatch
}

export interface SoundAssetManifest {
  version: 1
  /** Optional base URL / relative prefix for `file` / `url` entries. */
  baseUrl?: string
  entries: SoundAssetManifestEntry[]
}

export type TauriAssetBaseDir =
  | "resource"
  | "appData"
  | "appLocalData"
  | "appCache"
  | "absolute"

export interface TauriLocalManifestOptions {
  /**
   * Tauri 2 native base directory where offline assets are bundled (default `"resource"`).
   * Resolved cross-platform in Rust via `tauri::path::BaseDirectory` + `std::path::Path`.
   */
  baseDir?: TauriAssetBaseDir
  /**
   * Relative manifest path inside `baseDir` (e.g. `"soundfonts/soundfonts.json"`),
   * or an absolute host path when `baseDir === "absolute"`.
   */
  manifestPath: string
}

export interface ResolvedNativeManifestResult {
  manifestPath: string
  baseDir: string
  manifest: SoundAssetManifest
  /** Map of entry `id` -> OS-native file path verified to exist on disk. */
  resolvedFiles: Record<string, string>
}

export type NativeManifestResolver = (
  options: TauriLocalManifestOptions,
) => Promise<ResolvedNativeManifestResult>

export type SoundAssetManifestOrigin = "tauri-native" | "web-local" | "cdn"

export interface SoundAssetManifestAttempt {
  url: string
  isLocal: boolean
  origin?: SoundAssetManifestOrigin
  isOk: boolean
  reason?: string
}

/**
 * Environment-aware local-first -> CDN-fallback layered manifest loader input.
 * - Inside Tauri 2: attempts `tauriLocal` first (native Rust disk read via `BaseDirectory` + `std::path`,
 *   zero HTTP fetch & zero IPC byte copy), then falls back to WebView `localManifestUrl` / `webLocalManifestUrl`,
 *   then merges `fallbackManifestUrls`.
 * - Inside pure Web browsers: skips `tauriLocal` automatically, loads `localManifestUrl` / `webLocalManifestUrl`
 *   first, then merges `fallbackManifestUrls`.
 */
export interface LayeredSoundAssetManifestInput {
  /** Tauri 2 native offline bundle location (e.g. `{ baseDir: "resource", manifestPath: "soundfonts/soundfonts.json" }`). */
  tauriLocal?: TauriLocalManifestOptions
  /** Web / Browser / ExPubBook static offline manifest URL (e.g. `"/soundfonts/soundfonts.json"`). */
  localManifestUrl?: string | URL
  /** Optional explicit Web alias for `localManifestUrl` (when distinguishing alongside `tauriLocal`). */
  webLocalManifestUrl?: string | URL
  /** Optional in-memory locally bundled manifest object. */
  localManifest?: SoundAssetManifest
  /** Optional base URL prefix for `localManifest` entries (e.g. `"/soundfonts/"`). */
  localBaseUrl?: string
  /** Ordered fallback CDN manifest URLs (e.g. R2 -> Cloudflare Pages -> jsDelivr). */
  fallbackManifestUrls?: readonly (string | URL)[]
  /** Optional diagnostic callback reporting each native / web-local / fallback manifest load attempt. */
  onManifestAttempt?: (attempt: SoundAssetManifestAttempt) => void
}

export type SoundAssetManifestLoadInput =
  | string
  | URL
  | SoundAssetManifest
  | LayeredSoundAssetManifestInput

export type SoundAssetPreloadItemStatus =
  | "cached"
  | "downloading"
  | "verifying"
  | "warming"
  | "ready"
  | "error"

export interface SoundAssetPreloadProgress {
  /** Normalized progress in `[0, 1]` across all target entries. */
  ratio: number
  completedCount: number
  totalCount: number
  loadedBytes: number
  totalBytes: number
  currentId: string
  status: SoundAssetPreloadItemStatus
  isFromCache: boolean
  error?: string
}

export interface SoundAssetPreloadItemResult {
  id: string
  kind: "sf2" | "sample" | "synth"
  isOk: boolean
  isFromCache: boolean
  byteLength: number
  sha256?: string
  error?: string
}

export interface SoundAssetPreloadReport {
  totalCount: number
  succeededCount: number
  failedCount: number
  cacheHitCount: number
  networkFetchCount: number
  totalBytes: number
  items: SoundAssetPreloadItemResult[]
}

export interface SoundAssetPreloadOptions {
  /** Optional subset of registered IDs to preload; defaults to all registered sources. */
  ids?: readonly string[]
  /** Max concurrent network fetches (default `3`). */
  concurrency?: number
  /** Verify SHA-256 integrity when an entry declares `sha256` (default `true`). */
  shouldVerifySha256?: boolean
  /** Optional `AbortSignal` to cancel in-flight downloads cleanly. */
  signal?: AbortSignal
  /** Streaming progress callback for download / warm-up UI bars. */
  onProgress?: (progress: SoundAssetPreloadProgress) => void
  /** Optional hook to also mount each loaded source into an active player/engine. */
  onWarm?: (source: SoundFontSource) => Promise<void>
}

export interface PlayerPreloadSoundFontsOptions
  extends Omit<SoundAssetPreloadOptions, "onWarm"> {
  /** Also mount loaded assets directly into Rust/WASM engine memory for 0 ms playback start (default `true`). */
  shouldWarmEngine?: boolean
}

export interface SoundAssetOfflineEntryStatus {
  id: string
  kind: "sf2" | "sample" | "synth"
  label?: string
  isCached: boolean
  isBundledLocal?: boolean
  isRequired: boolean
  knownSizeBytes: number
  sha256?: string
}

export interface SoundAssetOfflineReport {
  totalCount: number
  cachedCount: number
  missingCount: number
  cachedBytes: number
  missingBytes: number
  isFullyReady: boolean
  entries: SoundAssetOfflineEntryStatus[]
}

export interface PlayheadSnapshot {
  isPlaying: boolean
  seconds: number
  tick: number
  bar: number
  beat: number
  beatFraction: number
  numerator: number
  denominator: number
  durationTicks: number
  durationSeconds: number
  speedRatio: number
  transpose: number
  isLoopEnabled: boolean
  loopStartTick: number
  loopEndTick: number
  activeNoteIds: string[]
  activeMeasureId?: string
}

export type AudioBackendKind = "tauri-native" | "web-wasm-worklet" | "silent-clock"
export type MidiBackendKind = "tauri-native" | "web-midi" | "none"

export type MidiPermissionState =
  | "native"
  | "granted"
  | "prompt"
  | "denied"
  | "unsupported"

export interface MidiPermissionResult {
  state: MidiPermissionState
  activeBackend: MidiBackendKind
  isReady: boolean
  reason?: string
}

export type WebMidiPermissionMode = "lazy" | "eager" | "off"

export type MidiMessageKind =
  | "noteon"
  | "noteoff"
  | "poly_aftertouch"
  | "cc"
  | "program"
  | "channel_aftertouch"
  | "pitchbend"
  | "other"

export interface CapabilityAttempt {
  backend: string
  isOk: boolean
  reason?: string
}

export interface CapabilityChannelReport<TBackend extends string> {
  activeBackend: TBackend
  attempts: CapabilityAttempt[]
}

export interface MidiCapabilityReport extends CapabilityChannelReport<MidiBackendKind> {
  /**
   * `true` when the active native OS MIDI backend supports creating app-owned virtual MIDI ports
   * with custom display names (`createVirtualMidiInput` / `createVirtualMidiOutput`, i.e. macOS,
   * Linux, iOS via CoreMIDI/ALSA, and Windows via the bundled pure-Rust WinMM user-mode driver).
   * `false` on browser Web MIDI.
   */
  canCreateVirtualPorts?: boolean
}

export interface WinmmDriverStatus {
  /** `true` on Windows desktop, `false` on macOS/Linux/mobile/Web. */
  isSupportedOs: boolean
  /** `true` when the pure-Rust `midistage_winmm.dll` is embedded inside the host Rust binary. */
  hasEmbeddedDll: boolean
  /** `true` when `midistage_winmm.dll` is registered in `HKLM\\...\\Drivers32\\midi1..midi9`. */
  isRegistered: boolean
  /** Occupied `Drivers32` slot (e.g. `"midi1"`) when registered. */
  registrySlot?: string | null
  /** Full path to the registered `midistage_winmm.dll` when registered. */
  dllPath?: string | null
  /** Current virtual MIDI display name shown in external Windows DAWs (e.g. `"museason"`). */
  portName: string
}

export interface InstallWinmmDriverOptions {
  /** Virtual MIDI display name shown in external Windows DAWs (e.g. `"museason"`). */
  portName?: string
}

export interface CapabilityReport {
  audio: CapabilityChannelReport<AudioBackendKind>
  midi: MidiCapabilityReport
}

export interface MidiOutputPortInfo {
  id: string
  index: number
  name: string
}

export interface MidiInputPortInfo {
  id: string
  index: number
  name: string
}

export interface MidiInputMessage {
  status: number
  data1: number
  data2: number
  timestampMs: number
  /** Decoded high-level MIDI message kind (`noteon` with velocity 0 is normalized to `noteoff`). */
  kind: MidiMessageKind
  /** Zero-based MIDI channel `0..15`. */
  channel: number
  /** MIDI note number `0..127` for `noteon` / `noteoff` / `poly_aftertouch`. */
  note?: number
  /** Note velocity `0..127` for `noteon` / `noteoff` (or pressure for `poly_aftertouch`). */
  velocity?: number
  /** CC controller number `0..127` when `kind === "cc"`. */
  controller?: number
  /** Decoded value: CC value (`0..127`), program (`0..127`), pressure (`0..127`), or 14-bit pitch bend (`0..16383`). */
  value?: number
  /** Display name of the active virtual or hardware MIDI input port (reflects user-chosen `name`/`displayName`). */
  portName?: string
}

export interface MidiOutputMessage extends MidiInputMessage {
  /** Sample offset within the rendered audio block (`0` when not block-scheduled). */
  sampleOffset: number
}

export type MidiInputListener = (message: MidiInputMessage) => void
export type MidiOutputListener = (message: MidiOutputMessage) => void

export interface SelectMidiOutputOptions {
  /** Output port ID from `listMidiPorts()`, or omit to disconnect. */
  portId?: string
  /** Optional custom display name / connection label shown in OS MIDI patchbays. */
  displayName?: string
  /** Optional OS MIDI client name (CoreMIDI/ALSA/JACK); defaults to `displayName` or `"midistage"`. */
  clientName?: string
}

export interface SelectMidiInputOptions {
  /** Input port ID from `listMidiInputPorts()`, or omit to disconnect. */
  portId?: string
  /** Optional custom display name / alias shown in `onMidiIn` events and OS MIDI connection labels. */
  displayName?: string
  /** Optional OS MIDI client name (CoreMIDI/ALSA/JACK); defaults to `displayName` or `"midistage-in"`. */
  clientName?: string
  /**
   * Whether incoming hardware MIDI notes are routed directly to audio synthesis (default `true`).
   * In Tauri 2, routing happens directly inside Rust (`midir` -> `cpal`) with zero JS round-trip.
   */
  shouldRouteToAudio?: boolean
  /**
   * Optional real-time MIDI Thru: forward incoming MIDI messages directly to the active external or
   * virtual MIDI output port (default `false`). In Tauri 2 this happens natively in Rust with zero JS hop.
   */
  shouldForwardToMidiOut?: boolean
}

export interface VirtualMidiInputOptions {
  /**
   * User-chosen display name exposed to other apps/DAWs in the OS MIDI device list
   * (default `"MidiStage In"`). Supported on macOS, Linux, iOS (CoreMIDI/ALSA) and Windows
   * (pure-Rust user-mode WinMM driver `midistage_winmm.dll`, zero `loopMIDI`).
   */
  name?: string
  /** Optional OS MIDI client name (CoreMIDI/ALSA/JACK); defaults to `name`. */
  clientName?: string
  /**
   * Whether MIDI notes arriving on this virtual input port route directly to Rust `cpal` audio
   * synthesis with zero JS round-trip (default `true`).
   */
  shouldRouteToAudio?: boolean
  /**
   * Optional real-time MIDI Thru: forward incoming virtual MIDI messages directly to the active
   * external/virtual MIDI output port (default `false`).
   */
  shouldForwardToMidiOut?: boolean
}

export interface VirtualMidiOutputOptions {
  /**
   * User-chosen display name exposed to other apps/DAWs in the OS MIDI device list
   * (default `"MidiStage Out"`). Supported on macOS, Linux, iOS (CoreMIDI/ALSA) and Windows
   * (pure-Rust user-mode WinMM driver `midistage_winmm.dll`, zero `loopMIDI`).
   */
  name?: string
  /** Optional OS MIDI client name (CoreMIDI/ALSA/JACK); defaults to `name`. */
  clientName?: string
}

export interface VirtualMidiPortInfo {
  name: string
  clientName: string
  direction: "input" | "output"
  isVirtual: true
  /** Native transport backing this virtual port (`"coremidi-alsa"` on Unix/Apple, `"winmm-user-drv"` on Windows). */
  transport?: "coremidi-alsa" | "winmm-user-drv"
  /**
   * On Windows (`"winmm-user-drv"`), indicates whether `midistage_winmm.dll` is currently registered
   * in `HKLM\\...\\Drivers32` so external DAWs (Cubase, Ableton, etc.) can see the port.
   * Always `true` on `"coremidi-alsa"`.
   */
  isDriverRegistered?: boolean
}

export interface LiveMidiMessage {
  status: number
  data1: number
  data2: number
}

export interface LiveSoundFontBindingOptions {
  /** Target MIDI channel `0..15`, or omit to set the default instrument for all live MIDI channels. */
  channel?: number
  /** Registered SoundFont, Sampler, or Algorithmic Synth ID, or omit to clear binding. */
  soundFontId?: string
}

export interface RawMidiPacket {
  sampleOffset: number
  status: number
  data1: number
  data2: number
}

export interface SoundFontSlotTarget {
  bank: number
  program: number
  bytes: Uint8Array
}

export type SampleLoopMode = "none" | "continuous" | "sustain_loop"

export interface SampleZoneConfig {
  rootPitch?: number
  fineTuneCents?: number
  keyLo?: number
  keyHi?: number
  velLo?: number
  velHi?: number
  loopMode?: SampleLoopMode
  loopStart?: number
  loopEnd?: number
  attackSec?: number
  decaySec?: number
  sustainLevel?: number
  releaseSec?: number
  gain?: number
  pan?: number
  isOneShot?: boolean
  shouldTrackPitch?: boolean
}

export interface SampleZoneLoadOptions {
  bank: number
  program: number
  shouldReplaceSlot?: boolean
  config?: SampleZoneConfig
  /** Raw `.wav` bytes (decoded in Rust core on both native & WASM). */
  wavBytes?: Uint8Array
  /** Compressed browser audio bytes (`.mp3`/`.ogg`/`.flac`/`.wav`, decoded via AudioContext). */
  audioBytes?: Uint8Array
  /** Pre-decoded interleaved PCM samples (mono or stereo). */
  pcm?: Int16Array | Float32Array
  sampleRate?: number
  channels?: number
}

export interface LoadedSlotKey {
  bank: number
  program: number
  kind: string
  approxBytes: number
}

export interface SlotMemoryStats {
  sf2SlotCount: number
  sampleSlotCount: number
  approxBytes: number
  maxSlotCount: number
  maxSlotBytes: number
  evictedCount: number
  loadedSlots: LoadedSlotKey[]
}

export interface SlotBudgetOptions {
  maxSlotCount: number
  maxSlotBytes: number
}

export interface SoundBankHydrationContext {
  requiredPrograms: RequiredProgram[]
  loadFullSoundFont: (bytes: Uint8Array) => Promise<void>
  loadSoundFontSlot: (slot: SoundFontSlotTarget) => Promise<void>
  getSlotStats?: () => Promise<SlotMemoryStats>
}

export interface SoundBankProvider {
  readonly name: string
  hydrate: (context: SoundBankHydrationContext) => Promise<void>
}

export type PlayheadListener = (snapshot: PlayheadSnapshot) => void

export interface LoopRangeOptions {
  startTick: number
  endTick: number
}

export interface TrackMuteOptions {
  trackIndex: number
  isMuted: boolean
}

export interface TrackSoloOptions {
  trackIndex: number
  isSolo: boolean
}

export interface MetronomeOptions {
  isEnabled: boolean
  volume?: number
}

export interface BarBeatTarget {
  bar: number
  beat: number
}

export interface PlayerClient {
  getCapabilities: () => CapabilityReport
  loadMidi: (bytes: Uint8Array) => Promise<LoadSummary>
  loadScore: (score: PlaybackScore) => Promise<LoadSummary>
  loadSoundFont: (source: SoundFontSource) => Promise<RegisteredSoundFontInfo>
  registerSoundFonts: (sources: SoundFontSource | readonly SoundFontSource[]) => void
  registerSoundFontManifest: (
    input: SoundAssetManifest | { manifest: SoundAssetManifest; baseUrl?: string },
  ) => SoundFontSource[]
  loadSoundFontManifest: (
    input: SoundAssetManifestLoadInput,
  ) => Promise<SoundFontSource[]>
  preloadSoundFonts: (options?: PlayerPreloadSoundFontsOptions) => Promise<SoundAssetPreloadReport>
  inspectSoundFontsOffline: (ids?: readonly string[]) => Promise<SoundAssetOfflineReport>
  hasSoundFont: (id: string) => Promise<boolean>
  unregisterSoundFont: (id: string) => Promise<void>
  listSoundFonts: () => Promise<RegisteredSoundFontInfo[]>
  loadSoundFontFull: (bytes: Uint8Array) => Promise<void>
  clearSoundFontFull: () => Promise<void>
  loadSoundFontSlot: (slot: SoundFontSlotTarget) => Promise<void>
  unloadSoundFontSlot: (slot: { bank: number; program: number }) => Promise<void>
  loadSampleZone: (options: SampleZoneLoadOptions) => Promise<void>
  unloadSampleSlot: (slot: { bank: number; program: number }) => Promise<void>
  setSlotBudget: (budget: SlotBudgetOptions) => Promise<void>
  getSlotStats: () => Promise<SlotMemoryStats>
  play: () => Promise<void>
  pause: () => Promise<void>
  stop: () => Promise<void>
  seekTick: (tick: number) => Promise<void>
  seekSeconds: (seconds: number) => Promise<void>
  seekBarBeat: (target: BarBeatTarget) => Promise<void>
  setSpeedRatio: (ratio: number) => Promise<void>
  setTranspose: (semitones: number) => Promise<void>
  setLoopRange: (range?: LoopRangeOptions) => Promise<void>
  setTrackMute: (options: TrackMuteOptions) => Promise<void>
  setTrackSolo: (options: TrackSoloOptions) => Promise<void>
  setMetronome: (options: MetronomeOptions) => Promise<void>
  /**
   * Mutes or unmutes local synth audio output without stopping timeline playback or external MIDI OUT.
   * Ideal when sending MIDI to an external DAW (Cubase/Logic) or hardware digital piano to avoid double audio.
   */
  setLocalAudioMuted: (isMuted: boolean) => Promise<void>
  getMidiPermissionState: () => Promise<MidiPermissionState>
  requestMidiAccess: () => Promise<MidiPermissionResult>
  /** Inspects Windows user-mode WinMM virtual MIDI driver (`midistage_winmm.dll`) registration status. */
  getWinmmDriverStatus: () => Promise<WinmmDriverStatus>
  /**
   * One-click in-app install of the embedded pure-Rust Windows WinMM virtual MIDI driver (zero loose DLLs).
   * Prompts Windows UAC once if the host app is not already elevated.
   */
  installWinmmDriver: (options?: InstallWinmmDriverOptions) => Promise<WinmmDriverStatus>
  /**
   * One-click in-app uninstall of the Windows WinMM virtual MIDI driver and cleanup of the extracted DLL.
   * Prompts Windows UAC once if currently registered and not already elevated.
   */
  uninstallWinmmDriver: () => Promise<WinmmDriverStatus>
  listMidiPorts: () => Promise<MidiOutputPortInfo[]>
  selectMidiPort: (target?: string | SelectMidiOutputOptions) => Promise<void>
  createVirtualMidiOutput: (options?: VirtualMidiOutputOptions) => Promise<VirtualMidiPortInfo>
  listMidiInputPorts: () => Promise<MidiInputPortInfo[]>
  selectMidiInputPort: (options?: SelectMidiInputOptions) => Promise<void>
  createVirtualMidiInput: (options?: VirtualMidiInputOptions) => Promise<VirtualMidiPortInfo>
  subscribeMidiInput: (listener: MidiInputListener) => () => void
  /** Ergonomic shortcut for `subscribeMidiInput`: observes incoming hardware MIDI events (decoded). */
  onMidiIn: (listener: MidiInputListener) => () => void
  subscribeMidiOutput: (listener: MidiOutputListener) => () => void
  /** Ergonomic shortcut for `subscribeMidiOutput`: observes outgoing playback MIDI events (decoded, non-blocking). */
  onMidiOut: (listener: MidiOutputListener) => () => void
  /** Sends a live MIDI message directly to the active external or virtual MIDI OUT port (and mirrors to `onMidiOut`). */
  sendMidiOut: (message: LiveMidiMessage) => Promise<void>
  sendLiveMidi: (message: LiveMidiMessage) => Promise<void>
  setLiveSoundFont: (options: LiveSoundFontBindingOptions) => Promise<void>
  getPlayhead: () => Promise<PlayheadSnapshot>
  subscribePlayhead: (listener: PlayheadListener) => () => void
  dispose: () => Promise<void>
}

export interface WebPlayerOptions {
  wasmUrl?: string | URL
  wasmBytes?: ArrayBuffer | Uint8Array
  workletUrl?: string | URL
  audioContext?: AudioContext
  soundBankProvider?: SoundBankProvider
  /** Shared named SoundFont/Sampler library (zero global singleton; shareable across players & ExPubBooks). */
  soundFontLibrary?: import("./soundfont-library.js").SoundFontLibrary
  /** Optional URL resolver (drop-in for ExPubBook `resolveExPubBookAssetUrl`). */
  resolveAssetUrl?: (input: string | URL) => string
  isWebMidiEnabled?: boolean
  /**
   * Controls browser Web MIDI permission (`navigator.requestMIDIAccess`) behavior when falling back to Web MIDI:
   * - `"lazy"` (default): silently checks `navigator.permissions.query({ name: "midi" })` at startup;
   *   auto-connects with zero popup if already `"granted"`, otherwise waits for an explicit `requestMidiAccess()`.
   * - `"eager"`: calls `navigator.requestMIDIAccess()` immediately during `createPlayer()`.
   * - `"off"`: disables Web MIDI completely.
   */
  webMidiPermissionMode?: WebMidiPermissionMode
  probeTimeoutMs?: number
}

export interface TauriInvokeOptions {
  headers?: Headers | Record<string, string>
}

// eslint-disable-next-line max-params -- Tauri 2 invoke(cmd, args, options) signature is fixed by runtime
export type TauriInvokeFn = <T>(
  cmd: string,
  args?: Record<string, unknown> | Uint8Array | ArrayBuffer,
  options?: TauriInvokeOptions,
) => Promise<T>

export interface CreatePlayerOptions extends WebPlayerOptions {
  shouldPreferNativeAudio?: boolean
  shouldPreferNativeMidi?: boolean
  preferredNativeOutputDevice?: string
  /**
   * Optional custom Tauri 2 invoke function (e.g. bridged into an isolated iframe by a host reader).
   * When omitted, `midistage` directly calls Tauri 2's built-in `window.__TAURI_INTERNALS__.invoke`
   * with zero `@tauri-apps/api` package dependency.
   */
  tauriInvoke?: TauriInvokeFn
}
