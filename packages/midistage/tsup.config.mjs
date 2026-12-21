import { defineConfig } from "tsup"

export default defineConfig([
  {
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
  },
  {
    entry: {
      worklet: "src/worklet/processor.ts",
    },
    format: ["esm"],
    dts: true,
    sourcemap: false,
    clean: false,
    splitting: false,
    treeshake: true,
    noExternal: [/.*/],
  },
])
