import fs from "node:fs"
import http from "node:http"
import path from "node:path"
import { fileURLToPath } from "node:url"

const demoDir = path.dirname(fileURLToPath(import.meta.url))
const repoRoot = path.resolve(demoDir, "..", "..")
const distDir = path.join(repoRoot, "packages", "midistage", "dist")
const esToolkitDir = path.join(
  repoRoot,
  "packages",
  "midistage",
  "node_modules",
  "es-toolkit",
  "dist",
)

const MIME_BY_EXT = {
  ".html": "text/html; charset=utf-8",
  ".js": "application/javascript; charset=utf-8",
  ".mjs": "application/javascript; charset=utf-8",
  ".wasm": "application/wasm",
  ".json": "application/json; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".map": "application/json; charset=utf-8",
}

function safeResolve(baseDir, relUrlPath) {
  const normalized = path.normalize(relUrlPath).replace(/^(\.\.(\/|\\|$))+/, "")
  const resolved = path.resolve(baseDir, normalized)
  if (!resolved.startsWith(baseDir)) {
    return void 0
  }
  return resolved
}

function resolveRequestFile(urlPath) {
  if (urlPath === "/" || urlPath === "/index.html") {
    return path.join(demoDir, "index.html")
  }
  if (urlPath.startsWith("/dist/")) {
    return safeResolve(distDir, urlPath.slice("/dist/".length))
  }
  if (urlPath.startsWith("/vendor/es-toolkit/")) {
    return safeResolve(esToolkitDir, urlPath.slice("/vendor/es-toolkit/".length))
  }
  return safeResolve(demoDir, urlPath.slice(1))
}

const port = Number(process.env.PORT ? process.env.PORT : 4173)

const server = http.createServer((req, res) => {
  const rawUrl = req.url ? req.url : "/"
  const pathname = new URL(rawUrl, "http://127.0.0.1").pathname
  const filePath = resolveRequestFile(pathname)

  if (!filePath || !fs.existsSync(filePath) || fs.statSync(filePath).isDirectory()) {
    res.writeHead(404, { "Content-Type": "text/plain; charset=utf-8" })
    res.end(`Not found: ${pathname}`)
    return
  }

  const ext = path.extname(filePath).toLowerCase()
  const mime = MIME_BY_EXT[ext] ? MIME_BY_EXT[ext] : "application/octet-stream"

  // Intentionally NO COOP / COEP headers to prove zero SharedArrayBuffer deployment.
  res.writeHead(200, {
    "Content-Type": mime,
    "Cache-Control": "no-store",
  })
  fs.createReadStream(filePath).pipe(res)
})

server.listen(port, "127.0.0.1", () => {
  console.log(`[midistage demo] Serving http://127.0.0.1:${port} (NO COOP/COEP headers)`)
  console.log(`[midistage demo] Ensure "pnpm run build" has run so /dist/wasm/midistage_wasm.wasm exists.`)
})
