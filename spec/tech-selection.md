# midistage 技术选型与决策记录

本文锁定 `midistage` 的核心依赖、开源协议与架构排除项，作为实现前的唯一选型依据。

---

## 1. 核心依赖选型表（已核验许可与跨端支持）

| 层级 / 能力 | 选定方案 | 开源协议 | 五端与 Web 支持核验 | 选型理由 |
|---|---|---|---|---|
| **SMF `.mid` 解析** | `midly` | **Unlicense**（公有领域） | 纯 Rust、零分配、原生与 `wasm32` 全通 | 事实标准，体积极小，支持解析多轨音符、Tempo、TimeSignature、Program/CC |
| **SoundFont 合成** | `rustysynth` | **MIT** | 纯 Rust，内部采样 `i16` 预分配零 GC，原生与 `wasm32` AudioWorklet 均实测友好 | 轻量、无外部 C 依赖、WASM 编译体积小、适合按乐器分槽挂载 |
| **原生音频输出** | `cpal` | **Apache-2.0** | Win (WASAPI) / Mac (CoreAudio) / Linux (ALSA) / **iOS (CoreAudio + AVAudioSession)** / **Android (AAudio, API 26+)** | Rust 跨五端音频 I/O 事实标准，免 C++ 联编 |
| **原生硬件 MIDI** | `midir` | **MIT** | Win (WinMM) / Mac (CoreMIDI) / Linux (ALSA) / **iOS (CoreMIDI)** / **Android (AMidi + JNI, API 29+)** | 补齐移动端 WebView 不支持 Web MIDI 的短板 |
| **Web 端音频执行** | 单线程 `AudioWorklet` + `midistage-wasm` | Web 标准 | 全现代桌面/移动浏览器与 WebView 均支持 | 不依赖 `SharedArrayBuffer`，免 `COOP`/`COEP` 响应头，兼容任意静态托管与 `<iframe>` |
| **Web 端硬件 MIDI** | Web MIDI API（`navigator.requestMIDIAccess`） | Web 标准 | Chrome / Edge / Firefox / Chromium WebView 支持（Safari/WKWebView 不支持，由降级链兜底） | 浏览器直连硬件 MIDI 设备的标准接口 |
| **TS 工具库** | `es-toolkit`（`predicate` / `compat`） | **MIT** | 纯 ESM，Tree-shake 友好 | 符合仓库 `exdevai` `--preset ts-pkg` 代码规范 |

### 依赖许可汇总
- 所有已选核心依赖均为宽松协议（**Unlicense / MIT / Apache-2.0**），零 Copyleft 传染。
- 推荐 `midistage` 自身采用 **`MIT OR Apache-2.0`**（Rust 生态最通用双许可）或纯 **`MIT`**。

---

## 2. 明确排除的方案及原因

| 候选方案 | 排除原因 |
|---|---|
| **复用 `openDAW` Rust crates（AGPL-3.0）** | `openDAW` 面向重型在线 DAW（BoxGraph、40+ 设备、WASM `call_indirect` 宿主），对纯播放器而言 90% 功能冗余；且已于 `2026-12-09`（commit `43f66fc`）移除商业双授权改为纯 AGPL-3.0，会限制 `midistage` 作为通用底层 SDK 被各类项目集成。 |
| **Tracktion Engine + JUCE 8（GPLv3 / 双商业授权）** | 优势在于 VST3/AUv3 插件宿主、多轨录音与专业音频 Warp；纯 MIDI 播放场景严重过重，且跨五端 C++20/CMake/JUCE 主线程与 Android JNI 联编复杂度远高于纯 Rust。 |
| **直接基于 SpessaSynth（纯 TS/JS）** | Web 端很成熟，但纯 JS/Web 架构无法由同一份核心直接编译为原生 Rust 跑在 Tauri 五端低延迟线程上。 |
| **Emscripten FluidSynth（`js-synthesizer`）** | C/Emscripten 封装体积偏重，与 Rust/Tauri 原生核心割裂，需要维护两套桥接。 |
| **多线程 `SharedArrayBuffer` AudioWorklet** | 强依赖服务端 `COOP`/`COEP` 跨域隔离响应头，会破坏第三方静态托管与 `<iframe>` 嵌入场景（纯打包大忌）。 |
| **`music21`（Python）** | 面向离线音乐学与乐理分析，不具备实时采样块调度能力，且无法轻量化打包进 Web 与移动端。 |

---

## 3. 备选保留观察项（不急于引入，但架构预留抽象）

1. **合成器后端抽象（`SynthBackend` trait）**：
   - 首期内置 `rustysynth`（MIT）+ 0 KB 纯代码兜底波形；
   - 通过极薄 trait 隔离，未来若需要更接近 FluidSynth 规格的调制器/效果器，可无缝评估替换为纯 Rust 的 `OxiSynth`（同样支持 WASM）而不影响上层 API。
2. **离线裁片工具 `midistage-sf2-split`**：
   - 首期先定义好 `manifest.json` 协议与 `SoundBankProvider` 接口；
   - 离线 RIFF/SF2 裁片 CLI 作为独立第二阶段 crate 实现，不阻塞核心播放核落地。

---

## 4. 已拍板的实现决策（2026-12-21 冻结）

1. **仓库开源协议**：采用 **`MIT OR Apache-2.0`** 双许可（纯宽松协议，零 Copyleft 传染）。
2. **`midistage-wasm` 导出方式**：采用 **零 `wasm-bindgen` 的极简 `extern "C"` 裸 ABI + 线性内存指针**。
   - `AudioWorkletGlobalScope` 缺少 `window` / `fetch` / `URL`（旧版 Safari/WebView 亦可能缺 `TextDecoder`），裸 ABI 让 Worklet 直接 `WebAssembly.instantiate(bytes)` 即可运行，无胶水垫片坑、体积更小、全浏览器/WebView 兼容。
   - 编译采用工作区默认 `opt-level = "z"` + `lto = true` + `strip = true` + `panic = "abort"`，对热点合成 crate（`midistage-core` / `rustysynth`）按需提升 `opt-level = 3` 平衡体积与实时性能。
3. **Android 最低系统版本**：`cpal`（AAudio）支持 Android API 26+，原生 `midir`（AMidi）要求 **Android API 29+（Android 10+）**；在 Android < 29 设备上自动跳过原生 MIDI 并返回结构化诊断原因，降级至 WebMIDI / 内置合成，保证音频正常播放。
4. **GitHub 直装 npm 包形态**：主干源码保持零编译产物入库；发布流水线同时产出 **GitHub Releases 预构建 `.tgz`** 与带顶层 `package.json` + 预编译 `dist/`/`.wasm` 的 **`dist` 发布 tag/分支**，使纯前端消费方从 npm 或 GitHub 安装均无需本机安装 Rust 工具链。

---

## 5. 架构期前置防坑不变量（吸收业界生产踩坑经验，完全独立干净实现）

1. **大 SoundFont 零冗余内存**：`rustysynth` 原生保持 `i16` 采样，Web 端以 Transferable `ArrayBuffer` 一次交接进 WASM 线性内存，严禁 JS / Worklet / WASM 同时保留多份完整副本。
2. **退化变速段防御**：`TempoMap`（含平滑 `accelerando`/`ritardando` 曲线）对两端 BPM 相等（防 `0 / 0 = NaN`）、零时长与非有限浮点做显式防御与单测覆盖。
3. **音频输出安全净化**：渲染出的 PCM 采样遇到 `NaN` / `Infinity` 统一钳位清零，并在 Stop / Seek 切换处加短促淡出（3–5 ms）防爆音与咔哒声。
4. **Worklet 启动探针与通道可观测性**：Web 端初始化 `AudioWorklet` 时执行显式握手探针与超时判定，为全部 `MessagePort` 命名以便报错定位；输出设备打开/切换失败自动回退默认设备，并按最新请求序号防快速切换竞态。
