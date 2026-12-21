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

export interface RegisteredSoundFontInfo {
  id: string
  kind: "sf2" | "sampler"
  sha256: string
  approxBytes: number
  presetCount: number
  isReusedFromCache: boolean
}

export interface SoundFontSource {
  /** Custom unique ID inside midistage (e.g. `"guohub/steinway-d"` or `"book/guzheng-v1"`). */
  id: string
  /** `"sf2"` (default) for SoundFont 2 banks, or `"sample"` for multi-zone custom Sampler instruments. */
  kind?: "sf2" | "sample"
  /** Remote CDN URL, relative book path (via `resolveAssetUrl`), or decrypted `blob:` URL. */
  url?: string | URL
  /** Raw `.sf2` / `.wav` / audio bytes (e.g. bundled asset or user drag-and-drop). */
  bytes?: Uint8Array
  /** Optional local filesystem path for Tauri native zero-JS-copy loading. */
  filePath?: string
  /** Lazy async loader (e.g. reading from an ExPubBook or custom virtual archive on demand). */
  load?: () => Promise<Uint8Array | ArrayBuffer>
  /** Optional SHA-256 content fingerprint for immutable cross-score caching & deduplication. */
  sha256?: string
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

export interface CapabilityAttempt {
  backend: string
  isOk: boolean
  reason?: string
}

export interface CapabilityChannelReport<TBackend extends string> {
  activeBackend: TBackend
  attempts: CapabilityAttempt[]
}

export interface CapabilityReport {
  audio: CapabilityChannelReport<AudioBackendKind>
  midi: CapabilityChannelReport<MidiBackendKind>
}

export interface MidiOutputPortInfo {
  id: string
  index: number
  name: string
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
  listMidiPorts: () => Promise<MidiOutputPortInfo[]>
  selectMidiPort: (portId?: string) => Promise<void>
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
  probeTimeoutMs?: number
}

export interface CreatePlayerOptions extends WebPlayerOptions {
  shouldPreferNativeAudio?: boolean
  shouldPreferNativeMidi?: boolean
  preferredNativeOutputDevice?: string
}
