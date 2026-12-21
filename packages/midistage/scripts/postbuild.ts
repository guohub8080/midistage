import fs from "node:fs"
import path from "node:path"
import { fileURLToPath } from "node:url"

const currentDir = path.dirname(fileURLToPath(import.meta.url))
const pkgRoot = path.resolve(currentDir, "..")
const repoRoot = path.resolve(pkgRoot, "..", "..")
const distDir = path.join(pkgRoot, "dist")
const wasmDestDir = path.join(distDir, "wasm")
const wasmSrcPath = path.join(
  repoRoot,
  "target",
  "wasm32-unknown-unknown",
  "wasm-release",
  "midistage_wasm.wasm",
)
const wasmDestPath = path.join(wasmDestDir, "midistage_wasm.wasm")

// 1. Copy compiled WASM binary into dist/wasm/ when built.
if (fs.existsSync(wasmSrcPath)) {
  // eslint-disable-next-line @typescript-eslint/naming-convention -- Node.js fs.mkdirSync option name is fixed by stdlib
  fs.mkdirSync(wasmDestDir, { recursive: true })
  fs.copyFileSync(wasmSrcPath, wasmDestPath)
  const sizeKb = (fs.statSync(wasmDestPath).size / 1024).toFixed(1)
  console.log(`[midistage postbuild] Copied midistage_wasm.wasm (${sizeKb} KB)`)
} else {
  console.warn(
    `[midistage postbuild] WASM artifact not found at ${wasmSrcPath}; run "pnpm run build:wasm" to bundle .wasm`,
  )
}

// 2. Enforce Pure Packaging contract across all bundles (zero @tauri-apps imports & zero SharedArrayBuffer).
const indexBundlePath = path.join(distDir, "index.js")
const webBundlePath = path.join(distDir, "web.js")
const tauriBundlePath = path.join(distDir, "tauri.js")
const workletBundlePath = path.join(distDir, "worklet.js")

for (const bundlePath of [indexBundlePath, webBundlePath, tauriBundlePath, workletBundlePath]) {
  if (!fs.existsSync(bundlePath)) {
    throw new Error(`missing expected bundle output: ${bundlePath}`)
  }
  const source = fs.readFileSync(bundlePath, "utf8")
  if (source.includes("@tauri-apps")) {
    throw new Error(`PURE PACKAGING VIOLATION: ${bundlePath} imports @tauri-apps`)
  }
  if (source.includes("SharedArrayBuffer")) {
    throw new Error(`PURE PACKAGING VIOLATION: ${bundlePath} references SharedArrayBuffer`)
  }
}

// 3. Enforce ExPubBook static WASM URL compatibility on dist/web.js
//    (expub-suitekit buildStandalone rewrites `new URL("./wasm/midistage_wasm.wasm", import.meta.url)`).
const webSource = fs.readFileSync(webBundlePath, "utf8")
const hasDoubleQuotedWasm = webSource.includes(
  'new URL("./wasm/midistage_wasm.wasm", import.meta.url)',
)
const hasSingleQuotedWasm = webSource.includes(
  "new URL('./wasm/midistage_wasm.wasm', import.meta.url)",
)
if (!hasDoubleQuotedWasm && !hasSingleQuotedWasm) {
  throw new Error(
    "EXPUB-BOOK COMPAT VIOLATION: dist/web.js must preserve static `new URL(\"./wasm/midistage_wasm.wasm\", import.meta.url)`",
  )
}

console.log(
  "[midistage postbuild] Pure Packaging & ExPubBook checks passed (zero @tauri-apps, zero SAB, inline worklet + static WASM URL)",
)
