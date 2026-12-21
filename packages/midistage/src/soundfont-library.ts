import { defaultTo, has, isArray } from "es-toolkit/compat"
import { isFunction, isNil, isNotNil, isString } from "es-toolkit/predicate"

import { toErrorMessage } from "./runtime.js"
import { computeSha256Hex } from "./sha256.js"
import { createDefaultSoundBankCache } from "./soundbank-cache.js"
import type { SoundBankCache } from "./soundbank-cache.js"
import type {
  LayeredSoundAssetManifestInput,
  NativeManifestResolver,
  SoundAssetManifest,
  SoundAssetManifestAttempt,
  SoundAssetManifestEntry,
  SoundAssetManifestLoadInput,
  SoundAssetOfflineEntryStatus,
  SoundAssetOfflineReport,
  SoundAssetPreloadItemResult,
  SoundAssetPreloadItemStatus,
  SoundAssetPreloadOptions,
  SoundAssetPreloadReport,
  SoundFontSource,
} from "./types.js"

export type AssetUrlResolver = (input: string | URL) => string

export interface SoundFontLibraryOptions {
  sources?: readonly SoundFontSource[]
  cache?: SoundBankCache
  isCacheEnabled?: boolean
  fetcher?: typeof fetch
  /**
   * Optional asset URL resolver (e.g. `resolveExPubBookAssetUrl` from `@guohub8080/expub-suitekit/book`)
   * so relative paths inside standalone / remote books resolve cleanly without hardcoding book baseUrl.
   */
  resolveAssetUrl?: AssetUrlResolver
  /**
   * Optional native manifest resolver injected by `midistage/tauri` so `tauriLocal` bundles resolve
   * cross-platform in Rust (`tauri::path::BaseDirectory` + `std::path`) with zero `@tauri-apps/*`
   * dependency in `midistage/web`.
   */
  resolveNativeManifest?: NativeManifestResolver
  /**
   * Verify SHA-256 digest on every `resolveBytes()` call when a source declares `sha256` (default `false`;
   * `preload()` independently verifies SHA-256 by default via `shouldVerifySha256: true`).
   */
  shouldVerifySha256?: boolean
}

export interface SoundFontLibraryStats {
  registeredCount: number
  cacheHits: number
  networkFetches: number
  customLoads: number
}

export interface ResolveBytesWithProgressOptions {
  source: SoundFontSource
  shouldVerifySha256?: boolean
  signal?: AbortSignal
  onChunk?: (info: { loadedBytes: number; totalBytes: number }) => void
}

export interface ResolvedBytesResult {
  bytes: Uint8Array
  isFromCache: boolean
  sha256?: string
}

const DEFAULT_PRELOAD_CONCURRENCY = 3
const RELATIVE_URL_DUMMY_ORIGIN = "https://midistage.invalid/"

function isVolatileUrl(rawUrl: string): boolean {
  const lower = rawUrl.trim().toLowerCase()
  return lower.startsWith("blob:") || lower.startsWith("data:")
}

function isAbsoluteUrl(rawUrl: string): boolean {
  const lower = rawUrl.trim().toLowerCase()
  return (
    lower.startsWith("http://") ||
    lower.startsWith("https://") ||
    lower.startsWith("blob:") ||
    lower.startsWith("data:")
  )
}

function resolveManifestEntryUrl(args: {
  rawPath: string
  baseUrl?: string
}): string {
  const trimmed = args.rawPath.trim()
  if (trimmed.length === 0 || isAbsoluteUrl(trimmed) || trimmed.startsWith("/")) {
    return trimmed
  }
  const base = isString(args.baseUrl) ? args.baseUrl.trim() : ""
  if (base.length === 0) {
    return trimmed
  }
  if (isAbsoluteUrl(base)) {
    return new URL(trimmed, base).toString()
  }
  const resolvedDummy = new URL(trimmed, new URL(base, RELATIVE_URL_DUMMY_ORIGIN))
  const relPath = resolvedDummy.pathname.replace(/^\/+/, "")
  const withQuery = `${relPath}${resolvedDummy.search}${resolvedDummy.hash}`
  if (base.startsWith("/")) {
    return `/${withQuery}`
  }
  if (base.startsWith("./")) {
    return `./${withQuery}`
  }
  return withQuery
}

function isLayeredManifestInput(
  input: SoundAssetManifestLoadInput,
): input is LayeredSoundAssetManifestInput {
  if (isString(input) || input instanceof URL) {
    return false
  }
  return (
    has(input, "tauriLocal") ||
    has(input, "localManifestUrl") ||
    has(input, "webLocalManifestUrl") ||
    has(input, "localManifest") ||
    has(input, "fallbackManifestUrls")
  )
}

function appendUniqueUrls(args: {
  primary?: string
  existing?: readonly (string | URL)[]
  additions: readonly string[]
}): string[] | undefined {
  const seen = new Set<string>()
  if (isString(args.primary) && args.primary.length > 0) {
    seen.add(args.primary)
  }
  const out: string[] = []
  for (const item of defaultTo(args.existing, [])) {
    const str = item instanceof URL ? item.toString() : item
    if (str.length > 0 && !seen.has(str)) {
      seen.add(str)
      out.push(str)
    }
  }
  for (const item of args.additions) {
    if (item.length > 0 && !seen.has(item)) {
      seen.add(item)
      out.push(item)
    }
  }
  return out.length > 0 ? out : void 0
}

function parseManifestObject(raw: unknown): SoundAssetManifest {
  if (isNil(raw) || !has(raw, "entries")) {
    throw new Error("invalid SoundAssetManifest: missing entries array")
  }
  const candidate = raw as Partial<SoundAssetManifest>
  if (candidate.version !== 1) {
    throw new Error(`unsupported SoundAssetManifest version: ${String(candidate.version)}`)
  }
  if (!isArray(candidate.entries)) {
    throw new Error("invalid SoundAssetManifest: entries must be an array")
  }
  return candidate as SoundAssetManifest
}

function entryToSource(args: {
  entry: SoundAssetManifestEntry
  baseUrl?: string
  fallbackBaseUrls?: readonly string[]
  isBundledLocal?: boolean
}): SoundFontSource {
  const { entry } = args
  const id = entry.id.trim()
  if (id.length === 0) {
    throw new Error("SoundAssetManifestEntry.id must not be empty")
  }
  const rawLoc = isString(entry.url) && entry.url.trim().length > 0
    ? entry.url
    : isString(entry.file) && entry.file.trim().length > 0
      ? entry.file
      : void 0

  const resolvedUrl = isNotNil(rawLoc)
    ? resolveManifestEntryUrl({ rawPath: rawLoc, baseUrl: args.baseUrl })
    : void 0

  const derivedFallbacks: string[] = []
  if (isNotNil(rawLoc) && isNotNil(args.fallbackBaseUrls)) {
    for (const mirrorBase of args.fallbackBaseUrls) {
      const candidate = resolveManifestEntryUrl({ rawPath: rawLoc, baseUrl: mirrorBase })
      if (candidate.length > 0 && candidate !== resolvedUrl) {
        derivedFallbacks.push(candidate)
      }
    }
  }

  return {
    id,
    kind: entry.kind,
    url: resolvedUrl,
    fallbackUrls: derivedFallbacks.length > 0 ? derivedFallbacks : void 0,
    isBundledLocal: args.isBundledLocal,
    sha256: entry.sha256,
    sizeBytes: entry.sizeBytes,
    label: entry.label,
    isRequired: entry.isRequired,
    shouldPersistCache: entry.shouldPersistCache,
    sampleConfig: entry.sampleConfig,
    sampleFormat: entry.sampleFormat,
    shouldReplace: entry.shouldReplace,
    synthPatch: entry.synthPatch,
  }
}

async function readResponseBytes(args: {
  response: Response
  fallbackTotalBytes: number
  signal?: AbortSignal
  onChunk?: (info: { loadedBytes: number; totalBytes: number }) => void
}): Promise<Uint8Array> {
  const { response, signal, onChunk } = args
  const contentLengthHeader = response.headers.get("content-length")
  const parsedHeaderLen = isNotNil(contentLengthHeader) ? Number.parseInt(contentLengthHeader, 10) : 0
  const headerTotal = Number.isFinite(parsedHeaderLen) && parsedHeaderLen > 0 ? parsedHeaderLen : 0
  const knownTotal = headerTotal > 0 ? headerTotal : args.fallbackTotalBytes

  if (isNil(onChunk) || isNil(response.body) || !isFunction(response.body.getReader)) {
    const buf = new Uint8Array(await response.arrayBuffer())
    if (isFunction(onChunk)) {
      onChunk({ loadedBytes: buf.byteLength, totalBytes: Math.max(knownTotal, buf.byteLength) })
    }
    return buf
  }

  const reader = response.body.getReader()
  const chunks: Uint8Array[] = []
  let loadedBytes = 0

  try {
    for (;;) {
      if (signal?.aborted === true) {
        await reader.cancel().catch(() => void 0)
        throw new Error("SoundFont download aborted")
      }
      const next = await reader.read()
      if (next.done) {
        break
      }
      if (isNotNil(next.value) && next.value.byteLength > 0) {
        chunks.push(next.value)
        loadedBytes += next.value.byteLength
        onChunk({
          loadedBytes,
          totalBytes: Math.max(knownTotal, loadedBytes),
        })
      }
    }
  } finally {
    reader.releaseLock()
  }

  const merged = new Uint8Array(loadedBytes)
  let offset = 0
  for (const chunk of chunks) {
    merged.set(chunk, offset)
    offset += chunk.byteLength
  }
  return merged
}

/**
 * Framework-agnostic, zero-global-singleton registry of named SoundFont (`.sf2`) & Sampler sources.
 * Supports declarative `SoundAssetManifest` loading, concurrent preloading with byte-level progress,
 * SHA-256 integrity verification, offline readiness inspection, and ExPubBook `resolveAssetUrl` /
 * encrypted `blob:` cache safety.
 */
export class SoundFontLibrary {
  readonly #sources = new Map<string, SoundFontSource>()
  readonly #cache: SoundBankCache | undefined
  readonly #fetcher: typeof fetch | undefined
  readonly #resolveAssetUrl: AssetUrlResolver | undefined
  #resolveNativeManifest: NativeManifestResolver | undefined
  readonly #shouldVerifySha256: boolean
  readonly #inflight = new Map<string, Promise<ResolvedBytesResult>>()
  #cacheHits = 0
  #networkFetches = 0
  #customLoads = 0

  constructor(options?: SoundFontLibraryOptions) {
    const isCacheEnabled = defaultTo(options?.isCacheEnabled, true)
    this.#cache = isCacheEnabled
      ? defaultTo(options?.cache, createDefaultSoundBankCache())
      : void 0
    this.#fetcher = options?.fetcher
    this.#resolveAssetUrl = options?.resolveAssetUrl
    this.#resolveNativeManifest = options?.resolveNativeManifest
    this.#shouldVerifySha256 = defaultTo(options?.shouldVerifySha256, false)

    if (isNotNil(options?.sources)) {
      this.register(options.sources)
    }
  }

  /**
   * Attaches a native manifest resolver (used internally by `createTauriPlayer` so shared
   * libraries created before `createPlayer()` seamlessly use Rust `BaseDirectory` resolution).
   */
  setNativeManifestResolver(resolver?: NativeManifestResolver): void {
    this.#resolveNativeManifest = resolver
  }

  register(input: SoundFontSource | readonly SoundFontSource[]): void {
    const list = isArray(input) ? input : [input]
    for (const source of list) {
      const id = source.id.trim()
      if (id.length === 0) {
        throw new Error("SoundFontSource.id must not be empty")
      }
      this.#sources.set(id, { ...source, id })
    }
  }

  /**
   * Registers all entries from a declarative `SoundAssetManifest` (v1) into this library
   * without triggering any immediate downloads.
   */
  registerManifest(
    input:
      | SoundAssetManifest
      | {
          manifest: SoundAssetManifest
          baseUrl?: string
          fallbackBaseUrls?: readonly string[]
          isBundledLocal?: boolean
        },
  ): SoundFontSource[] {
    const manifest = has(input, "manifest")
      ? parseManifestObject((input as { manifest: SoundAssetManifest }).manifest)
      : parseManifestObject(input)
    const overrideBase = has(input, "baseUrl")
      ? (input as { baseUrl?: string }).baseUrl
      : void 0
    const fallbackBaseUrls = has(input, "fallbackBaseUrls")
      ? (input as { fallbackBaseUrls?: readonly string[] }).fallbackBaseUrls
      : void 0
    const isBundledLocal = has(input, "isBundledLocal")
      ? (input as { isBundledLocal?: boolean }).isBundledLocal
      : void 0
    const effectiveBase = defaultTo(manifest.baseUrl, overrideBase)

    const registered: SoundFontSource[] = []
    for (const entry of manifest.entries) {
      const source = entryToSource({
        entry,
        baseUrl: effectiveBase,
        fallbackBaseUrls,
        isBundledLocal,
      })
      this.register(source)
      registered.push(source)
    }
    return registered
  }

  /**
   * Fetches (if URL/path) and registers a `SoundAssetManifest` JSON document, or layers a
   * locally bundled offline manifest with ordered fallback CDN mirrors.
   * Relative manifest paths automatically flow through `resolveAssetUrl` (e.g. `resolveExPubBookAssetUrl`).
   */
  async loadManifest(input: SoundAssetManifestLoadInput): Promise<SoundFontSource[]> {
    if (isLayeredManifestInput(input)) {
      return this.#loadLayeredManifests(input)
    }
    if (!isString(input) && !(input instanceof URL)) {
      return this.registerManifest(input)
    }

    const fetched = await this.#fetchSingleManifest(input)
    return this.registerManifest({
      manifest: fetched.manifest,
      baseUrl: fetched.defaultBaseUrl,
    })
  }

  async #fetchSingleManifest(input: string | URL): Promise<{
    manifest: SoundAssetManifest
    defaultBaseUrl: string
    effectiveUrl: string
  }> {
    const rawUrl = input instanceof URL ? input.toString() : input
    const effectiveUrl = this.#resolveEffectiveUrl(rawUrl)
    const fetchImpl = defaultTo(this.#fetcher, globalThis.fetch)
    if (!isFunction(fetchImpl)) {
      throw new Error(`fetch is unavailable to load SoundAssetManifest: ${effectiveUrl}`)
    }

    const response = await fetchImpl(effectiveUrl)
    if (!response.ok) {
      throw new Error(`failed to fetch SoundAssetManifest (${response.status}): ${effectiveUrl}`)
    }
    const parsed = parseManifestObject(await response.json())
    // Preserve caller's relative path prefix when using resolveAssetUrl so entries also resolve cleanly.
    const defaultBaseUrl = isFunction(this.#resolveAssetUrl) && !isAbsoluteUrl(rawUrl)
      ? rawUrl
      : effectiveUrl
    return { manifest: parsed, defaultBaseUrl, effectiveUrl }
  }

  async #loadLayeredManifests(
    input: LayeredSoundAssetManifestInput,
  ): Promise<SoundFontSource[]> {
    const reportAttempt = (attempt: SoundAssetManifestAttempt): void => {
      if (isFunction(input.onManifestAttempt)) {
        input.onManifestAttempt(attempt)
      }
    }

    const localIds = new Set<string>()
    const mergedById = new Map<string, SoundFontSource>()
    let hasLocalLoaded = false
    let hasFallbackLoaded = false
    const errors: string[] = []

    const mergeLowerPrioritySource = (incoming: SoundFontSource): void => {
      if (localIds.has(incoming.id)) {
        const existingLocal = this.#sources.get(incoming.id)
        if (isNotNil(existingLocal)) {
          const primaryStr = isNotNil(existingLocal.url)
            ? existingLocal.url instanceof URL
              ? existingLocal.url.toString()
              : existingLocal.url
            : void 0
          const incomingUrlStr = isNotNil(incoming.url)
            ? incoming.url instanceof URL
              ? incoming.url.toString()
              : incoming.url
            : void 0
          const additions: string[] = []
          if (isNotNil(incomingUrlStr)) {
            additions.push(incomingUrlStr)
          }
          if (isNotNil(incoming.fallbackUrls)) {
            for (const fb of incoming.fallbackUrls) {
              additions.push(fb instanceof URL ? fb.toString() : fb)
            }
          }
          // If the higher-priority native entry only has `filePath` and no HTTP `url` yet,
          // promote incoming URL to `url` (so fallback if filePath fails works cleanly) and keep extras in `fallbackUrls`.
          const nextPrimary = isNotNil(primaryStr) ? primaryStr : incomingUrlStr
          const nextFallbacks = appendUniqueUrls({
            primary: nextPrimary,
            existing: existingLocal.fallbackUrls,
            additions,
          })
          const mergedLocal: SoundFontSource = {
            ...existingLocal,
            url: nextPrimary,
            fallbackUrls: nextFallbacks,
          }
          this.register(mergedLocal)
          mergedById.set(mergedLocal.id, mergedLocal)
        }
        return
      }
      this.register(incoming)
      mergedById.set(incoming.id, incoming)
    }

    // 1. Tauri 2 native offline bundle (ONLY when running on Tauri native runtime with resolver).
    //    In pure Web browsers, `tauriLocal` is skipped cleanly without touching any Tauri APIs.
    if (isNotNil(input.tauriLocal) && isFunction(this.#resolveNativeManifest)) {
      const baseDir = defaultTo(input.tauriLocal.baseDir, "resource")
      const labelUrl = `tauri://${baseDir}/${input.tauriLocal.manifestPath}`
      try {
        const nativeResolved = await this.#resolveNativeManifest({
          baseDir,
          manifestPath: input.tauriLocal.manifestPath,
        })
        const parsed = parseManifestObject(nativeResolved.manifest)
        const resolvedFiles = nativeResolved.resolvedFiles
        let nativeCount = 0
        for (const entry of parsed.entries) {
          const id = entry.id.trim()
          if (id.length === 0 || !has(resolvedFiles, id)) {
            continue
          }
          const nativePath = resolvedFiles[id]
          if (!isString(nativePath) || nativePath.length === 0) {
            continue
          }
          const nativeSource: SoundFontSource = {
            id,
            kind: entry.kind,
            filePath: nativePath,
            isBundledLocal: true,
            sha256: entry.sha256,
            sizeBytes: entry.sizeBytes,
            label: entry.label,
            isRequired: entry.isRequired,
            shouldPersistCache: false,
            sampleConfig: entry.sampleConfig,
            sampleFormat: entry.sampleFormat,
            shouldReplace: entry.shouldReplace,
            synthPatch: entry.synthPatch,
          }
          this.register(nativeSource)
          localIds.add(nativeSource.id)
          mergedById.set(nativeSource.id, nativeSource)
          nativeCount += 1
        }
        if (nativeCount > 0) {
          hasLocalLoaded = true
        }
        reportAttempt({
          url: nativeResolved.manifestPath,
          isLocal: true,
          origin: "tauri-native",
          isOk: true,
        })
      } catch (error: unknown) {
        const reason = toErrorMessage(error)
        errors.push(`tauri-native (${labelUrl}): ${reason}`)
        reportAttempt({
          url: labelUrl,
          isLocal: true,
          origin: "tauri-native",
          isOk: false,
          reason,
        })
      }
    }

    // 2. Web / WebView static offline bundle (`localManifest`, `webLocalManifestUrl`, or `localManifestUrl`).
    const webLocalUrl = defaultTo(input.webLocalManifestUrl, input.localManifestUrl)
    if (isNotNil(input.localManifest)) {
      const parsed = parseManifestObject(input.localManifest)
      const effectiveBase = defaultTo(parsed.baseUrl, input.localBaseUrl)
      for (const entry of parsed.entries) {
        const webSrc = entryToSource({
          entry,
          baseUrl: effectiveBase,
          isBundledLocal: true,
        })
        if (localIds.has(webSrc.id)) {
          mergeLowerPrioritySource(webSrc)
        } else {
          this.register(webSrc)
          localIds.add(webSrc.id)
          mergedById.set(webSrc.id, webSrc)
        }
      }
      hasLocalLoaded = true
      reportAttempt({
        url: defaultTo(input.localBaseUrl, "inline-local-manifest"),
        isLocal: true,
        origin: "web-local",
        isOk: true,
      })
    } else if (isNotNil(webLocalUrl)) {
      const localUrlStr = webLocalUrl instanceof URL ? webLocalUrl.toString() : webLocalUrl
      try {
        const fetchedLocal = await this.#fetchSingleManifest(webLocalUrl)
        const effectiveBase = defaultTo(
          fetchedLocal.manifest.baseUrl,
          defaultTo(input.localBaseUrl, fetchedLocal.defaultBaseUrl),
        )
        for (const entry of fetchedLocal.manifest.entries) {
          const webSrc = entryToSource({
            entry,
            baseUrl: effectiveBase,
            isBundledLocal: true,
          })
          if (localIds.has(webSrc.id)) {
            mergeLowerPrioritySource(webSrc)
          } else {
            this.register(webSrc)
            localIds.add(webSrc.id)
            mergedById.set(webSrc.id, webSrc)
          }
        }
        hasLocalLoaded = true
        reportAttempt({
          url: fetchedLocal.effectiveUrl,
          isLocal: true,
          origin: "web-local",
          isOk: true,
        })
      } catch (error: unknown) {
        const reason = toErrorMessage(error)
        errors.push(`web-local (${localUrlStr}): ${reason}`)
        reportAttempt({
          url: localUrlStr,
          isLocal: true,
          origin: "web-local",
          isOk: false,
          reason,
        })
      }
    }

    // 3. Fallback CDN mirrors: pick first healthy mirror, merge unbundled entries, and attach
    //    CDN fallback URLs onto already-registered local entries so local missing/corruption recovers.
    const fallbackUrls = defaultTo(input.fallbackManifestUrls, [])
    for (let idx = 0; idx < fallbackUrls.length; idx += 1) {
      const mirrorInput = fallbackUrls[idx]
      if (isNil(mirrorInput)) {
        continue
      }
      const mirrorStr = mirrorInput instanceof URL ? mirrorInput.toString() : mirrorInput
      try {
        const fetchedMirror = await this.#fetchSingleManifest(mirrorInput)
        const remainingMirrorBases = fallbackUrls
          .slice(idx + 1)
          .map((item) => (item instanceof URL ? item.toString() : item))
        const effectiveBase = defaultTo(fetchedMirror.manifest.baseUrl, fetchedMirror.defaultBaseUrl)

        for (const entry of fetchedMirror.manifest.entries) {
          const remoteSource = entryToSource({
            entry,
            baseUrl: effectiveBase,
            fallbackBaseUrls: remainingMirrorBases,
          })
          mergeLowerPrioritySource(remoteSource)
        }
        hasFallbackLoaded = true
        reportAttempt({
          url: fetchedMirror.effectiveUrl,
          isLocal: false,
          origin: "cdn",
          isOk: true,
        })
        break
      } catch (error: unknown) {
        const reason = toErrorMessage(error)
        errors.push(`fallback (${mirrorStr}): ${reason}`)
        reportAttempt({
          url: mirrorStr,
          isLocal: false,
          origin: "cdn",
          isOk: false,
          reason,
        })
      }
    }

    if (!hasLocalLoaded && !hasFallbackLoaded) {
      throw new Error(
        `failed to load any SoundAssetManifest (local or fallback): ${errors.join("; ")}`,
      )
    }

    return Array.from(mergedById.values())
  }

  get(id: string): SoundFontSource | undefined {
    return this.#sources.get(id.trim())
  }

  has(id: string): boolean {
    return this.#sources.has(id.trim())
  }

  unregister(id: string): boolean {
    return this.#sources.delete(id.trim())
  }

  list(): SoundFontSource[] {
    return Array.from(this.#sources.values())
  }

  getStats(): SoundFontLibraryStats {
    return {
      registeredCount: this.#sources.size,
      cacheHits: this.#cacheHits,
      networkFetches: this.#networkFetches,
      customLoads: this.#customLoads,
    }
  }

  /**
   * Resolves raw bytes for a registered or ad-hoc `SoundFontSource` with in-flight deduplication
   * and persistent caching for public URLs (volatile `blob:`/`data:` URLs such as ExPubBook
   * decrypted `assets-enc/` blobs are never written to unencrypted disk cache).
   */
  async resolveBytes(source: SoundFontSource): Promise<Uint8Array> {
    const resolved = await this.resolveBytesWithProgress({
      source,
      shouldVerifySha256: this.#shouldVerifySha256,
    })
    return resolved.bytes
  }

  async resolveBytesWithProgress(
    options: ResolveBytesWithProgressOptions,
  ): Promise<ResolvedBytesResult> {
    const { source, signal, onChunk } = options
    const shouldVerifySha256 = defaultTo(options.shouldVerifySha256, this.#shouldVerifySha256)

    if (isNotNil(source.bytes)) {
      const copy = source.bytes.slice()
      const verifiedHash = await verifySha256IfNeeded({
        id: source.id,
        bytes: copy,
        expectedSha256: source.sha256,
        shouldVerify: shouldVerifySha256,
      })
      if (isFunction(onChunk)) {
        onChunk({ loadedBytes: copy.byteLength, totalBytes: copy.byteLength })
      }
      return { bytes: copy, isFromCache: true, sha256: verifiedHash }
    }

    const dedupKey = this.#buildDedupKey(source)
    const existing = this.#inflight.get(dedupKey)
    if (isNotNil(existing)) {
      const resolved = await existing
      const copy = resolved.bytes.slice()
      const verifiedHash = await verifySha256IfNeeded({
        id: source.id,
        bytes: copy,
        expectedSha256: source.sha256,
        shouldVerify: shouldVerifySha256,
      })
      if (isFunction(onChunk)) {
        onChunk({ loadedBytes: copy.byteLength, totalBytes: copy.byteLength })
      }
      return {
        bytes: copy,
        isFromCache: resolved.isFromCache,
        sha256: defaultTo(verifiedHash, resolved.sha256),
      }
    }

    const task = this.#loadUncachedOrCached({
      source,
      shouldVerifySha256,
      signal,
      onChunk,
    })
    this.#inflight.set(dedupKey, task)
    try {
      const resolved = await task
      return {
        bytes: resolved.bytes.slice(),
        isFromCache: resolved.isFromCache,
        sha256: resolved.sha256,
      }
    } finally {
      this.#inflight.delete(dedupKey)
    }
  }

  /**
   * Concurrently preloads registered SoundFont & Sampler assets into cache (and optionally into
   * engine memory via `onWarm`), emitting streaming byte-level progress and verifying SHA-256 digests.
   */
  async preload(options?: SoundAssetPreloadOptions): Promise<SoundAssetPreloadReport> {
    const opts = defaultTo(options, {})
    const targets = this.#selectTargets(opts.ids)
    const totalCount = targets.length
    const concurrency = Math.max(1, Math.floor(defaultTo(opts.concurrency, DEFAULT_PRELOAD_CONCURRENCY)))
    const shouldVerifySha256 = defaultTo(opts.shouldVerifySha256, true)

    const items: SoundAssetPreloadItemResult[] = new Array(totalCount)
    const loadedPerItem = new Array<number>(totalCount).fill(0)
    const totalPerItem = targets.map((src) => {
      if (isNotNil(src.bytes)) {
        return src.bytes.byteLength
      }
      if (isNotNil(src.pcm)) {
        return src.pcm.byteLength
      }
      return defaultTo(src.sizeBytes, 0)
    })

    let completedCount = 0
    let succeededCount = 0
    let failedCount = 0
    let cacheHitCount = 0
    let networkFetchCount = 0
    let totalBytes = 0

    const emitProgress = (args: {
      currentId: string
      status: SoundAssetPreloadItemStatus
      isFromCache: boolean
      error?: string
    }): void => {
      if (!isFunction(opts.onProgress)) {
        return
      }
      let aggLoaded = 0
      let aggTotal = 0
      for (let i = 0; i < totalCount; i += 1) {
        aggLoaded += defaultTo(loadedPerItem[i], 0)
        aggTotal += defaultTo(totalPerItem[i], 0)
      }
      const ratio =
        totalCount === 0
          ? 1
          : aggTotal > 0
            ? Math.min(1, aggLoaded / aggTotal)
            : Math.min(1, completedCount / totalCount)
      opts.onProgress({
        ratio,
        completedCount,
        totalCount,
        loadedBytes: aggLoaded,
        totalBytes: aggTotal,
        currentId: args.currentId,
        status: args.status,
        isFromCache: args.isFromCache,
        error: args.error,
      })
    }

    if (totalCount === 0) {
      return {
        totalCount: 0,
        succeededCount: 0,
        failedCount: 0,
        cacheHitCount: 0,
        networkFetchCount: 0,
        totalBytes: 0,
        items: [],
      }
    }

    let cursor = 0

    const runWorker = async (): Promise<void> => {
      for (;;) {
        const index = cursor
        cursor += 1
        if (index >= totalCount) {
          return
        }
        const source = targets[index]
        if (isNil(source)) {
          return
        }
        const kind = defaultTo(source.kind, "sf2")

        if (opts.signal?.aborted === true) {
          const errMsg = "SoundFont preload aborted"
          completedCount += 1
          failedCount += 1
          items[index] = {
            id: source.id,
            kind,
            isOk: false,
            isFromCache: false,
            byteLength: 0,
            error: errMsg,
          }
          emitProgress({
            currentId: source.id,
            status: "error",
            isFromCache: false,
            error: errMsg,
          })
          continue
        }

        try {
          let isFromCache = true
          let byteLength = 0
          let resolvedSha256 = source.sha256

          if (kind === "sample" && isNotNil(source.pcm)) {
            byteLength = source.pcm.byteLength
            loadedPerItem[index] = byteLength
            totalPerItem[index] = byteLength
            emitProgress({ currentId: source.id, status: "cached", isFromCache: true })
          } else if (kind === "synth" && isNotNil(source.synthPatch)) {
            byteLength = JSON.stringify(source.synthPatch).length
            loadedPerItem[index] = byteLength
            totalPerItem[index] = byteLength
            emitProgress({ currentId: source.id, status: "cached", isFromCache: true })
          } else if (
            isString(source.filePath) &&
            source.filePath.trim().length > 0 &&
            isNil(source.url) &&
            isNil(source.bytes) &&
            !isFunction(source.load)
          ) {
            byteLength = defaultTo(source.sizeBytes, 0)
            loadedPerItem[index] = byteLength
            totalPerItem[index] = byteLength
            emitProgress({ currentId: source.id, status: "cached", isFromCache: true })
          } else {
            emitProgress({ currentId: source.id, status: "downloading", isFromCache: false })
            const resolved = await this.resolveBytesWithProgress({
              source,
              shouldVerifySha256,
              signal: opts.signal,
              onChunk: (info) => {
                loadedPerItem[index] = info.loadedBytes
                totalPerItem[index] = Math.max(defaultTo(totalPerItem[index], 0), info.totalBytes)
                emitProgress({
                  currentId: source.id,
                  status: "downloading",
                  isFromCache: false,
                })
              },
            })
            isFromCache = resolved.isFromCache
            byteLength = resolved.bytes.byteLength
            resolvedSha256 = resolved.sha256
            loadedPerItem[index] = byteLength
            totalPerItem[index] = Math.max(defaultTo(totalPerItem[index], 0), byteLength)
          }

          if (isFunction(opts.onWarm)) {
            emitProgress({ currentId: source.id, status: "warming", isFromCache })
            await opts.onWarm(source)
          }

          completedCount += 1
          succeededCount += 1
          totalBytes += byteLength
          if (isFromCache) {
            cacheHitCount += 1
          } else {
            networkFetchCount += 1
          }
          items[index] = {
            id: source.id,
            kind,
            isOk: true,
            isFromCache,
            byteLength,
            sha256: resolvedSha256,
          }
          emitProgress({
            currentId: source.id,
            status: "ready",
            isFromCache,
          })
        } catch (error: unknown) {
          const errMsg = toErrorMessage(error)
          completedCount += 1
          failedCount += 1
          items[index] = {
            id: source.id,
            kind,
            isOk: false,
            isFromCache: false,
            byteLength: 0,
            error: errMsg,
          }
          emitProgress({
            currentId: source.id,
            status: "error",
            isFromCache: false,
            error: errMsg,
          })
        }
      }
    }

    const workerCount = Math.min(concurrency, totalCount)
    const workers: Promise<void>[] = []
    for (let i = 0; i < workerCount; i += 1) {
      workers.push(runWorker())
    }
    await Promise.all(workers)

    return {
      totalCount,
      succeededCount,
      failedCount,
      cacheHitCount,
      networkFetchCount,
      totalBytes,
      items,
    }
  }

  /**
   * Inspects whether registered SoundFont/Sampler assets are already available offline
   * (in-memory bytes/PCM or persisted in `SoundBankCache`) without making any network requests.
   */
  async inspectOfflineStatus(ids?: readonly string[]): Promise<SoundAssetOfflineReport> {
    const targets = this.#selectTargets(ids)
    const entries: SoundAssetOfflineEntryStatus[] = []
    let cachedCount = 0
    let missingCount = 0
    let cachedBytes = 0
    let missingBytes = 0
    let isFullyReady = true

    for (const source of targets) {
      const kind = defaultTo(source.kind, "sf2")
      const isRequired = defaultTo(source.isRequired, true)
      const hasFilePath = isString(source.filePath) && source.filePath.trim().length > 0
      const isBundledLocal = source.isBundledLocal === true
      const isInlineLocal = isNotNil(source.bytes)
        ? true
        : isNotNil(source.pcm)
          ? true
          : isNotNil(source.synthPatch)
            ? true
            : hasFilePath
              ? true
              : isBundledLocal

      let isCached = isInlineLocal
      let knownSizeBytes = isNotNil(source.bytes)
        ? source.bytes.byteLength
        : isNotNil(source.pcm)
          ? source.pcm.byteLength
          : isNotNil(source.synthPatch)
            ? JSON.stringify(source.synthPatch).length
            : defaultTo(source.sizeBytes, 0)

      if (!isCached && isNotNil(this.#cache)) {
        const cacheKey = this.#computeCacheKey(source)
        if (isNotNil(cacheKey)) {
          try {
            const cached = await this.#cache.get(cacheKey)
            if (isNotNil(cached)) {
              isCached = true
              knownSizeBytes = cached.byteLength
            }
          } catch {
            // Treat unreadable cache entry as uncached.
          }
        }
      }

      if (isCached) {
        cachedCount += 1
        cachedBytes += knownSizeBytes
      } else {
        missingCount += 1
        missingBytes += knownSizeBytes
        if (isRequired) {
          isFullyReady = false
        }
      }

      entries.push({
        id: source.id,
        kind,
        label: source.label,
        isCached,
        isBundledLocal,
        isRequired,
        knownSizeBytes,
        sha256: source.sha256,
      })
    }

    return {
      totalCount: entries.length,
      cachedCount,
      missingCount,
      cachedBytes,
      missingBytes,
      isFullyReady,
      entries,
    }
  }

  #selectTargets(ids?: readonly string[]): SoundFontSource[] {
    if (isNil(ids)) {
      return Array.from(this.#sources.values())
    }
    const out: SoundFontSource[] = []
    const seen = new Set<string>()
    for (const rawId of ids) {
      const id = rawId.trim()
      if (id.length === 0 || seen.has(id)) {
        continue
      }
      seen.add(id)
      const found = this.#sources.get(id)
      if (isNotNil(found)) {
        out.push(found)
      }
    }
    return out
  }

  #resolveEffectiveUrl(rawUrl: string | URL): string {
    if (isFunction(this.#resolveAssetUrl)) {
      return this.#resolveAssetUrl(rawUrl)
    }
    return rawUrl instanceof URL ? rawUrl.toString() : rawUrl
  }

  #buildDedupKey(source: SoundFontSource): string {
    if (isString(source.sha256) && source.sha256.length > 0) {
      return `sha256:${source.sha256.toLowerCase()}`
    }
    if (isNotNil(source.url)) {
      return `url:${this.#resolveEffectiveUrl(source.url)}`
    }
    return `id:${source.id}`
  }

  #computeCacheKey(source: SoundFontSource): string | undefined {
    const resolvedUrl = isNotNil(source.url) ? this.#resolveEffectiveUrl(source.url) : void 0
    const isVolatile = isNotNil(resolvedUrl) && isVolatileUrl(resolvedUrl)
    const shouldPersist =
      !isVolatile &&
      defaultTo(source.shouldPersistCache, isNotNil(resolvedUrl) || isString(source.sha256))
    if (!shouldPersist) {
      return void 0
    }
    if (isString(source.sha256) && source.sha256.length > 0) {
      return `ms:sha256:${source.sha256.toLowerCase()}`
    }
    if (isNotNil(resolvedUrl)) {
      return `ms:url:${resolvedUrl}`
    }
    return void 0
  }

  async #loadUncachedOrCached(args: {
    source: SoundFontSource
    shouldVerifySha256: boolean
    signal?: AbortSignal
    onChunk?: (info: { loadedBytes: number; totalBytes: number }) => void
  }): Promise<ResolvedBytesResult> {
    const { source, shouldVerifySha256, signal, onChunk } = args
    const resolvedUrl = isNotNil(source.url) ? this.#resolveEffectiveUrl(source.url) : void 0
    const cacheKey = this.#computeCacheKey(source)

    if (isNotNil(this.#cache) && isNotNil(cacheKey)) {
      try {
        const cached = await this.#cache.get(cacheKey)
        if (isNotNil(cached)) {
          const verifiedHash = await verifySha256IfNeeded({
            id: source.id,
            bytes: cached,
            expectedSha256: source.sha256,
            shouldVerify: shouldVerifySha256,
          })
          this.#cacheHits += 1
          if (isFunction(onChunk)) {
            onChunk({ loadedBytes: cached.byteLength, totalBytes: cached.byteLength })
          }
          return { bytes: cached, isFromCache: true, sha256: verifiedHash }
        }
      } catch {
        // Corrupted or unreadable cache entry: fall through and re-fetch cleanly.
      }
    }

    if (signal?.aborted === true) {
      throw new Error(`SoundFont "${source.id}" load aborted`)
    }

    const candidateUrls = this.#collectCandidateUrls(source)
    let bytes: Uint8Array | undefined = void 0
    let verifiedHash: string | undefined = void 0

    if (isFunction(source.load)) {
      const loaded = await source.load()
      bytes = loaded instanceof Uint8Array ? loaded.slice() : new Uint8Array(loaded)
      this.#customLoads += 1
      if (isFunction(onChunk)) {
        onChunk({ loadedBytes: bytes.byteLength, totalBytes: bytes.byteLength })
      }
      verifiedHash = await verifySha256IfNeeded({
        id: source.id,
        bytes,
        expectedSha256: source.sha256,
        shouldVerify: shouldVerifySha256,
      })
    } else if (candidateUrls.length > 0) {
      const fetchImpl = defaultTo(this.#fetcher, globalThis.fetch)
      if (!isFunction(fetchImpl)) {
        throw new Error(`fetch is unavailable to load SoundFont "${source.id}"`)
      }
      const isSignalAborted = (): boolean => signal?.aborted === true
      const attemptErrors: string[] = []
      for (const candidateUrl of candidateUrls) {
        if (isSignalAborted()) {
          throw new Error(`SoundFont "${source.id}" load aborted`)
        }
        try {
          const response = isNotNil(signal)
            ? await fetchImpl(candidateUrl, { signal })
            : await fetchImpl(candidateUrl)
          if (!response.ok) {
            throw new Error(
              `failed to fetch SoundFont "${source.id}" (${response.status}): ${candidateUrl}`,
            )
          }
          const fetchedBytes = await readResponseBytes({
            response,
            fallbackTotalBytes: defaultTo(source.sizeBytes, 0),
            signal,
            onChunk,
          })
          verifiedHash = await verifySha256IfNeeded({
            id: source.id,
            bytes: fetchedBytes,
            expectedSha256: source.sha256,
            shouldVerify: shouldVerifySha256,
          })
          bytes = fetchedBytes
          this.#networkFetches += 1
          break
        } catch (error: unknown) {
          if (isSignalAborted()) {
            throw error
          }
          attemptErrors.push(toErrorMessage(error))
        }
      }
      if (isNil(bytes)) {
        throw new Error(attemptErrors.join("; "))
      }
    } else {
      throw new Error(
        `SoundFontSource "${source.id}" must provide bytes, url, filePath, load(), or pcm`,
      )
    }

    if (isNotNil(this.#cache) && isNotNil(cacheKey)) {
      await this.#cache.set({ key: cacheKey, bytes }).catch(() => void 0)
    }

    return {
      bytes,
      isFromCache: false,
      sha256: verifiedHash,
    }
  }

  #collectCandidateUrls(source: SoundFontSource): string[] {
    const out: string[] = []
    const seen = new Set<string>()
    const pushUrl = (raw: string | URL | undefined): void => {
      if (isNil(raw)) {
        return
      }
      const resolved = this.#resolveEffectiveUrl(raw)
      if (resolved.length > 0 && !seen.has(resolved)) {
        seen.add(resolved)
        out.push(resolved)
      }
    }
    pushUrl(source.url)
    if (isNotNil(source.fallbackUrls)) {
      for (const fb of source.fallbackUrls) {
        pushUrl(fb)
      }
    }
    return out
  }
}

async function verifySha256IfNeeded(args: {
  id: string
  bytes: Uint8Array
  expectedSha256?: string
  shouldVerify: boolean
}): Promise<string | undefined> {
  const expected = isString(args.expectedSha256) ? args.expectedSha256.trim().toLowerCase() : ""
  if (!args.shouldVerify || expected.length === 0) {
    return expected.length > 0 ? expected : void 0
  }
  const actual = await computeSha256Hex(args.bytes)
  if (actual !== expected) {
    throw new Error(
      `SHA-256 mismatch for SoundFont "${args.id}": expected ${expected}, got ${actual}`,
    )
  }
  return actual
}

export function createSoundFontLibrary(options?: SoundFontLibraryOptions): SoundFontLibrary {
  return new SoundFontLibrary(options)
}
