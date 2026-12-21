# AGENTS.md

本文件是 `midistage` 全部 AI 协作者（Planner / Worker / Reviewer）的共同宪法：只写必须遵守的硬约束与权威导航，保持精简（上限见 `exdevai.toml` 的 `[agents]`：根 ≤180 行 / ≤16384 LF 字节，子目录 ≤100 行 / ≤8192 字节）。

## 1. 权威文档与分工边界

- `AGENTS.md`（本文件）：AI 行为红线、协作流程、工程机械约束与本仓排障提示（Planner / 人类维护，Worker **只读**）。
- `spec/README.md`：唯一权威技术规格总纲（北极星定位、四层边界、核心不变量、验收红线；Worker **只读**）。
- `spec/architecture-and-packaging.md`：分层目录骨架、能力级 Fallback、SoundFont 裁剪分层与纯打包契约。
- `spec/tech-selection.md`：已核验依赖与许可证清单、排除方案，以及 **§4 实现前待拍板的 3 个决定**（开工写代码前需确认）。
- `exdevai.toml` / `eslint.config.js`：机械守卫规则、ESLint 约束与 `verify` 门禁的唯一配置源。
- `handoffs/`：多 AI 工单区（规则见 `handoffs/README.md`，模板见 `handoffs/TEMPLATE.md`）。

## 2. 核心红线（任何 AI、任何情况下都不得违反）

- **严禁 `git push`** 及任何向远端推送的操作；本仓已激活 `.githooks`（人类推送用 `EXDEVAI_ALLOW_PUSH=1 git push`）。
- **严禁写系统临时目录**：探针、缓存、日志、调试样本与临时 worktree 一律放仓库内已忽略的 `dev_temp/`，严禁硬编码或写入 `/tmp/`、`/private/tmp/`、`$TMPDIR`（单测临时目录仅用测试框架自带机制）。
- **先读工单、不越界改写与提交**：Worker 只修改当前工单 `writable_paths` 之内的文件；只显式 `git add <职责路径>`，严禁 `git add -A` / `git add .`；在隔离分支/worktree 开发，不直接改动主干。
- **严禁假交卷与留烂尾占位**：禁止提交 `todo!()`、`unimplemented!()`、`throw new Error("TODO")` 等占位实现；`READY_FOR_REVIEW` 必须勾完 ORDER 清单并填妥真实 Git commit 与 `PASS` 验收矩阵。
- **严禁提交二进制与 CRLF 漂移**：遵守 `.gitattributes`（`eol=lf`）与 `no-tracked-bin`，禁止跟踪任何编译产物或 `.sf2` 资产。

## 3. 架构与产品绝对边界（与 `spec/` 同步）

- **定位与非目标**：框架无关的双端同源（Rust 原生 + WASM）MIDI 播放引擎 SDK。**严禁**做成重型 DAW 编辑器（无钢琴卷帘/事务图/Undo 栈/录音/插件宿主）、**严禁**在 SDK 中引入前端框架依赖（React/Vue/Svelte 等）、**严禁**内置任何 `.sf2` 音色文件、**严禁**侵入谱面排版与乐理记号展开。
- **四层单向依赖（严禁反向依赖）**：
  - L1 `crates/midistage-core`：纯 Rust 播放与合成核（零平台 I/O，可独立原生/WASM 编译）。
  - L2 `crates/midistage-wasm`（单线程 WASM AudioWorklet 壳）与 `crates/tauri-plugin-midistage`（Tauri 2 原生插件：`cpal` + `midir`）。
  - L3 `packages/midistage`：框架无关 TS SDK（Subpath Exports：`.` / `./web` / `./tauri` / `./worklet`）。
  - L4 `SoundBankProvider` 接口与 `crates/midistage-sf2-split`（后期离线 SF2 裁片 CLI）。
- **纯打包与跨端红线**：
  - `midistage/web` 及其传递依赖**100% 零 `@tauri-apps/*` 导入**（`@tauri-apps/api` 仅作 optional peer）；
  - WASM 音频线程**禁用 `SharedArrayBuffer`**（仅单线程 `AudioWorklet` + `MessagePort`，免 `COOP`/`COEP` 响应头）；
  - 移动端（iOS / Android）原生构建必须**同进程静态链接**，严禁子进程 / Tauri sidecar。
- **能力 Fallback 与可观测性**：协商层位于**运行于浏览器 / Tauri WebView 的统一 TS SDK**（非 Rust 调浏览器），按 `Tauri IPC (Rust)` → `WebView/Browser` → `安全兜底` 逐级试探：Audio（`tauri-native` 内部先独占→共享设备回退，再降级 `web-wasm-worklet` → `silent-clock`）与硬件 MIDI（`tauri-native` → `web-midi` → `none`）独立协商；Tauri 探测用 `has(window, "__TAURI_INTERNALS__")`（禁 `in`），并通过诊断接口暴露命中后端与失败原因，绝不静默吞错。
- **双生态分发（npm / GitHub + Rust Cargo）**：JS/TS 端（`packages/midistage`）支持 npm（含本地 Verdaccio）与 GitHub 预构建安装（消费方免装 Rust 工具链，主干不提交编译产物）；Rust 端根 Cargo Workspace 支持 crates.io 与 GitHub `git` 依赖直接引用 `midistage-core` / `tauri-plugin-midistage`。
- **许可证合规**：核心依赖限定宽松协议（Unlicense / MIT / Apache-2.0），严禁引入任何 AGPL / GPL 源码（如 `openDAW`、Tracktion/JUCE）。

## 4. 协作协议与 `exdevai` 机械门禁

- **角色与状态流转**：Planner 维护工单 `ORDER`、`AGENTS.md`、`spec/`；Worker 在 `writable_paths` 内施工并填 `RECEIPT`。状态：`DRAFT → OPEN → IN_PROGRESS → PARTIAL_VERIFIED / READY_FOR_REVIEW / BLOCKED → CLOSED`。
- **阻塞即停**：发现 `spec/` 内部矛盾或需改写白名单外文件时，立即停手置 `status: BLOCKED` 并在 `RECEIPT` 说明等裁决；并行 Worker 必须在 `dev_temp/worktrees/` 独立分支施工。

| 时机 | 命令 | 作用 |
|---|---|---|
| 看单 / 派发 | `exdevai handoff status` / `handoff next` | 查看活跃工单、依赖就绪度与最大无冲突并行集 |
| 认领隔离 | `exdevai handoff claim <id> --worktree --commit` | 校验依赖后创建 worktree、置 `IN_PROGRESS` 并硬绑定工单 |
| 改动自检 | `exdevai scope` | 校验改动集合全部落在当前工单 `writable_paths` 内 |
| 提交前 | `exdevai check` | 工单格式、验收矩阵、写锁不相交、本文件尺寸、`dev_temp` 与内置规则 |
| 交付门禁 | `exdevai verify <docs\|rust\|ts\|pack>` | 执行对应门禁（临时单命令用 `exdevai verify <target> -- <cmd...>`） |
| 巡检 / 结单 | `exdevai handoff doctor` / `handoff close <id> --unlock-dependents` | 体检僵死与未实现占位；归档并解锁下游工单 |

退出码：`0` 通过；`1` 违规或门禁失败；`2` 用法/配置错误或 `agent-guard` 拦截。

## 5. 语言与工程硬约束（`exdevai.toml` + `eslint.config.js`）

### 5.1 Rust（L1 / L2 / L4）

- **错误与路径**：非测试代码严禁 `.unwrap()`（`rust-no-unwrap`）；宿主文件路径统一用 `Path::new(...).join(...)` / `PathBuf`（`rust-path-stdlib`）。
- **实时音频纪律**：`cpal` 音频回调与 `AudioWorklet::process` 严禁锁竞争、阻塞 I/O 与每块堆分配；音色采样保持紧凑 `i16`，避免 JS / Worklet / WASM 三处冗余完整副本；单乐器 `.sf2` 槽位热插拔不得打断其他发声声部。
- **播放数学不变量**：变拍号/变速 `tick ↔ seconds` 用分段前缀和 + 二分查找（禁浮点累加漂移）；A-B 循环/停止/Seek/Mute 必须防粘键；Seek 必须执行 MIDI State Chasing；实时移调必须豁免 Channel 10（index 9）鼓轨；无 `.sf2` 时 0 KB 兜底波形必须立即出声。
- **编译与多 worktree**：门禁走 `exdevai verify rust`（`cargo clippy --all-targets -- -D warnings` + `cargo test`）；**切勿**让多个不同分支的 worktree 共用同一个 `CARGO_TARGET_DIR`，跨 worktree 依赖缓存统一走 `sccache`。

### 5.2 TypeScript 与 npm 发包（L3 `packages/midistage`）

- **工具库与导入**：严禁 `lodash` / `lodash-es` / `underscore`；严禁从根 `'es-toolkit'` 导入——类型谓词（`isNil`/`isNotNil`/`isString` 等）从 `es-toolkit/predicate` 导入，`defaultTo`/`has` 等从 `es-toolkit/compat` 导入。
- **语法与命名禁令**（`exdevai check` + `eslint.config.js` 强校验）：
  - 禁 `typeof` 判断类型（用 `isXxx`）；禁 `??` / `??=` 与用 `||` 做赋值兜底（用 `defaultTo`）；
  - 禁与 `null` / `undefined` 做 `==`/`===`/`!=`/`!==` 比较，禁 `!isNil(x)`（用 `isNil` / `isNotNil`）；
  - 主动赋空值写 `void 0`（禁 `= undefined`）；检查自身属性用 `has`（禁 `in`）；
  - 布尔变量/参数/属性必须带 `is`/`has`/`can`/`should` 前缀；超过 1 个参数的函数改用对象参数（`max-params: 1`，类型守卫/断言函数除外）；宿主路径用 `path.join`/`path.resolve`（`ts-path-stdlib`）。
- **npm 发包与本地多仓联调**（`--preset ts-pkg` / `ts-pkg-verdaccio`）：
  - 严禁在 `package.json` 写死 `publishConfig.registry`、严禁提交含凭据或私有/本地源地址的 `.npmrc`、严禁提交 `link:` 跨仓依赖；
  - 本地联调走 Verdaccio（`http://localhost:4873`，凭据与路由只放 `~/.npmrc`）；在 `dev_temp/` 做安装冒烟时须建独立 `pnpm-workspace.yaml`（`packages: ["."]`）；
  - 门禁走 `exdevai verify ts`（`eslint` + `tsc --noEmit`）与 `exdevai verify pack`（`npm pack --dry-run`）。

## 6. 排障环境与个人踩坑库

- **个人踩坑库（knowledgebase）**：遇到陌生报错先查 `exdevai knowledgebase index` / `search <关键词>` / `show <id>`；跨项目通用的新坑用 `exdevai knowledgebase add` 投递到 `inbox/`（AI 严禁执行 `publish`）；仅属本仓的局部坑记录在本节下方。
- **Windows 工具链**：若默认 Rust toolchain 为 `gnu` 且缺 `gcc`，在本仓执行 `rustup override set stable-x86_64-pc-windows-msvc`。
- **Rust `sccache` 探针**：`exdevai.toml` 已启用 `rust-sccache-probe`（CI 自动跳过），本地需安装 `sccache` 并在 `~/.cargo/config.toml` 配置 `rustc-wrapper = "sccache"`，否则 `exdevai check` 会拦截。
