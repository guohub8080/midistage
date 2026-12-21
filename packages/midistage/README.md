# midistage

Framework-agnostic dual-target (**Rust native + single-thread WASM AudioWorklet**) MIDI playback & live performance engine SDK (`MIT OR Apache-2.0`).

## Entrypoints

- `midistage` — Unified entry with capability-level fallback (`Tauri IPC Rust` → `Web WASM AudioWorklet` → `silent-clock`; `Tauri midir` → `Web MIDI` → `none`).
- `midistage/web` — Pure Web entry with **zero `@tauri-apps/*` imports** and **zero `SharedArrayBuffer` / `COOP`-`COEP` requirements**.
- `midistage/tauri` — Tauri 2 native plugin adapter (zero `@tauri-apps/api` dependency; talks directly to `window.__TAURI_INTERNALS__.invoke`).
- `midistage/worklet` — Standalone single-thread `AudioWorkletProcessor`.
- `midistage/wasm` — Prebuilt WebAssembly core binary.

## Built-in Zero-Config IDs (24 × 0 KB Algorithmic Synths)

Use directly in `PlaybackScore.tracks[].soundFontId`, SMF track names (`@sf:<id>`), or `setLiveSoundFont()` with **zero SoundFont files and zero extra setup** (also exported via `BUILTIN_SYNTH_IDS` / `BUILTIN_SYNTH_PRESETS`):

- **Piano**: `midistage/piano-physical-grand`, `midistage/piano-bright-stage`
- **Guitar**: `midistage/guitar-steel-acoustic`, `midistage/guitar-electric-clean`, `midistage/pluck-nylon-guitar`
- **Strings**: `midistage/violin-bowed-solo`, `midistage/strings-ensemble`
- **GM Drum Kits (Ch 9)**: `midistage/drum-kit-808`, `midistage/drum-kit-acoustic`
- **Pad & VA Synth**: `midistage/va-warm-pad`, `midistage/va-analog-bass`, `midistage/va-super-lead`, `midistage/va-synth-brass`
- **4-op FM**: `midistage/fm-dx-epiano`, `midistage/fm-glass-bells`, `midistage/fm-wind-chimes`, `midistage/fm-punch-bass`
- **Plucked Folk**: `midistage/pluck-pipa`, `midistage/pluck-guzheng`, `midistage/pluck-harp`
- **Chiptune**: `midistage/chip-square-lead`, `midistage/chip-pwm-arp`, `midistage/chip-triangle-bass`, `midistage/chip-retro-noise`

Any built-in `midistage/*` ID can be seamlessly overridden with a custom `.sf3`/`.sf2`, Sampler, or Synth via `player.loadSoundFont({ id, ... })`.

## Custom Instruments Quick Reference

```ts
import { createPlayer } from "midistage"

const player = await createPlayer()

// 1. Custom SoundFont (.sf2 / .sf3 via url, bytes, filePath, or manifest)
await player.loadSoundFont({ id: "studio/grand", url: "/sf/grand.sf3" })

// 2. Custom Sampler (.wav / .mp3 / .ogg / .flac / Int16Array / Float32Array; stack zones with shouldReplace: false)
await player.loadSoundFont({
  id: "studio/kalimba",
  kind: "sample",
  url: "/samples/kalimba-c4.wav",
  sampleConfig: { rootPitch: 60, releaseSec: 0.45 },
})

// 3. Custom Algorithmic Synth (pluck | subtractive | fm | drum_kit | chiptune)
await player.loadSoundFont({
  id: "studio/pad",
  kind: "synth",
  synthPatch: { version: 1, engine: "subtractive", osc1Wave: "saw", osc2Wave: "saw", osc2DetuneCents: 12, cutoffHz: 1100 },
})
```

See the root [README.md](../../README.md) for full documentation on custom SoundFonts, multi-zone Samplers, all 5 Synth engines, `onMidiIn` / `onMidiOut`, lazy Web MIDI permissions, and virtual MIDI port naming.
