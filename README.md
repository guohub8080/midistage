# midistage

小巧、双端同源（**Rust 原生 + WebAssembly**）、框架无关的灵活 MIDI 播放与实时演奏引擎 SDK（`MIT OR Apache-2.0`）。

- **纯 Web 静态打包（`midistage/web`）**：单线程零 `wasm-bindgen` WASM `AudioWorklet` + Web MIDI，**100% 零 `@tauri-apps/*` 依赖、零 `SharedArrayBuffer` / `COOP-COEP` 门槛**，专为五线谱网页、简谱网页、交互电子书与练琴工具打造。
- **Tauri 2 双端同构（`midistage` + `midistage/tauri`）**：通过 `has(globalThis, "__TAURI_INTERNALS__")` 自动探测环境并直连 Tauri 2 内置 `__TAURI_INTERNALS__.invoke`（**全包零 `@tauri-apps/api` 依赖**，大 `.sf2`/`.sf3`/`.wav`/PCM 走原生二进制 IPC），优先走原生 `cpal` + `midir`，异常或未装插件时自动降级到 Web 层；插件内置 `permissions/default.toml`（宿主加 `"midistage:default"` 即可放行）。
- **零 `.sf2` 包袱 + 24 套自带 0 KB 算法音色开箱即用**：引擎本体不内置任何 `.sf2`/音频资产，同时**原生内置 24 套 0 KB 纯代码算法合成器 ID（`midistage/*`）**，覆盖完整「四大件（钢琴 / 吉他 / 提琴弦乐 / GM 鼓组）+ Pad + FM + 民乐拨弦 + Chiptune」，**装完包零配置、断网即可直接出声**。
- **SoundFont（`.sf2`/`.sf3`）+ Sampler + Synth 任意混排**：通过统一 `id` 注册表自由装载自定义 `.sf2`/`.sf3`、纯音频 Sampler（`.wav`/`.mp3`/`.ogg`/`.flac`/PCM）与自定义算法合成器，底层按 `id` + SHA-256 自动跨曲共享内存，同一首曲子内各轨可任意混用。
- **原生低延迟 MIDI 收发 & 虚拟 MIDI 设备**：Tauri 2 下硬件/虚拟 MIDI 输入直通 Rust `cpal` 音频线程出声（零 JS 往返、零浏览器弹窗），提供统一 `onMidiIn` / `onMidiOut` 快捷监听与 Web 端按需权限申请。

---

## 快速上手（零配置，直接出声）

```bash
# JS / TS（从 GitHub 预构建分发安装，免装 Rust 工具链；首次推送 v* tag 后可用）
pnpm add github:guohub8080/midistage#dist-v0.1.0   # 锁定版本（推荐）
# 或跟随最新预构建快照：
pnpm add github:guohub8080/midistage#dist
# 或直接安装 GitHub Release 产物：
pnpm add https://github.com/guohub8080/midistage/releases/download/v0.1.0/midistage-0.1.0.tgz
```

Rust / Tauri 项目直接在 `Cargo.toml` 中通过 Git 引用（无需 crates.io）：

```toml
tauri-plugin-midistage = { git = "https://github.com/guohub8080/midistage.git", tag = "v0.1.0" }
# 或纯 Rust 核心：
midistage-core = { git = "https://github.com/guohub8080/midistage.git", tag = "v0.1.0" }
```

无需下载任何 SoundFont，无需配置 CDN，直接填自带的 `midistage/*` ID 就能立刻演奏完整乐队：

```ts
import { createPlayer } from "midistage"

const player = await createPlayer()

await player.loadScore({
  ppqn: 480,
  tempoEvents: [{ tick: 0, bpm: 112, curve: "step" }],
  timeSignatures: [{ tick: 0, numerator: 4, denominator: 4 }],
  tracks: [
    {
      id: "piano",
      name: "Piano",
      defaultChannel: 0,
      soundFontId: "midistage/piano-physical-grand",
      notes: [
        { startTick: 0, durationTicks: 480, pitch: 60, velocity: 100 },
        { startTick: 480, durationTicks: 480, pitch: 64, velocity: 96 },
        { startTick: 960, durationTicks: 960, pitch: 67, velocity: 104 },
      ],
    },
    {
      id: "pad",
      name: "Warm Pad",
      defaultChannel: 1,
      soundFontId: "midistage/va-warm-pad",
      notes: [
        { startTick: 0, durationTicks: 1920, pitch: 48, velocity: 72 },
        { startTick: 0, durationTicks: 1920, pitch: 55, velocity: 72 },
      ],
    },
    {
      id: "drums",
      name: "808 Drums",
      defaultChannel: 9,
      soundFontId: "midistage/drum-kit-808",
      notes: [
        { startTick: 0, durationTicks: 240, pitch: 36, velocity: 116, channel: 9 },   // Kick
        { startTick: 480, durationTicks: 240, pitch: 38, velocity: 105, channel: 9 }, // Snare
        { startTick: 960, durationTicks: 240, pitch: 42, velocity: 90, channel: 9 },  // Closed Hat
      ],
    },
  ],
})

await player.play()
```

同样支持零配置实时弹奏（如屏幕钢琴键、MIDI 键盘）：

```ts
await player.setLiveSoundFont({ channel: 0, soundFontId: "midistage/piano-physical-grand" })
await player.sendLiveMidi({ status: 0x90, data1: 60, data2: 100 }) // Note On C4
```

---

## 自带开箱即用 ID 全表（24 套 0 KB 算法音色，零配置）

以下 **24 个 `midistage/*` ID** 直接内置于 Rust / WASM 同源内核中（纯数学 DSP 参数，0 KB 音频体积），**无需 `loadSoundFont`、无需网络、无需任何多余配置**，可在 `PlaybackScore.tracks[].soundFontId`、标准 `.mid` 轨名标签 `@sf:<id>` 以及 `setLiveSoundFont` 中直接使用。

代码里也可直接导入常量获取完整清单与 TypeScript 自动补全：

```ts
import { BUILTIN_SYNTH_IDS, BUILTIN_SYNTH_PRESETS, isBuiltinSynthId } from "midistage"
```

### 1. 四大件（钢琴 / 吉他 / 提琴弦乐 / GM 鼓组）

| 自带 ID | 合成内核 | 音色说明 | 推荐用途 |
|---|---|---|---|
| `midistage/piano-physical-grand` | `pluck` | 物理建模三角钢琴（双弦微失谐 + 毛毡锤击 + 琴体共鸣） | 独奏/伴奏默认钢琴 |
| `midistage/piano-bright-stage` | `pluck` | 明亮舞台钢琴（偏硬琴槌 + 宽立体声） | 流行/摇滚/清晰旋律线 |
| `midistage/guitar-steel-acoustic` | `pluck` | 钢弦民谣吉他（双弦 Karplus-Strong） | 民谣扫弦/分解和弦 |
| `midistage/guitar-electric-clean` | `pluck` | 清音电吉他（干净拾音器拨弦） | 流行/Funk/爵士清音 |
| `midistage/pluck-nylon-guitar` | `pluck` | 尼龙古典吉他（温暖圆润木箱共鸣） | 古典/指弹独奏 |
| `midistage/violin-bowed-solo` | `subtractive` | 独奏小提琴（延迟揉弦 + 520 Hz 琴箱共振峰） | 弦乐独奏/副旋律 |
| `midistage/strings-ensemble` | `subtractive` | 交响弦乐群（宽立体声失谐合奏） | 管弦铺底/抒情和声 |
| `midistage/drum-kit-808` | `drum_kit` | 经典 TR-808 电子 GM 鼓组（完整键位 35–81 + 开闭镲互切） | 电子/流行/嘻哈鼓轨（Channel 9） |
| `midistage/drum-kit-acoustic` | `drum_kit` | 原声/流行混合 GM 鼓组（紧致军鼓 + 金属镲片） | 乐队/练琴节拍鼓轨（Channel 9） |

### 2. Pad 与模拟减法合成（VA Subtractive，实时响应 `CC74` 亮度 / `CC71` 共振）

| 自带 ID | 合成内核 | 音色说明 |
|---|---|---|
| `midistage/va-warm-pad` | `subtractive` | 温暖模拟铺底 Pad（慢起音 + 滤波器 LFO 呼吸感） |
| `midistage/va-analog-bass` | `subtractive` | 模拟锯齿 + Sub 低音贝斯 |
| `midistage/va-super-lead` | `subtractive` | 双锯齿失谐 Super Lead 合成主音 |
| `midistage/va-synth-brass` | `subtractive` | 80s 复音模拟合成铜管 |

### 3. 4-op FM 合成（电钢 / 钟铃 / 贝斯）

| 自带 ID | 合成内核 | 音色说明 |
|---|---|---|
| `midistage/fm-dx-epiano` | `fm` | 经典 DX 风格电钢（带金属敲击泛音） |
| `midistage/fm-glass-bells` | `fm` | 晶莹玻璃钟琴 / 钢片琴 |
| `midistage/fm-wind-chimes` | `fm` | 水晶风铃（非谐波金属泛音 + 长余韵） |
| `midistage/fm-punch-bass` | `fm` | 颗粒感强弹性 FM 贝斯 |

### 4. 民乐与弹拨物理建模（Karplus-Strong）

| 自带 ID | 合成内核 | 音色说明 |
|---|---|---|
| `midistage/pluck-pipa` | `pluck` | 琵琶物理拨弦（清脆近桥弹拨） |
| `midistage/pluck-guzheng` | `pluck` | 古筝物理拨弦（宽广余韵） |
| `midistage/pluck-harp` | `pluck` | 温暖指弹竖琴 |

### 5. Chiptune / 8-bit 复古游戏机

| 自带 ID | 合成内核 | 音色说明 |
|---|---|---|
| `midistage/chip-square-lead` | `chiptune` | NES 25% 脉宽方波主音（带颤音） |
| `midistage/chip-pwm-arp` | `chiptune` | SID 脉宽调制大三和弦琶音（`[0, 4, 7]`） |
| `midistage/chip-triangle-bass` | `chiptune` | NES 4-bit 量化三角波贝斯 |
| `midistage/chip-retro-noise` | `chiptune` | 复古 LFSR 移位寄存器噪声打击乐 |

> **兜底机制与无痛升级**：
> - 若轨道完全**不填 `soundFontId`** 且未加载任何 `.sf2`/`.sf3`，引擎仍自带 0 KB 基础合成兜底波形，保证绝不静音或报错。
> - **任意 `midistage/*` 自带 ID 均可被覆盖**：只要用同名 `id` 调用 `player.loadSoundFont({ id: "midistage/piano-physical-grand", url: "..." })`，就会无缝切换为你自己的真实 `.sf3`/`.sf2` 或 Sampler，调用 `unregisterSoundFont` 后自动恢复内置算法音色——**曲谱一行都不用改**。

### 附：接入配套实录 CDN 音色库（`expub-soundfont`，可选）

如需高音质真琴实录（Yamaha C5/C3/CP-80/DX7、中国民乐二胡/古筝/竹笛/洞箫/唢呐、TR-808/LinnDrum/MuldjordKit 棚录鼓、GeneralUser/Fluid/MuseScore 全套 GM 切片，共 55 包 / 507 条音色），只需一行清单即可按需懒加载：

```ts
await player.loadSoundFontManifest("https://expub-soundfont.pages.dev/soundfonts.json")
// 之后轨道直接引用清单内的 id，例如：
// - "expub/piano-upright-kw/0-0-upright-piano-kw"（Kawai 立式钢琴 0.80 MB）
// - "expub/piano-salamander-c5/0-0-salamander-grand"（Yamaha C5 三角钢琴）
// - "expub/erhu/0-0-erhu" / "expub/guzheng/0-0-guzheng" / "expub/dizi/0-0-dizi"
// - "expub/drum-tr808/128-0-tr-808-kit" / "expub/gm-generaluser/0-0-stereo-grand"
```

---

## 自定义 SoundFont（`.sf2` / `.sf3`）怎么做

Rust 原生与 WASM 双端同源支持标准 **`.sf2`** 与 Ogg Vorbis 压缩的 **`.sf3`**（体积缩小 5–8 倍），按 `id` + SHA-256 自动去重并共享内存（`Arc<SoundFont>`）。

### 1. 按自定义 `id` 装载（推荐，跨曲共享内存）

支持四种数据源：`url`（远程/本地路径）、`bytes`（用户拖拽/内存 `Uint8Array`）、`filePath`（Tauri 原生零拷贝直读磁盘）、`load`（自定义异步加载器）：

```ts
// 方式 A：通过 URL 装载（带 sha256 可自动做浏览器离线缓存与完整性校验）
await player.loadSoundFont({
  id: "my-studio/steinway-d",
  url: "https://cdn.example.com/sf/steinway-d.sf3",
  sha256: "optional-64-char-hex-sha256",
})

// 方式 B：用户拖拽本地 .sf2 / .sf3 文件
const bytes = new Uint8Array(await file.arrayBuffer())
await player.loadSoundFont({
  id: "user/my-piano",
  bytes,
})

// 方式 C：Tauri 2 桌面/移动端直接从磁盘零拷贝读取（不经过 WebView 搬运字节）
await player.loadSoundFont({
  id: "local/grand-piano",
  filePath: "/path/to/grand-piano.sf3",
})

// 方式 D：自定义异步读取（如解密后的加密电子书资产、OPFS、自定义压缩包）
await player.loadSoundFont({
  id: "book/secret-harp",
  load: async () => await decryptAsset("harp.sf3.enc"),
  shouldPersistCache: false, // 敏感解密内容禁止落盘缓存
})
```

装载后在曲谱或标准 `.mid` 中绑定该 `id`：

```ts
// 1. PlaybackScore：整曲默认或按轨指定
await player.loadScore({
  ppqn: 480,
  defaultSoundFontId: "my-studio/steinway-d",
  tracks: [
    { id: "t0", notes: [...] },                                    // 走 defaultSoundFontId
    { id: "t1", soundFontId: "user/my-piano", notes: [...] },      // 指定该轨专用音色
    { id: "t2", soundFontId: "midistage/drum-kit-808", notes: [...] }, // 与内置合成器同曲混用
  ],
})

// 2. 标准 .mid 文件：在 MIDI Track Name / Instrument Name Meta 事件中写入标签即可自动绑定
//    支持三种写法："@sf:my-studio/steinway-d"  |  "[sf:my-studio/steinway-d]"  |  "sf=my-studio/steinway-d"
await player.loadMidi(midiBytes)
```

### 2. 声明式清单 + 离线打包 / CDN 多镜像自动降级 + 进度条

```ts
// 注册清单（不立刻下载音频，用到时自动拉取；支持 Tauri 本地资源 -> 网页静态目录 -> CDN 多镜像逐级兜底）
await player.loadSoundFontManifest({
  tauriLocal: { baseDir: "resource", manifestPath: "soundfonts/soundfonts.json" },
  localManifestUrl: "/soundfonts/soundfonts.json",
  fallbackManifestUrls: [
    "https://cdn-primary.example.com/soundfonts.json",
    "https://cdn-backup.example.com/soundfonts.json",
  ],
})

// 可选：带流式进度条预下载并预热进引擎内存
const offline = await player.inspectSoundFontsOffline(["my-studio/steinway-d"])
if (!offline.isFullyReady) {
  await player.preloadSoundFonts({
    ids: ["my-studio/steinway-d"],
    concurrency: 3,
    onProgress: (p) => {
      console.log(`${Math.round(p.ratio * 100)}% [${p.status}] ${p.currentId}`)
    },
  })
}
```

### 3. 播放标准 GM `.mid`：整包挂载或离线按乐器裁片懒加载

```ts
// 直接挂载整包 GM SoundFont
await player.loadSoundFontFull(gmSf2OrSf3Bytes)

// 或使用内置 CLI 把几十 MB 的 GM 大包离线切成单乐器微型 .sf3 切片 + manifest.json：
// cargo run -p midistage-sf2-split -- bank.sf2 --out public/sf-slices --sf3
import { createPlayer, SplitManifestSoundBankProvider } from "midistage"

const gmPlayer = await createPlayer({
  soundBankProvider: new SplitManifestSoundBankProvider({
    localManifestUrl: "/sf-slices/manifest.json",
    fallbackManifestUrls: ["https://cdn.example.com/sf-slices/manifest.json"],
  }),
})
// loadMidi 时自动分析曲谱实际用到的 requiredPrograms，只下载那几个乐器切片并热插拔挂载！
```

---

## 自定义 Sampler（纯音频采样器）怎么做

不需要打包 `.sf2`——直接拿任意 `.wav` / `.mp3` / `.ogg` / `.flac` 音频或原始 PCM 数组，就能做成支持**自动变调演奏、多音区、多力度、延音循环、One-Shot 打击乐**的乐器（`kind: "sample"`）。

### 1. 单音频快速做成可弹奏乐器

```ts
// 拿一个 C4 (MIDI 60) 的单音录音（.wav 在 Rust/WASM 内核直接解码，.mp3/.ogg/.flac 自动用 AudioContext 解码）
await player.loadSoundFont({
  id: "my-sampler/kalimba-c4",
  kind: "sample",
  url: "/samples/kalimba-c4.wav", // 也支持 bytes / load / pcm (Int16Array | Float32Array)
  sampleConfig: {
    rootPitch: 60,        // 原始录音的基音（C4 = 60），弹其他音高时自动按半音变调
    fineTuneCents: 0,     // 微调（音分）
    attackSec: 0.004,
    decaySec: 0.25,
    sustainLevel: 0.7,
    releaseSec: 0.45,
    gain: 1.0,
    pan: 0.0,             // -1.0（左）~ 1.0（右）
  },
})
```

### 2. 多音区 + 多力度分层（`shouldReplace: false` 叠加 Zone）

同一个 `id` 下先注册低音区/弱力度，再设 `shouldReplace: false` 逐层叠加更多音区，避免跨度太大变调失真：

```ts
// 第一层（默认 shouldReplace: true，初始化该 id）
await player.loadSoundFont({
  id: "my-sampler/guzheng",
  kind: "sample",
  url: "/samples/guzheng-c3-soft.wav",
  sampleConfig: {
    rootPitch: 48,
    keyLo: 36,
    keyHi: 59,
    velLo: 1,
    velHi: 79,
    releaseSec: 0.6,
  },
})

// 追加第二层（shouldReplace: false，叠加到同一 id 下）
await player.loadSoundFont({
  id: "my-sampler/guzheng",
  kind: "sample",
  url: "/samples/guzheng-c3-loud.wav",
  shouldReplace: false,
  sampleConfig: {
    rootPitch: 48,
    keyLo: 36,
    keyHi: 59,
    velLo: 80,
    velHi: 127,
    releaseSec: 0.6,
  },
})

// 追加高音区（C4 以上）
await player.loadSoundFont({
  id: "my-sampler/guzheng",
  kind: "sample",
  url: "/samples/guzheng-c5.wav",
  shouldReplace: false,
  sampleConfig: {
    rootPitch: 72,
    keyLo: 60,
    keyHi: 96,
    releaseSec: 0.5,
  },
})
```

### 3. 打击乐 / 音效 One-Shot 与长音延音循环（Loop）

```ts
// 打击乐鼓组：不同键位放不同鼓采样，关闭变调并设 One-Shot（放开按键不截断鼓尾音）
await player.loadSoundFont({
  id: "my-sampler/custom-drums",
  kind: "sample",
  url: "/samples/kick.wav",
  sampleConfig: {
    rootPitch: 36,
    keyLo: 36,
    keyHi: 36,
    isOneShot: true,
    shouldTrackPitch: false,
  },
})
await player.loadSoundFont({
  id: "my-sampler/custom-drums",
  kind: "sample",
  url: "/samples/snare.wav",
  shouldReplace: false,
  sampleConfig: {
    rootPitch: 38,
    keyLo: 38,
    keyHi: 38,
    isOneShot: true,
    shouldTrackPitch: false,
  },
})

// 弦乐/管乐长音循环：按住键期间在 [loopStart, loopEnd] 采样帧区间无缝循环，松键后走 releaseSec 淡出
await player.loadSoundFont({
  id: "my-sampler/erhu-sustain",
  kind: "sample",
  pcm: myFloat32OrInt16Pcm,
  sampleRate: 48_000,
  channels: 1,
  sampleConfig: {
    rootPitch: 62,
    loopMode: "sustain_loop", // "none" | "continuous" | "sustain_loop"
    loopStart: 4800,
    loopEnd: 42000,
    attackSec: 0.08,
    releaseSec: 0.25,
  },
})
```

---

## 自定义算法合成器（`kind: "synth"`）怎么做

`midistage` 内置 5 套零堆分配的纯 Rust DSP 算法引擎：**`pluck`**、**`subtractive`**、**`fm`**、**`drum_kit`**、**`chiptune`**。只需几百字节 JSON 即可定义新音色，Rust 原生与 WASM 听感 100% 一致。

### 1. 两种注册方式（行内对象 / 外置 `.synth.json`）

```ts
// 方式 A：直接传行内 synthPatch 对象（完整 TS 类型校验）
await player.loadSoundFont({
  id: "my-synth/dream-pad",
  kind: "synth",
  synthPatch: {
    version: 1,
    name: "Dream Pad",
    engine: "subtractive",
    gain: 0.8,
    polyphony: 16,
    stereoSpread: 0.5,
    osc1Wave: "saw",
    osc2Wave: "saw",
    osc2DetuneCents: 12,
    osc2Mix: 0.85,
    subMix: 0.2,
    filterKind: "lowpass",
    cutoffHz: 1000,
    resonance: 0.25,
    filterEnvAmountHz: 1500,
    lfoRateHz: 1.5,
    lfoFilterHz: 180,
    envelope: { attackSec: 0.3, decaySec: 0.8, sustainLevel: 0.85, releaseSec: 0.9 },
  },
})

// 方式 B：从 URL / 本地路径 / 清单加载外部 .synth.json 文件（Tauri 下支持 filePath 零拷贝）
await player.loadSoundFont({
  id: "my-synth/custom-bell",
  kind: "synth",
  url: "/synths/custom-bell.synth.json",
})
```

### 2. 五大算法引擎参数速查

所有引擎共享基础字段：`version?: 1`、`name?: string`、`gain?: number`、`polyphony?: number`（上限 32）、`pitchBendSemitones?: number`（默认 2）、`stereoSpread?: number`（`0..1`）。

| `engine` | 适用音色 | 核心特色参数 |
|---|---|---|
| `"pluck"` | 钢琴、吉他、古筝、琵琶、竖琴 | `pickPosition`、`damping`、`decay`、`brightness`、`excitationNoise`、`excitationSaw`、`unisonDetuneCents`（双弦微失谐）、`hammerSoftness`（软毡锤塑形）、`bodyResonanceHz`、`bodyResonanceMix`、`releaseSec` |
| `"subtractive"` | 小提琴、弦乐、Pad、模拟 Bass/Lead/Brass | `osc1Wave`/`osc2Wave`（`sine`/`triangle`/`saw`/`pulse`/`noise`）、`osc2Semitones`、`osc2DetuneCents`、`osc2Mix`、`pulseWidth`、`subMix`、`noiseMix`、`filterKind`（`lowpass`/`bandpass`/`highpass`）、`cutoffHz`、`resonance`、`filterEnvAmountHz`、`keyTrack`、`filterEnvelope`、`lfoRateHz`、`lfoPitchCents`、`lfoFilterHz`、`lfoDelaySec`（延迟起颤）、`bodyFormantHz`/`bodyFormantMix`（琴箱共振峰）、`envelope` |
| `"fm"` | DX 电钢、钟琴、风铃、FM 贝斯 | `algorithm`（`"stack"` / `"dual_pair"` / `"branch"` / `"parallel"`）、`feedback`、`modulationIndex`、`operators`（4 个算子，各含 `ratio`/`detuneCents`/`level`/`velocitySens`/`envelope`） |
| `"drum_kit"` | GM 电子鼓 / 原声混合鼓（键位 35–81） | `punch`（底鼓/军鼓冲击度）、`tone`（整体调音）、`decayScale`（衰减时长倍率）、`snareSnap`（军鼓响弦）、`hatBrightness`（踩镲亮度）、`metallicMix`（6 振子金属泛音比例） |
| `"chiptune"` | 8-bit / NES / SID 复古游戏音色 | `waveform`、`dutyCycle`、`pwmDepth`、`pwmRateHz`、`vibratoDepthCents`、`vibratoRateHz`、`arpeggioSemitones`（和弦自动琶音半音表）、`arpeggioRateHz`、`bitCrushSteps`、`envelope` |

> 所有算法引擎均支持实时 MIDI 控制器：`CC7`（音量）、`CC10`（声像）、`CC11`（表情）、`CC64`（延音踏板）、`CC71`（滤波器共振）、`CC74`（滤波器截止亮度）与 Pitch Bend。

### 3. 其它引擎自定义示例

```ts
// 自定义物理建模电钢/古筝（pluck）
await player.loadSoundFont({
  id: "my-synth/crystal-harp",
  kind: "synth",
  synthPatch: {
    version: 1,
    engine: "pluck",
    pickPosition: 0.38,
    damping: 0.25,
    decay: 0.9965,
    brightness: 0.72,
    unisonDetuneCents: 4,
    hammerSoftness: 0.2,
    bodyResonanceHz: 220,
    bodyResonanceMix: 0.25,
    releaseSec: 0.7,
  },
})

// 自定义 4-op FM 铃铛（fm）
await player.loadSoundFont({
  id: "my-synth/ice-bell",
  kind: "synth",
  synthPatch: {
    version: 1,
    engine: "fm",
    algorithm: "dual_pair",
    modulationIndex: 2.8,
    operators: [
      { ratio: 1, level: 1, envelope: { attackSec: 0.002, decaySec: 1.6, sustainLevel: 0, releaseSec: 0.9 } },
      { ratio: 3.5, level: 0.65, envelope: { attackSec: 0.001, decaySec: 0.5, sustainLevel: 0, releaseSec: 0.3 } },
      { ratio: 2, level: 0.55, envelope: { attackSec: 0.002, decaySec: 1.2, sustainLevel: 0, releaseSec: 0.7 } },
      { ratio: 7, level: 0.3, envelope: { attackSec: 0.001, decaySec: 0.12, sustainLevel: 0, releaseSec: 0.1 } },
    ],
  },
})

// 自定义鼓机参数（drum_kit）
await player.loadSoundFont({
  id: "my-synth/tight-club-kit",
  kind: "synth",
  synthPatch: {
    version: 1,
    engine: "drum_kit",
    punch: 1.35,
    tone: 1.05,
    decayScale: 0.75,
    snareSnap: 1.4,
    hatBrightness: 1.25,
    metallicMix: 1.1,
  },
})
```

---

## 硬件 / 虚拟 MIDI 收发与实时弹奏

```ts
// 1. 权限探查与按需授权：
//    - Tauri 原生自动返回 "native"（零弹窗）
//    - 纯 Web 默认采用 webMidiPermissionMode: "lazy"，开页不弹窗；在用户点击「连接键盘」时调 requestMidiAccess()
const perm = await player.getMidiPermissionState()
if (perm === "prompt") {
  await player.requestMidiAccess()
}

// 2. 统一快捷监听：Tauri 下音频先在 Rust 直通出声再异步镜像到 JS，JS 卡顿绝不拖慢音频
const offIn = player.onMidiIn((e) => {
  // e.kind: "noteon" | "noteoff" | "cc" | "program" | "pitchbend" ...
  // e.channel, e.note, e.velocity, e.portName
  console.log("MIDI IN", e.portName, e.kind, e.note, e.velocity)
})
const offOut = player.onMidiOut((e) => {
  // 监听引擎播放输出（瀑布流 / 目标琴键亮灯 / 外接灯光）
  console.log("MIDI OUT", e.kind, e.note, e.sampleOffset)
})

// 3. 双向虚拟 MIDI 口（macOS / Linux / iOS 走 CoreMIDI/ALSA；Windows 走内置纯 Rust WinMM 用户态驱动，免装 loopMIDI）
if (player.getCapabilities().midi.canCreateVirtualPorts) {
  // 场景 A：监听外部 DAW（如 Cubase）发来的 MIDI 并用本地 SoundFont / 内置合成器出声
  await player.createVirtualMidiInput({
    name: "museason",
    shouldRouteToAudio: true,
    shouldForwardToMidiOut: false, // 设为 true 可在 Rust 层零延迟 MIDI Thru 转发到 MIDI OUT
  })
  // 场景 B：作为 MIDI 发送端，把谱面播放或实时弹奏直接发给 Cubase / 硬件电钢
  await player.createVirtualMidiOutput({ name: "museason" })
  await player.setLocalAudioMuted(true) // 仅静音本地合成防止与 Cubase 重音，时间线/光标/MIDI OUT 照常走
  await player.sendMidiOut({ status: 0x90, data1: 60, data2: 100 }) // 立即发送单条实时 MIDI OUT
} else {
  // 纯 Web 端：选择已有硬件或虚拟端口并可自定义显示名
  const inPorts = await player.listMidiInputPorts()
  if (inPorts[0]) {
    await player.selectMidiInputPort({
      portId: inPorts[0].id,
      displayName: "我的虚拟钢琴",
      shouldRouteToAudio: true,
    })
  }
}
```

### Tauri 2 Rust 宿主直调（`MidiStageExt`）与 Windows 零 `loopMIDI` 驱动

1. **宿主 Rust 与前端共享同一份引擎实例与音色注册表**（`tauri_plugin_midistage::MidiStageExt`）：
   ```rust
   use tauri_plugin_midistage::MidiStageExt;

   // 在 Tauri setup 或自定义 command 中直接调用，与前端 createPlayer() 共享同一份 SoundFont/Sampler 注册表
   app.midistage().ensure_started(None)?;
   app.midistage().with_stage(|stage| {
       stage.create_virtual_midi_input_full(Some("museason"), None, true, false, None)?;
       stage.create_virtual_midi_output(Some("museason"), None)?;
       Ok(())
   })?;
   ```
2. **Windows 免装 `loopMIDI`、零外置 DLL 双向虚拟 MIDI 驱动（`crates/midistage-winmm-drv`，MIT / Apache-2.0）**：
   - 纯 Rust Clean-Room 用户态 WinMM 驱动（无 `.sys` 内核驱动、免 EV 签名），构建期由 `build.rs` 自动编译并直接**内嵌进宿主 Rust 二进制**（无需额外分发散落 `.dll` 或独立安装 `.exe`）；
   - 应用内一键安装/卸载（前端 `await player.installWinmmDriver({ portName: "museason" })` / `uninstallWinmmDriver()`，或 Rust `app.midistage().install_winmm_driver(Some("museason"))`）：首次安装自动释放到 `%ProgramData%\MidiStage\midistage_winmm.dll` 并弹一次系统 UAC 注册到 `Drivers32`（`midi1..midi9`），注册后 Cubase / Ableton / Studio One 即可看到名为 `museason` 的双向 MIDI 端口，日常收发与改名（写 `HKCU`）均无需管理员权限；
   - 运行时可通过 `await player.getWinmmDriverStatus()` 检查 `isSupportedOs` / `hasEmbeddedDll` / `isRegistered`。

---

## 仓库模块

| 层级 | 路径 | 说明 |
|---|---|---|
| **L1 纯 Rust 核心** | [crates/midistage-core](./crates/midistage-core) | 零平台 I/O：`midly` SMF 解析、`PlaybackScore`、变拍号/变速（含线性 BPM 渐快渐慢）前缀和二分、`MidiStateChaser`、A-B 循环防粘键、移调免鼓轨、节拍器、SF2/SF3 分槽合成 + 纯 Sampler + 5 引擎算法合成核 + 24 套内置 0 KB 音色 ID |
| **L2 WebAssembly 壳** | [crates/midistage-wasm](./crates/midistage-wasm) | 单线程极简 `extern "C"` 裸 ABI（零 `wasm-bindgen`、零 `SharedArrayBuffer`） |
| **L2 Tauri 2 插件** | [crates/tauri-plugin-midistage](./crates/tauri-plugin-midistage) | 原生 `cpal` 音频（设备回退 + 防切换竞态）+ `midir` 硬件/虚拟 MIDI 双向收发直通 + `MidiStageExt` Rust 扩展 |
| **L2 Windows WinMM 虚拟驱动** | [crates/midistage-winmm-drv](./crates/midistage-winmm-drv) | 纯 Rust 用户态双向 WinMM DLL（`midistage_winmm.dll`）与安装 CLI（`midistage-winmm-setup`），免 `loopMIDI`、免内核签名 |
| **L3 TypeScript SDK** | [packages/midistage](./packages/midistage) | Subpath Exports（`.` / `./web` / `./tauri` / `./worklet` / `./wasm`）与 `SoundBankProvider` 协议 |
| **L4 离线 SF2/SF3 裁片 CLI** | [crates/midistage-sf2-split](./crates/midistage-sf2-split) | 纯 Rust RIFF/SF2.01 离线按 `(bank, program)` 裁片工具，支持 `--sf3` Ogg Vorbis 压缩与 `manifest.json` 生成 |
| **零依赖网页 Demo** | [examples/web-demo](./examples/web-demo) | 无构建器、无 COOP/COEP 响应头，执行 `pnpm run build && pnpm run demo` 即可浏览器实听 |

## 快速命令

```bash
# 编译 WASM + TypeScript SDK（含纯打包硬校验）
pnpm run build

# 编译 Windows 免 loopMIDI 用户态 WinMM 驱动 DLL + 注册 CLI
cargo build --release -p midistage-winmm-drv

# 启动零 COOP/COEP 本地浏览器试听页（http://127.0.0.1:4173）
pnpm run demo

# 离线裁剪 SoundFont（生成单乐器微型 .sf3 切片 + manifest.json）
cargo run -p midistage-sf2-split -- path/to/bank.sf2 --out dev_temp/sf2-slices --sf3
```

详细设计规范见 [spec/README.md](./spec/README.md)：
- [架构、分层与纯打包规范](./spec/architecture-and-packaging.md)
- [技术选型与决策记录](./spec/tech-selection.md)
