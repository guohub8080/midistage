# midistage

Framework-agnostic dual-target (**Rust native + single-thread WASM AudioWorklet**) MIDI playback engine SDK.

## Entrypoints

- `midistage` — Unified entry with capability-level fallback (`Tauri IPC Rust` → `Web WASM AudioWorklet` → `silent-clock`; `Tauri midir` → `Web MIDI` → `none`).
- `midistage/web` — Pure Web entry with **zero `@tauri-apps/*` imports** and **zero `SharedArrayBuffer` / `COOP`-`COEP` requirements**.
- `midistage/tauri` — Tauri 2 native plugin adapter (`@tauri-apps/api` is an optional peer dependency).
- `midistage/worklet` — Standalone single-thread `AudioWorkletProcessor`.
- `midistage/wasm` — Prebuilt WebAssembly core binary.
