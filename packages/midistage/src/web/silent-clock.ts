import { defaultTo } from "es-toolkit/compat"
import { isNil, isNotNil } from "es-toolkit/predicate"

import { isBuiltinSynthId } from "../builtins.js"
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
} from "../types.js"

/**
 * Priority-3 silent clock fallback: advances timeline and playhead cursor without crashing
 * when neither Tauri native audio nor Web Audio/WASM AudioWorklet is available.
 */
export class SilentClockBackend {
  #isPlaying = false
  #ppqn = 480
  #bpm = 120
  #numerator = 4
  #denominator = 4
  #durationTicks = 0
  #durationSeconds = 0
  #currentSeconds = 0
  #lastAdvanceMs = 0
  #speedRatio = 1
  #transpose = 0
  #isLoopEnabled = false
  #loopStartTick = 0
  #loopEndTick = 0
  #timerId: ReturnType<typeof setInterval> | undefined = void 0
  readonly #listeners = new Set<PlayheadListener>()
  readonly #registeredSoundFonts = new Map<string, RegisteredSoundFontInfo>()

  async loadMidi(bytes: Uint8Array): Promise<LoadSummary> {
    if (bytes.byteLength === 0) {
      throw new Error("empty MIDI input")
    }
    this.#resetState({
      ppqn: 480,
      bpm: 120,
      numerator: 4,
      denominator: 4,
      durationTicks: 1920,
    })
    return {
      ppqn: this.#ppqn,
      durationTicks: this.#durationTicks,
      durationSeconds: this.#durationSeconds,
      tracks: [],
      requiredPrograms: [],
      requiredSoundFonts: [],
      missingSoundFonts: [],
    }
  }

  async loadScore(score: PlaybackScore): Promise<LoadSummary> {
    const ppqn = score.ppqn > 0 ? score.ppqn : 480
    const firstTempo = score.tempoEvents?.[0]
    const bpm = isNotNil(firstTempo) && firstTempo.bpm > 0 ? firstTempo.bpm : 120
    const firstSig = score.timeSignatures?.[0]
    const numerator = isNotNil(firstSig) && firstSig.numerator > 0 ? firstSig.numerator : 4
    const denominator = isNotNil(firstSig) && firstSig.denominator > 0 ? firstSig.denominator : 4

    let maxTick = 0
    for (const track of score.tracks) {
      for (const note of track.notes) {
        const end = note.startTick + note.durationTicks
        if (end > maxTick) {
          maxTick = end
        }
      }
    }

    this.#resetState({
      ppqn,
      bpm,
      numerator,
      denominator,
      durationTicks: maxTick,
    })

    const tracks = []
    const requiredSet = new Set<string>()
    for (let idx = 0; idx < score.tracks.length; idx += 1) {
      const track = score.tracks[idx]
      if (isNil(track)) {
        continue
      }
      const effectiveSfId = defaultTo(track.soundFontId, score.defaultSoundFontId)
      if (isNotNil(effectiveSfId) && effectiveSfId.trim().length > 0) {
        requiredSet.add(effectiveSfId.trim())
      }
      tracks.push({
        trackIndex: idx,
        name: defaultTo(track.name, `Track ${idx + 1}`),
        channels: [defaultTo(track.defaultChannel, 0)],
        noteCount: track.notes.length,
        isMuted: false,
        isSolo: false,
        soundFontId: effectiveSfId,
      })
    }

    const requiredSoundFonts = Array.from(requiredSet).sort()
    const missingSoundFonts = requiredSoundFonts.filter(
      (id) => !this.#registeredSoundFonts.has(id) && !isBuiltinSynthId(id),
    )

    return {
      ppqn: this.#ppqn,
      durationTicks: this.#durationTicks,
      durationSeconds: this.#durationSeconds,
      tracks,
      requiredPrograms: [],
      requiredSoundFonts,
      missingSoundFonts,
    }
  }

  async loadSoundFontFull(_bytes: Uint8Array): Promise<void> {
    // Silent clock does not synthesize audio.
  }

  async clearSoundFontFull(): Promise<void> {
    // Silent clock does not synthesize audio.
  }

  async loadSoundFontSlot(_slot: SoundFontSlotTarget): Promise<void> {
    // Silent clock does not synthesize audio.
  }

  async unloadSoundFontSlot(_slot: { bank: number; program: number }): Promise<void> {
    // Silent clock does not synthesize audio.
  }

  async loadSampleZone(options: SampleZoneLoadOptions): Promise<void> {
    if (isNil(options.wavBytes) && isNil(options.audioBytes) && isNil(options.pcm)) {
      throw new Error("loadSampleZone requires one of wavBytes, audioBytes, or pcm")
    }
  }

  async unloadSampleSlot(_slot: { bank: number; program: number }): Promise<void> {
    // Silent clock does not synthesize audio.
  }

  async setSlotBudget(_budget: SlotBudgetOptions): Promise<void> {
    // Silent clock holds no audio slots.
  }

  async getSlotStats(): Promise<SlotMemoryStats> {
    return {
      sf2SlotCount: 0,
      sampleSlotCount: 0,
      approxBytes: 0,
      maxSlotCount: 16,
      maxSlotBytes: 64 * 1024 * 1024,
      evictedCount: 0,
      loadedSlots: [],
    }
  }

  async registerSoundFontBytes(args: {
    id: string
    bytes: Uint8Array
  }): Promise<RegisteredSoundFontInfo> {
    const existing = this.#registeredSoundFonts.get(args.id)
    if (isNotNil(existing)) {
      return { ...existing, isReusedFromCache: true }
    }
    const info: RegisteredSoundFontInfo = {
      id: args.id,
      kind: "sf2",
      sha256: `silent:${args.id}:${args.bytes.byteLength}`,
      approxBytes: args.bytes.byteLength,
      presetCount: 1,
      isReusedFromCache: false,
    }
    this.#registeredSoundFonts.set(args.id, info)
    return info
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
    const byteLen = isNotNil(args.wavBytes)
      ? args.wavBytes.byteLength
      : isNotNil(args.audioBytes)
        ? args.audioBytes.byteLength
        : isNotNil(args.pcm)
          ? args.pcm.byteLength
          : 0
    const info: RegisteredSoundFontInfo = {
      id: args.id,
      kind: "sampler",
      sha256: `silent-sample:${args.id}:${byteLen}`,
      approxBytes: byteLen,
      presetCount: 1,
      isReusedFromCache: false,
    }
    this.#registeredSoundFonts.set(args.id, info)
    return info
  }

  async registerSynthJson(args: {
    id: string
    jsonBytes: Uint8Array
  }): Promise<RegisteredSoundFontInfo> {
    const existing = this.#registeredSoundFonts.get(args.id)
    if (isNotNil(existing) && existing.kind === "synth") {
      return { ...existing, isReusedFromCache: true }
    }
    const info: RegisteredSoundFontInfo = {
      id: args.id,
      kind: "synth",
      sha256: `silent-synth:${args.id}:${args.jsonBytes.byteLength}`,
      approxBytes: args.jsonBytes.byteLength,
      presetCount: 1,
      isReusedFromCache: false,
    }
    this.#registeredSoundFonts.set(args.id, info)
    return info
  }

  async hasSoundFont(id: string): Promise<boolean> {
    if (this.#registeredSoundFonts.has(id)) {
      return true
    }
    return isBuiltinSynthId(id)
  }

  async unregisterSoundFont(id: string): Promise<void> {
    this.#registeredSoundFonts.delete(id)
  }

  async listSoundFonts(): Promise<RegisteredSoundFontInfo[]> {
    return Array.from(this.#registeredSoundFonts.values())
  }

  async sendLiveMidi(_message: LiveMidiMessage): Promise<void> {
    // Silent clock does not synthesize audio.
  }

  async setLiveSoundFont(_options: LiveSoundFontBindingOptions): Promise<void> {
    // Silent clock does not synthesize audio.
  }

  async play(): Promise<void> {
    if (this.#isPlaying) {
      return
    }
    if (this.#durationSeconds > 0 && this.#currentSeconds >= this.#durationSeconds) {
      this.#currentSeconds = 0
    }
    this.#isPlaying = true
    this.#lastAdvanceMs = Date.now()
    this.#startTicker()
    this.#emit()
  }

  async pause(): Promise<void> {
    this.#advanceClock()
    this.#isPlaying = false
    this.#stopTicker()
    this.#emit()
  }

  async stop(): Promise<void> {
    this.#isPlaying = false
    this.#stopTicker()
    this.#currentSeconds = 0
    this.#emit()
  }

  async seekTick(tick: number): Promise<void> {
    const clamped = Math.max(0, Math.min(tick, this.#durationTicks))
    this.#currentSeconds = this.#tickToSeconds(clamped)
    this.#lastAdvanceMs = Date.now()
    this.#emit()
  }

  async seekSeconds(seconds: number): Promise<void> {
    const clamped = Math.max(0, Math.min(seconds, this.#durationSeconds))
    this.#currentSeconds = clamped
    this.#lastAdvanceMs = Date.now()
    this.#emit()
  }

  async seekBarBeat(target: BarBeatTarget): Promise<void> {
    const beatTicks = Math.max(1, Math.floor((this.#ppqn * 4) / this.#denominator))
    const barTicks = beatTicks * this.#numerator
    const tick = Math.max(0, target.bar - 1) * barTicks + Math.max(0, target.beat - 1) * beatTicks
    await this.seekTick(tick)
  }

  async setSpeedRatio(ratio: number): Promise<void> {
    if (!Number.isFinite(ratio) || ratio < 0.1 || ratio > 4) {
      throw new Error(`invalid speed ratio: ${ratio}`)
    }
    this.#advanceClock()
    this.#speedRatio = ratio
    this.#emit()
  }

  async setTranspose(semitones: number): Promise<void> {
    if (semitones < -48 || semitones > 48) {
      throw new Error(`invalid transpose semitones: ${semitones}`)
    }
    this.#transpose = Math.trunc(semitones)
    this.#emit()
  }

  async setLoopRange(range?: LoopRangeOptions): Promise<void> {
    if (isNil(range)) {
      this.#isLoopEnabled = false
      this.#loopStartTick = 0
      this.#loopEndTick = 0
      this.#emit()
      return
    }
    if (range.startTick >= range.endTick) {
      throw new Error("loop startTick must be less than endTick")
    }
    this.#isLoopEnabled = true
    this.#loopStartTick = range.startTick
    this.#loopEndTick = range.endTick
    this.#emit()
  }

  async setTrackMute(_options: TrackMuteOptions): Promise<void> {
    // No audio output in silent clock mode.
  }

  async setTrackSolo(_options: TrackSoloOptions): Promise<void> {
    // No audio output in silent clock mode.
  }

  async setMetronome(_options: MetronomeOptions): Promise<void> {
    // No audio output in silent clock mode.
  }

  async setLocalAudioMuted(isMuted: boolean): Promise<void> {
    // No audio output in silent clock mode.
    void isMuted
  }

  async getPlayhead(): Promise<PlayheadSnapshot> {
    this.#advanceClock()
    return this.#snapshot()
  }

  subscribePlayhead(listener: PlayheadListener): () => void {
    this.#listeners.add(listener)
    return () => {
      this.#listeners.delete(listener)
    }
  }

  async dispose(): Promise<void> {
    this.#isPlaying = false
    this.#stopTicker()
    this.#listeners.clear()
  }

  #resetState(args: {
    ppqn: number
    bpm: number
    numerator: number
    denominator: number
    durationTicks: number
  }): void {
    this.#isPlaying = false
    this.#stopTicker()
    this.#ppqn = args.ppqn
    this.#bpm = args.bpm
    this.#numerator = args.numerator
    this.#denominator = args.denominator
    this.#durationTicks = args.durationTicks
    this.#durationSeconds = this.#tickToSeconds(args.durationTicks)
    this.#currentSeconds = 0
    this.#isLoopEnabled = false
    this.#loopStartTick = 0
    this.#loopEndTick = 0
  }

  #tickToSeconds(tick: number): number {
    return (tick * 60) / (this.#bpm * this.#ppqn)
  }

  #secondsToTick(seconds: number): number {
    return Math.floor((seconds * this.#bpm * this.#ppqn) / 60)
  }

  #advanceClock(): void {
    if (!this.#isPlaying) {
      return
    }
    const now = Date.now()
    const elapsedSec = Math.max(0, (now - this.#lastAdvanceMs) / 1000) * this.#speedRatio
    this.#lastAdvanceMs = now
    this.#currentSeconds += elapsedSec

    if (this.#isLoopEnabled) {
      const loopStartSec = this.#tickToSeconds(this.#loopStartTick)
      const loopEndSec = this.#tickToSeconds(this.#loopEndTick)
      const loopLen = loopEndSec - loopStartSec
      if (loopLen > 0 && this.#currentSeconds >= loopEndSec) {
        this.#currentSeconds = loopStartSec + ((this.#currentSeconds - loopStartSec) % loopLen)
      }
    } else if (this.#durationSeconds > 0 && this.#currentSeconds >= this.#durationSeconds) {
      this.#currentSeconds = this.#durationSeconds
      this.#isPlaying = false
      this.#stopTicker()
    }
  }

  #snapshot(): PlayheadSnapshot {
    const tick = this.#secondsToTick(this.#currentSeconds)
    const beatTicks = Math.max(1, Math.floor((this.#ppqn * 4) / this.#denominator))
    const barTicks = beatTicks * this.#numerator
    const bar = Math.floor(tick / barTicks) + 1
    const tickInBar = tick % barTicks
    const beat = Math.floor(tickInBar / beatTicks) + 1
    const beatFraction = (tickInBar % beatTicks) / beatTicks

    return {
      isPlaying: this.#isPlaying,
      seconds: this.#currentSeconds,
      tick,
      bar,
      beat,
      beatFraction,
      numerator: this.#numerator,
      denominator: this.#denominator,
      durationTicks: this.#durationTicks,
      durationSeconds: this.#durationSeconds,
      speedRatio: this.#speedRatio,
      transpose: this.#transpose,
      isLoopEnabled: this.#isLoopEnabled,
      loopStartTick: this.#loopStartTick,
      loopEndTick: this.#loopEndTick,
      activeNoteIds: [],
    }
  }

  #startTicker(): void {
    if (isNotNil(this.#timerId)) {
      return
    }
    this.#timerId = setInterval(() => {
      this.#advanceClock()
      this.#emit()
    }, 33)
  }

  #stopTicker(): void {
    if (isNotNil(this.#timerId)) {
      clearInterval(this.#timerId)
      this.#timerId = void 0
    }
  }

  #emit(): void {
    if (this.#listeners.size === 0) {
      return
    }
    const snap = this.#snapshot()
    for (const listener of this.#listeners) {
      listener(snap)
    }
  }
}
