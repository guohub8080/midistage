import { defineConfig } from "tsup"

export default defineConfig({
  entry: {
    worklet: "src/worklet/processor.ts",
  },
  format: ["esm"],
  dts: true,
  minify: true,
  sourcemap: false,
  clean: false,
  splitting: false,
  treeshake: true,
  noExternal: [/.*/],
})
