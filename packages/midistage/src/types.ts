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
  notes: ScoreNote[]
  controls?: ScoreControlEvent[]
}

export interface PlaybackScore {
  ppqn: number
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
}

export interface LoadSummary {
  ppqn: number
  durationTicks: number
  durationSeconds: number
  tracks: TrackSummary[]
  requiredPrograms: RequiredProgram[]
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
  isWebMidiEnabled?: boolean
  probeTimeoutMs?: number
}

export interface CreatePlayerOptions extends WebPlayerOptions {
  shouldPreferNativeAudio?: boolean
  shouldPreferNativeMidi?: boolean
  preferredNativeOutputDevice?: string
}
