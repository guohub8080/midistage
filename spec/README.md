# midistage 技术规格大纲（Single Source of Truth）

> 本文档是 `midistage` 唯一权威技术规格：由 Planner / 人类维护，Worker **只读**（有调整建议写在工单 `RECEIPT` 提议）。
> 分工边界：`AGENTS.md` 写 AI 行为红线与导航；本目录 `spec/` 写系统**当前必须遵守的硬契约**；`docs/` 写面向人的指南与决策记录；`handoffs/` 放单次施工工单。

## 规格索引

- [architecture-and-packaging.md](./architecture-and-packaging.md) — 四层架构、能力级 Fallback、SoundFont 裁剪分层与「纯打包」硬契约
- [tech-selection.md](./tech-selection.md) — 依赖与许可证选型、排除项记录及实现前待定项

---

## 1. 定位与目标

### 北极星定位
`midistage` 是一个**小巧、双端同源（Rust 原生 + WebAssembly）、框架无关的灵活 MIDI 播放引擎 SDK**，专为**五线谱网页、简谱网页、练琴工具与 Tauri 2 跨端音乐应用（如 `museason`）**打造。

它用**一份纯 Rust 播放核心**同时服务：
- **纯 Web 静态部署**：编成轻量 `.wasm` 跑在浏览器 `AudioWorklet` 里，配合 Web MIDI API，直接替换网页乐谱/简谱的脆弱 JS 播放引擎；
- **本地跨端宿主（Tauri 2）**：同进程静态链接到 Win / Mac / Linux / iOS / Android 原生层，优先使用原生低延迟音频与原生 MIDI，异常时自动平滑降级到 Web 层。

### 明确的非目标（严禁范围蔓延）
- **不做重型 DAW 编辑器**：不包含钢琴卷帘编辑、BoxGraph/ValueTree 事务对象图、Undo/Redo 撤销栈、多轨录音/Comping、VST3/AUv3 插件宿主或重型效果器机架。
- **不绑定任何前端框架**：TypeScript SDK 禁止依赖 React / Vue / Svelte / Jotai / TanStack。
- **不内置任何 `.sf2` SoundFont 音色资产**：引擎本体 0 音色二进制文件，彻底隔离体积与音色版权风险。
- **不做谱面排版与乐理记号解析**：反复记号、跳房子、倚音/颤音展开由上层五线谱/简谱编译器完成，本引擎只接收标准 `.mid` 或编译后的线性 `PlaybackScore`。

---

## 2. 架构与模块划分

自底向上严格分为 4 层，**只允许上层依赖下层，严禁反向依赖**：

| 层级 | 目标模块 | 语言 / 形态 | 职责 |
|---|---|---|---|
| **L1 播放与合成核** | `crates/midistage-core` | 纯 Rust（零平台 I/O） | `.mid` 解析、结构化 `PlaybackScore` 加载、变拍号/变速时间线、A-B 循环、无损调速、移调、分轨 Mute/Solo、Seek State Chasing、节拍器、`requiredPrograms` 分析、分槽多音色合成混音 + 0 KB 兜底波形 |
| **L2 双端运行时壳** | `crates/midistage-wasm`<br>`crates/tauri-plugin-midistage` | Rust → `.wasm`<br>Rust → Tauri 2 插件 | WASM 单线程 AudioWorklet 渲染封装（无 SAB）；Tauri 原生 `cpal` 音频输出 + `midir` 原生 MIDI 命令与事件桥接（同进程静态链接） |
| **L3 框架无关 SDK** | `packages/midistage` | TypeScript（Subpath Exports） | 统一 `PlayerClient` / `MidiOutputPort` 接口、能力级有序 Fallback 解析器、`AudioWorklet` 托管、纯 Web 零 Tauri 入口（`midistage/web`）与 Tauri 入口（`midistage/tauri`） |
| **L4 音色供给与裁片** | `SoundBankProvider`（SDK 内接口）<br>`crates/midistage-sf2-split`（后期离线 CLI） | TS 接口 + 内置 Adapter<br>Rust CLI | 对接用户整包 `.sf2`、宿主静态托管的按乐器裁剪子库（`manifest.json` + 单乐器 `.sf2`）与缓存（OPFS / 本地磁盘），支持运行时按乐器热插拔 |

---

## 3. 核心契约与不变量

1. **双输入入口契约**：
   - `loadMidi(bytes: Uint8Array)`：支持 Standard MIDI File（Format 0 / 1）。
   - `loadScore(score: PlaybackScore)`：支持五线谱/简谱上层传入已展开的音符、速度与拍号表，**透传 `noteId` / `measureId`**，引擎在播放时按采样帧实时回推当前 `(bar, beat, tick)` 与触发中的 `noteId` 供光标零漂移高亮。
2. **播放数学不变量**：
   - 变拍号与变速下 `tick ↔ seconds` 双向换算必须精确且无浮点累加漂移（采用分段前缀和 + 二分查找）。
   - A-B 循环回绕、停止、Seek、Mute 切换时必须正确释放发声中的音符（防粘键）。
   - 任意位置 Seek 后必须执行 **MIDI State Chasing**（补发当前生效的 Bank Select / Program Change / 关键 CC / Pitch Bend / 延音踏板）。
   - 实时移调（Transpose）必须自动豁免 MIDI Channel 10（index 9）鼓轨。
3. **能力级 Fallback 契约**：
   - 运行时按显式优先级链协商（音频：`tauri-native` → `web-wasm-worklet` → `silent`；硬件 MIDI：`tauri-native` → `web-midi` → `none`）。
   - 每次协商必须暴露可观测的诊断状态（当前命中后端、跳过的后端与失败原因），绝不静默吞错。
4. **纯打包（Pure Packaging）硬契约**：
   - `midistage/web` 入口必须实现 **100% 零 `@tauri-apps/*` 依赖**，可被 Vite / Rollup / esbuild 完整 Tree-shake。
   - Web 端 WASM `AudioWorklet` 必须支持单线程 `MessagePort` 模式，**不依赖 `SharedArrayBuffer`**，确保无需 `COOP`/`COEP` 响应头即可部署至任意静态托管或嵌入 `<iframe>`。
   - 移动端（iOS / Android）原生构建必须采用**同进程静态链接**，严禁任何子进程 / Tauri sidecar。
5. **SoundFont 解耦与热插拔契约**：
   - 不提供任何 `.sf2` 时，内置 0 KB 纯代码兜底波形必须可立即发声。
   - 新加载单乐器 `.sf2` 切片挂载到对应 `(bank, program)` 槽位时，不得打断其他正在发声的声部。

---

## 4. 质量与验收红线

- **核心单测**：`midistage-core` 必须覆盖变拍号、阶跃变速、A-B 循环防粘键、Seek State Chasing、Transpose 豁免鼓轨、`requiredPrograms` 提取与 0 KB 兜底渲染。
- **实时音频纪律**：音频回调（`cpal` 回调与 `AudioWorklet::process`）禁止锁竞争、阻塞 I/O 与不必要的每块堆分配。
- **纯 Web 打包校验**：构建纯 Web 产物时，bundle 中不得包含 `@tauri-apps` 引用，且可在无 `COOP`/`COEP` 头的静态服务下正常播放。
- **发包规范**：TypeScript 包遵循 `exdevai` 的 `ts-pkg` 约束（禁止提交 `link:`、禁止硬编码 registry、通过 `npm pack --dry-run` 校验打包清单）。
