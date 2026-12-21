# midistage 分层架构、音色供给与纯打包规范

本文细化 [spec/README.md](./README.md) 中的分层边界、双端 Fallback 协商、SoundFont 裁剪分层以及多形态打包交付契约。当前阶段仅锁定设计与边界，**尚未进入代码实现**。

---

## 1. 逻辑分层与数据流

```text
  五线谱(MusicXML/OSMD) / 简谱网页 / museason(React+TanStack)
                           │  只调用统一 TS API（框架无关）
                           ▼
┌────────────────────────────────────────────────────────────────┐
│ L3  packages/midistage（Subpath Exports）                       │
│   ├── midistage        自动/组合入口（Resolver + 类型 + 端口）    │
│   ├── midistage/web    纯 Web 后端（WASM AudioWorklet + WebMIDI）│
│   └── midistage/tauri  Tauri 2 后端（IPC 桥接，optional peer）   │
│   └── SoundBankProvider 接口（整包 / 分片清单 / 0KB 兜底）       │
└───────────────────┬──────────────────────────┬─────────────────┘
                    │ 纯 Web 或 Tauri 降级      │ Tauri 原生优先
                    ▼                          ▼
┌──────────────────────────────┐  ┌──────────────────────────────┐
│ L2-Web: midistage-wasm       │  │ L2-Native: tauri-plugin-...  │
│  • 单线程 AudioWorklet       │  │  • cpal 原生音频线程          │
│  • MessagePort 传指令与字节  │  │  • midir 原生硬件 MIDI        │
│  • 零 SAB / 零 COOP-COEP     │  │  • 同进程静态链接（无子进程）  │
└──────────────┬───────────────┘  └──────────────┬───────────────┘
               └───────────────┬─────────────────┘
                               ▼ 共用 100% 同一套纯 Rust 核心
┌────────────────────────────────────────────────────────────────┐
│ L1  crates/midistage-core（零平台 I/O，可独立原生/WASM 编译）    │
│   • 输入层：load_midi (midly) / load_score (带 noteId/measureId)│
│   • 时间线：TimeSigMap + TempoMap（前缀和 + 二分 O(log N)）      │
│   • 调度器：A-B Loop / 无损调速 / 移调(免鼓轨) / Mute-Solo /    │
│             Seek State Chasing / 变拍号节拍器 / 光标采样帧反算   │
│   • 合成路由：(bank, program) 分槽 rustysynth + 0KB 兜底波形    │
└────────────────────────────────────────────────────────────────┘
```

### 计划仓库目录骨架（实现期遵守）

```text
midistage/
├── Cargo.toml                        # Rust Workspace
├── crates/
│   ├── midistage-core/               # L1 纯 Rust 播放与合成核
│   ├── midistage-wasm/               # L2 WebAssembly 导出壳
│   ├── tauri-plugin-midistage/       # L2 Tauri 2 原生插件（cpal + midir）
│   └── midistage-sf2-split/          # L4 离线裁片 CLI（后期阶段）
├── packages/
│   └── midistage/                    # L3 框架无关 npm 包（含 subpath exports 与 worklet 产物）
├── spec/                             # 权威规格
├── handoffs/                         # exdevai 工单区
└── dev_temp/                         # 本地临时调试与示例样本（不入库）
```

---

## 2. 纯打包（Pure Packaging）交付契约

`midistage` 必须同时支持**独立纯 Web 静态打包**、**Tauri 2 双端同构打包**与**独立 SDK 发包**，互不污染：

### 形态 A：纯 Web 静态打包（五线谱 / 简谱网页优先场景）
- **入口**：`import { createWebPlayer } from "midistage/web"`。
- **零 Tauri 污染**：
  - `@tauri-apps/api` 在 `packages/midistage/package.json` 中仅声明为 `optional: true` 的 `peerDependencies`；
  - `midistage/web` 及其传递依赖链中**严禁出现任何 `@tauri-apps/*` 静态或动态导入**；
  - 宿主 Vite / Rollup / esbuild 打包后，bundle 仅包含 JS SDK、单线程 `worklet.js` 与 `.wasm` 资产。
- **零服务器依赖与零响应头门槛**：
  - WASM 跑在普通单线程 `AudioWorklet` 中，主线程通过 `MessagePort`（配合 Transferable `ArrayBuffer`）传递 `.wasm`、`.sf2` 字节与播放控制命令；
  - **不使用 `SharedArrayBuffer`**，因此无需服务端配置 `Cross-Origin-Opener-Policy` / `Cross-Origin-Embedder-Policy`，可直接部署至 GitHub Pages、Cloudflare Pages、Vercel、任意 CDN 或嵌入第三方 `<iframe>`。

### 形态 B：Tauri 2 双端同构打包（如 `museason`）
- **入口**：`import { createPlayer } from "midistage"` 配合 `midistage/tauri` 与 `midistage/web`。
- **一码双出**：
  - 宿主执行纯前端 `pnpm build` 时，运行时无 `__TAURI_INTERNALS__`，自动跳过原生探测并直走 `midistage/web`；
  - 宿主执行 `pnpm tauri build` 时，前端优先经 Tauri IPC 命中 `tauri-plugin-midistage`（Rust 原生低延迟），异常时在同一 WebView 内无缝降级到 `midistage/web`。
- **移动端合规**：原生端采用 Rust 同进程静态链接（编入主应用二进制），严禁派生子进程 / sidecar，确保满足 iOS App Store 规则。

### 形态 C：独立开源库发包（npm / GitHub / Rust Cargo 双生态分发）
- **JS/TS 包（支持 npm 与 GitHub 安装）**：
  - `packages/midistage` 配置规范 `exports` 映射（`.`、`./web`、`./tauri`、`./worklet`），遵循 `exdevai` 的 `ts-pkg` 与本地 Verdaccio 验证流程，发布包内随附预编译 `dist/`、`worklet.js` 与 `.wasm`；
  - 支持直接通过 **GitHub 安装**（如 GitHub Releases 预构建 `.tgz` tarball、GitHub Packages 或 CI 自动生成的独立预构建发布分支/tag）：主干源码分支仍坚持零编译产物入库，消费方安装 GitHub 预构建包时**无需本机安装 Rust / WASM 工具链**；同时规避 monorepo 子目录 `packages/midistage` 导致 `npm install github:<owner>/<repo>` 找不到根 `package.json` 的问题。
- **Rust Crates（支持 crates.io 与 GitHub `git` 依赖）**：
  - 仓库根维护标准 Cargo Workspace（`Cargo.toml`），任意纯 Rust 项目（CLI、桌面、游戏、嵌入式工具）与 Tauri `src-tauri` 既可通过 crates.io 安装，也可直接在 `Cargo.toml` 中通过 `git = "https://github.com/<owner>/midistage"` 引用 `midistage-core`、`tauri-plugin-midistage` 或 `midistage-sf2-split`；
  - `midistage-core` 保持零 Tauri、零浏览器、零平台 I/O 依赖，可完全独立编译与复用。

---

## 3. 能力级 Fallback 协商协议

能力协商与降级**不是在 Rust 中调用浏览器**，而是由运行在浏览器或 Tauri WebView（Windows Edge WebView2 / macOS & iOS WKWebView / Android WebView）内的统一 TS SDK 按优先级逐级试探：`Tauri IPC (Rust)` → `WebView/Browser (WASM AudioWorklet + Web MIDI)` → `安全兜底`（Tauri 运行时探测遵循本仓 TS 规范，使用 `es-toolkit/compat` 的 `has(window, "__TAURI_INTERNALS__")`，禁止 `in` 运算符）。

播放音频与硬件 MIDI 外发拆成两条独立协商链，互不绑死（例如：音频走原生 `cpal`，同时硬件 MIDI 可按需走原生 `midir` 或禁用）：

| 能力 | 优先级 1（本地原生） | 优先级 2（Web 降级） | 优先级 3（安全兜底） |
|---|---|---|---|
| **AudioEngine** | `tauri-native`（Rust `cpal` 独占失败自动退回共享默认设备） | `web-wasm-worklet`（Web Audio + 单线程 WASM `AudioWorklet`） | `silent-clock`（仅推进时间轴与光标，无声不崩） |
| **MidiOutput** | `tauri-native`（Rust `midir`：WinMM / CoreMIDI / ALSA / AMidi） | `web-midi`（`navigator.requestMIDIAccess`，适用于浏览器及 Chromium 系 WebView） | `none`（仅使用内置合成器，UI 提示原因） |

### 平台已知边界（必须显式暴露给上层 UI）
- **macOS / iOS WKWebView（Safari 内核）不支持 Web MIDI API**：苹果端硬件 MIDI 只能依赖优先级 1（Rust `midir` / CoreMIDI）；若原生初始化失败，协商链直接落到 `none` 并上报原因。
- **音频降级全平台可用**：所有现代浏览器与桌面/移动端 WebView 均支持 `AudioWorklet` + `WebAssembly`，因此即使原生 `cpal` 异常，Tauri WebView 内仍可平滑降级出声。
- **可观测性**：`player.getCapabilities()` 必须返回每项能力当前的 `{ activeBackend, attempts: [{ backend, ok, reason? }] }`，方便前端调试与用户排错。

---

## 4. SoundFont 分层与裁剪策略

`midistage` **本体不打包任何 `.sf2`**，通过 `SoundBankProvider` 协议实现引擎与音色解耦：

### 三级供给优先级
1. **用户自带 `.sf2`（整包模式）**：
   - 用户本地拖入文件或指定单个 `.sf2` 路径/URL；
   - Web 端经 Transferable `ArrayBuffer` 送入 Worklet 并可持久化到 OPFS / IndexedDB；本地端直接由 Rust 读取磁盘文件。
   - **内存红线**：禁止在 JS / Worklet / WASM 三处同时保留完整解压副本；采样保持 `i16` 紧凑存储。
2. **宿主按乐器预裁剪子库（Web 极速首响推荐）**：
   - 宿主离线运行 `midistage-sf2-split`（后期独立 CLI），将大体积 GM `.sf2` 按 `(bank, program)` 切分为 `manifest.json` + 单乐器微型 `.sf2` 放到静态 CDN；
   - `midistage-core` 加载 MIDI / `PlaybackScore` 后第一时间返回 `requiredPrograms: Array<{ bank, program, minNote, maxNote }>`；
   - `SplitManifestProvider` 仅按需拉取当前曲目实际用到的 1–6 个乐器文件（通常总计 1–5 MB 而非上百 MB）。
3. **内置 0 KB 纯代码兜底合成器**：
   - 任何乐器在 `.sf2` 未提供或尚在下载期间，自动由零资源基础波形合成器顶上，保证 **0ms 首响且永不因缺少音色而报错**。

### 分槽热插拔合成架构（含自定义纯采样器）
- `midistage-core` 内部按 `(bank, program)` 依严格优先级路由：
  1. **自定义多音区采样器槽位（`SampleSlot`）**：支持直接挂载裸 `.wav`（纯 Rust 解码）或紧凑 `i16` PCM（Web 端可通过 `AudioContext.decodeAudioData` 解码 `.mp3`/`.ogg`/`.flac`），支持单音采样 4 点 Hermite 插值变调演奏与多音区/多力度自定义鼓组映射（`keyLo..=keyHi`、`velLo..=velHi`、`isOneShot`、`shouldTrackPitch`、`loopMode`）；
  2. **单乐器 SoundFont 槽位（`rustysynth` 切片）**；
  3. **整包 SoundFont 银行**；
  4. **0 KB 纯代码兜底合成器**。
- 单个乐器 `.sf2` 切片或自定义采样挂载到对应槽位时，**不重建其他已就绪槽位，不打断其他正在发声的声部**。

---

## 5. 双输入契约与乐谱/简谱光标同步

为五线谱（如 MusicXML / OSMD）与简谱网页保留一等支持，但不污染底层引擎：

- **`loadMidi(bytes: Uint8Array)`**：直接解析标准 `.mid`，自动构建 `TempoMap`、`TimeSigMap` 与多轨事件流。
- **`loadScore(score: PlaybackScore)`**：接收上层乐谱/简谱编译器展开后的线性结构：
  - `ppqn`、`timeSignatures`、`tempoEvents`、`tracks`（每轨可绑定 `channel` / 默认 `program`）；
  - 每个音符可选携带 `noteId: string | number` 与 `measureId: string | number`（反复记号、跳房子、装饰音均由上层先展开为线性 tick 序列并保留源 ID 映射）。
- **实时播放头与光标回推**：
  - 渲染引擎根据当前已渲染采样帧反算精确 `(seconds, tick, bar, beat)`；
  - 在音频块边界（低频节流，避免每帧大对象通信）向外推送播放头快照与当前激活的 `activeNoteIds` / `measureId`，供五线谱与简谱直接高亮。
