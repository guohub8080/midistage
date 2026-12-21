import fs from "node:fs"
import path from "node:path"
import { fileURLToPath } from "node:url"
import { defineConfig } from "tsup"

const pkgRoot = path.dirname(fileURLToPath(import.meta.url))
const workletDistPath = path.join(pkgRoot, "dist", "worklet.js")
const inlineWorkletCode = fs.existsSync(workletDistPath)
  ? fs.readFileSync(workletDistPath, "utf8")
  : ""

export default defineConfig({
  entry: {
    index: "src/index.ts",
    web: "src/web/index.ts",
    tauri: "src/tauri/index.ts",
  },
  format: ["esm"],
  dts: true,
  sourcemap: true,
  clean: false,
  splitting: false,
  treeshake: true,
  external: ["@tauri-apps/api", "@tauri-apps/api/core"],
  define: {
    __MIDISTAGE_INLINE_WORKLET_CODE__: JSON.stringify(inlineWorkletCode),
  },
})
