export type BuiltinSynthCategory =
  | "piano"
  | "guitar"
  | "strings"
  | "drums"
  | "synth"
  | "fm"
  | "plucked"
  | "chiptune"

export type BuiltinSynthEngine = "pluck" | "subtractive" | "drum_kit" | "fm" | "chiptune"

export interface BuiltinSynthPresetInfo {
  readonly id: BuiltinSynthId
  readonly engine: BuiltinSynthEngine
  readonly category: BuiltinSynthCategory
  readonly label: string
}

/**
 * All 24 zero-config 0 KB algorithmic synth IDs built directly into `midistage-core`
 * (available immediately on both Rust native and WASM without downloading any `.sf2`/`.sf3` or manifest).
 */
export const BUILTIN_SYNTH_IDS = [
  "midistage/piano-physical-grand",
  "midistage/piano-bright-stage",
  "midistage/guitar-steel-acoustic",
  "midistage/guitar-electric-clean",
  "midistage/pluck-nylon-guitar",
  "midistage/violin-bowed-solo",
  "midistage/strings-ensemble",
  "midistage/drum-kit-808",
  "midistage/drum-kit-acoustic",
  "midistage/va-warm-pad",
  "midistage/va-analog-bass",
  "midistage/va-super-lead",
  "midistage/va-synth-brass",
  "midistage/fm-dx-epiano",
  "midistage/fm-glass-bells",
  "midistage/fm-wind-chimes",
  "midistage/fm-punch-bass",
  "midistage/pluck-pipa",
  "midistage/pluck-guzheng",
  "midistage/pluck-harp",
  "midistage/chip-square-lead",
  "midistage/chip-pwm-arp",
  "midistage/chip-triangle-bass",
  "midistage/chip-retro-noise",
] as const

export type BuiltinSynthId = (typeof BUILTIN_SYNTH_IDS)[number]

export const BUILTIN_SYNTH_PRESETS: readonly BuiltinSynthPresetInfo[] = [
  {
    id: "midistage/piano-physical-grand",
    engine: "pluck",
    category: "piano",
    label: "Physical Grand Piano (0 KB Unison Pluck)",
  },
  {
    id: "midistage/piano-bright-stage",
    engine: "pluck",
    category: "piano",
    label: "Bright Stage Piano (0 KB Unison Pluck)",
  },
  {
    id: "midistage/guitar-steel-acoustic",
    engine: "pluck",
    category: "guitar",
    label: "Steel-String Acoustic Guitar (0 KB Unison Pluck)",
  },
  {
    id: "midistage/guitar-electric-clean",
    engine: "pluck",
    category: "guitar",
    label: "Clean Electric Guitar (0 KB Pluck)",
  },
  {
    id: "midistage/pluck-nylon-guitar",
    engine: "pluck",
    category: "guitar",
    label: "Nylon Acoustic Guitar (Karplus-Strong Physical)",
  },
  {
    id: "midistage/violin-bowed-solo",
    engine: "subtractive",
    category: "strings",
    label: "Bowed Solo Violin (0 KB Formant VA)",
  },
  {
    id: "midistage/strings-ensemble",
    engine: "subtractive",
    category: "strings",
    label: "Symphonic Strings Ensemble (0 KB Formant VA)",
  },
  {
    id: "midistage/drum-kit-808",
    engine: "drum_kit",
    category: "drums",
    label: "808 Electronic GM Drum Kit (0 KB DSP)",
  },
  {
    id: "midistage/drum-kit-acoustic",
    engine: "drum_kit",
    category: "drums",
    label: "Acoustic-Pop Hybrid GM Drum Kit (0 KB DSP)",
  },
  {
    id: "midistage/va-warm-pad",
    engine: "subtractive",
    category: "synth",
    label: "Warm Analog Pad (VA Subtractive)",
  },
  {
    id: "midistage/va-analog-bass",
    engine: "subtractive",
    category: "synth",
    label: "Analog Saw Sub Bass (VA Subtractive)",
  },
  {
    id: "midistage/va-super-lead",
    engine: "subtractive",
    category: "synth",
    label: "Detuned Super Lead (VA Subtractive)",
  },
  {
    id: "midistage/va-synth-brass",
    engine: "subtractive",
    category: "synth",
    label: "80s Polysynth Brass (VA Subtractive)",
  },
  {
    id: "midistage/fm-dx-epiano",
    engine: "fm",
    category: "fm",
    label: "DX Electric Piano (4-op FM)",
  },
  {
    id: "midistage/fm-glass-bells",
    engine: "fm",
    category: "fm",
    label: "FM Glass Celesta Bells (4-op FM)",
  },
  {
    id: "midistage/fm-wind-chimes",
    engine: "fm",
    category: "fm",
    label: "Crystal Wind Chimes (4-op FM)",
  },
  {
    id: "midistage/fm-punch-bass",
    engine: "fm",
    category: "fm",
    label: "Punchy FM Synth Bass (4-op FM)",
  },
  {
    id: "midistage/pluck-pipa",
    engine: "pluck",
    category: "plucked",
    label: "Pipa Plucked Lute (Karplus-Strong Physical)",
  },
  {
    id: "midistage/pluck-guzheng",
    engine: "pluck",
    category: "plucked",
    label: "Guzheng Resonant Pluck (Karplus-Strong Physical)",
  },
  {
    id: "midistage/pluck-harp",
    engine: "pluck",
    category: "plucked",
    label: "Warm Finger Harp (Karplus-Strong Physical)",
  },
  {
    id: "midistage/chip-square-lead",
    engine: "chiptune",
    category: "chiptune",
    label: "NES Square Lead (Chiptune)",
  },
  {
    id: "midistage/chip-pwm-arp",
    engine: "chiptune",
    category: "chiptune",
    label: "SID PWM Chord Arp (Chiptune)",
  },
  {
    id: "midistage/chip-triangle-bass",
    engine: "chiptune",
    category: "chiptune",
    label: "NES Triangle Bass (Chiptune)",
  },
  {
    id: "midistage/chip-retro-noise",
    engine: "chiptune",
    category: "chiptune",
    label: "Retro LFSR Noise Perc (Chiptune)",
  },
] as const

const BUILTIN_ID_SET: ReadonlySet<string> = new Set<string>(BUILTIN_SYNTH_IDS)

/** Type guard checking whether `id` is a zero-config built-in `midistage/*` synth preset ID. */
export function isBuiltinSynthId(id: string): id is BuiltinSynthId {
  return BUILTIN_ID_SET.has(id.trim())
}
