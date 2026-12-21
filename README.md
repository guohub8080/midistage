# midistage

小巧、双端同源（**Rust 原生 + WebAssembly**）、框架无关的灵活 MIDI 播放引擎 SDK（`MIT OR Apache-2.0`）。

- **纯 Web 静态打包（`midistage/web`）**：单线程零 `wasm-bindgen` WASM `AudioWorklet` + Web MIDI，**100% 零 `@tauri-apps/*` 依赖、零 `SharedArrayBuffer` / `COOP-COEP` 门槛**，专为五线谱网页、简谱网页与练琴工具打造。
- **Tauri 2 双端同构（`midistage` + `midistage/tauri`）**：通过 `has(globalThis, "__TAURI_INTERNALS__")` 探测运行时，优先原生 `cpal` + `midir`，异常自动降级到 Web 层；同进程静态链接至 Win / Mac / Linux / iOS / Android。
- **SoundFont 零内置 + 分层供给 + 纯采样器**：引擎本体不含 `.sf2` 资产，支持用户整包拖入、按 `requiredPrograms` 懒加载裁剪切片热插拔、直接挂载自定义 `.wav`/`.mp3`/PCM 多音区采样器（单采样变调弹旋律或自定义鼓组），以及 0 KB 基础波形首响兜底。
- **双生态分发**：JS/TS 端支持 npm / GitHub 预构建安装（消费方免装 Rust）；Rust 端根 Cargo Workspace 支持 crates.io 与 GitHub `git` 依赖直接引用 `midistage-core` / `tauri-plugin-midistage`。

## 仓库模块

| 层级 | 路径 | 说明 |
|---|---|---|
| **L1 纯 Rust 核心** | [crates/midistage-core](./crates/midistage-core) | 零平台 I/O：`midly` SMF 解析、`PlaybackScore`、变拍号/变速（含线性 BPM 渐快渐慢）前缀和二分、`MidiStateChaser`、A-B 循环防粘键、移调免鼓轨、节拍器、分槽 `rustysynth` + 0 KB 兜底波形 |
| **L2 WebAssembly 壳** | [crates/midistage-wasm](./crates/midistage-wasm) | 单线程极简 `extern "C"` 裸 ABI（零 `wasm-bindgen`、零 `SharedArrayBuffer`） |
| **L2 Tauri 2 插件** | [crates/tauri-plugin-midistage](./crates/tauri-plugin-midistage) | 原生 `cpal` 音频（设备回退 + 防切换竞态）+ `midir` 硬件 MIDI（Android < API 29 自动降级） |
| **L3 TypeScript SDK** | [packages/midistage](./packages/midistage) | Subpath Exports（`.` / `./web` / `./tauri` / `./worklet` / `./wasm`）与 `SoundBankProvider` 协议 |
| **L4 离线 SF2 裁片 CLI** | [crates/midistage-sf2-split](./crates/midistage-sf2-split) | 纯 Rust RIFF/SF2.01 离线按 `(bank, program)` 裁片工具，生成 `manifest.json` + 单乐器微型 `.sf2` |
| **零依赖网页 Demo** | [examples/web-demo](./examples/web-demo) | 无构建器、无 COOP/COEP 响应头，执行 `pnpm run build && pnpm run demo` 即可浏览器实听 |

## 快速命令

```bash
# 编译 WASM + TypeScript SDK（含纯打包硬校验）
pnpm run build

# 启动零 COOP/COEP 本地浏览器试听页（http://127.0.0.1:4173）
pnpm run demo

# 离线裁剪 SoundFont（生成单乐器切片 + manifest.json）
cargo run -p midistage-sf2-split -- path/to/bank.sf2 --out dev_temp/sf2-slices
```

详细设计规范见 [spec/README.md](./spec/README.md)：
- [架构、分层与纯打包规范](./spec/architecture-and-packaging.md)
- [技术选型与决策记录](./spec/tech-selection.md)
