import fs from "node:fs"
import path from "node:path"
import { fileURLToPath } from "node:url"

const scriptDir = path.dirname(fileURLToPath(import.meta.url))
const repoRoot = path.resolve(scriptDir, "..")
const pkgDir = path.join(repoRoot, "packages", "midistage")
const distDir = path.join(pkgDir, "dist")

const rawTarget = process.argv[2] ? process.argv[2] : path.join("dev_temp", "dist-release")
const outDir = path.isAbsolute(rawTarget) ? rawTarget : path.resolve(repoRoot, rawTarget)

if (!fs.existsSync(path.join(distDir, "web.js"))) {
  throw new Error("packages/midistage/dist/web.js missing; run `pnpm run build` first")
}
if (!fs.existsSync(path.join(distDir, "wasm", "midistage_wasm.wasm"))) {
  throw new Error("packages/midistage/dist/wasm/midistage_wasm.wasm missing; run `pnpm run build` first")
}

fs.rmSync(outDir, { recursive: true, force: true })
fs.mkdirSync(outDir, { recursive: true })

// Copy prebuilt dist/, README.md, and licenses into the root of the prebuilt GitHub install snapshot.
fs.cpSync(distDir, path.join(outDir, "dist"), { recursive: true })
for (const fileName of ["README.md"]) {
  fs.copyFileSync(path.join(pkgDir, fileName), path.join(outDir, fileName))
}
for (const licenseFile of ["LICENSE-MIT", "LICENSE-APACHE"]) {
  const src = path.join(repoRoot, licenseFile)
  if (fs.existsSync(src)) {
    fs.copyFileSync(src, path.join(outDir, licenseFile))
  }
}

// Strip build/prepack scripts from the prebuilt snapshot package.json so consumers never need Rust or tsup.
const rawPkg = JSON.parse(fs.readFileSync(path.join(pkgDir, "package.json"), "utf8"))
const snapshotPkg = {
  ...rawPkg,
  scripts: {},
  files: ["dist", "README.md", "LICENSE-MIT", "LICENSE-APACHE"],
}
fs.writeFileSync(
  path.join(outDir, "package.json"),
  `${JSON.stringify(snapshotPkg, void 0, 2)}\n`,
  "utf8",
)

console.log(`[prepare-dist-release] Staged prebuilt GitHub-installable package at ${outDir}`)
