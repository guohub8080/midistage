import { defaultTo } from "es-toolkit/compat"
import { isFunction, isNil, isNotNil, isString } from "es-toolkit/predicate"

import { createDefaultSoundBankCache } from "./soundbank-cache.js"
import type { SoundBankCache } from "./soundbank-cache.js"
import type { SoundBankHydrationContext, SoundBankProvider } from "./types.js"

const RELATIVE_SLICE_ORIGIN = "https://midistage.invalid/"

function isAbsoluteSliceUrl(rawUrl: string): boolean {
  const lower = rawUrl.trim().toLowerCase()
  return (
    lower.startsWith("http://") ||
    lower.startsWith("https://") ||
    lower.startsWith("blob:") ||
    lower.startsWith("data:")
  )
}

function resolveSliceUrl(args: { file: string; baseUrl: string }): string {
  const trimmed = args.file.trim()
  if (trimmed.length === 0 || isAbsoluteSliceUrl(trimmed) || trimmed.startsWith("/")) {
    return trimmed
  }
  const base = args.baseUrl.trim()
  if (base.length === 0) {
    return trimmed
  }
  if (isAbsoluteSliceUrl(base)) {
    return new URL(trimmed, base).toString()
  }
  const resolved = new URL(trimmed, new URL(base, RELATIVE_SLICE_ORIGIN))
  const relPath = resolved.pathname.replace(/^\/+/, "")
  const withQuery = `${relPath}${resolved.search}${resolved.hash}`
  if (base.startsWith("/")) {
    return `/${withQuery}`
  }
  if (base.startsWith("./")) {
    return `./${withQuery}`
  }
  return withQuery
}

/**
 * 0 KB built-in fallback provider: loads no external `.sf2`, relying on midistage's built-in waveform synth.
 */
export class NullSoundBankProvider implements SoundBankProvider {
  readonly name = "null-0kb-fallback"

  async hydrate(): Promise<void> {
    // Intentionally empty: 0 KB fallback synth sounds immediately.
  }
}

export interface SingleFileSoundBankOptions {
  bytes?: Uint8Array
  url?: string
  fetcher?: typeof fetch
}

/**
 * Whole-bank `.sf2` provider backed by user-supplied bytes or a single URL.
 */
export class SingleFileSoundBankProvider implements SoundBankProvider {
  readonly name = "single-file-sf2"
  readonly #options: SingleFileSoundBankOptions
  #cachedBytes: Uint8Array | undefined = void 0
  #isLoaded = false

  constructor(options: SingleFileSoundBankOptions) {
    this.#options = options
    if (isNotNil(options.bytes)) {
      this.#cachedBytes = options.bytes
    }
  }

  async hydrate(context: SoundBankHydrationContext): Promise<void> {
    if (this.#isLoaded) {
      return
    }
    let payload = this.#cachedBytes
    if (isNil(payload) && isNotNil(this.#options.url)) {
      const fetchImpl = defaultTo(this.#options.fetcher, globalThis.fetch)
      if (!isFunction(fetchImpl)) {
        throw new Error("fetch is unavailable to load SoundFont URL")
      }
      const response = await fetchImpl(this.#options.url)
      if (!response.ok) {
        throw new Error(`failed to fetch SoundFont (${response.status}): ${this.#options.url}`)
      }
      payload = new Uint8Array(await response.arrayBuffer())
      this.#cachedBytes = payload
    }
    if (isNotNil(payload)) {
      // Pass a fresh slice so transferring the buffer does not detach the cached copy.
      await context.loadFullSoundFont(payload.slice())
      this.#isLoaded = true
    }
  }
}

export interface SplitManifestEntry {
  bank: number
  program: number
  name?: string
  file: string
  bytes?: number
  sha256?: string
}

export interface SplitManifest {
  version: number
  baseUrl?: string
  entries: SplitManifestEntry[]
}

export interface SplitManifestCacheStats {
  ramHits: number
  cacheHits: number
  networkFetches: number
}

export interface SplitManifestSoundBankOptions {
  /** Primary manifest URL (optional when `localManifestUrl` or `fallbackManifestUrls` is provided). */
  manifestUrl?: string
  /** Locally bundled offline manifest URL tried first for 0 ms offline playback. */
  localManifestUrl?: string
  /** Ordered fallback CDN manifest URLs tried if local manifest is absent or missing a slot. */
  fallbackManifestUrls?: readonly string[]
  /** Optional asset URL resolver (e.g. `resolveExPubBookAssetUrl`). */
  resolveAssetUrl?: (input: string | URL) => string
  fetcher?: typeof fetch
  /** Persistent cross-score cache (defaults to Browser Cache API -> IndexedDB -> Memory LRU). */
  cache?: SoundBankCache
  isCacheEnabled?: boolean
  onSlotError?: (info: { bank: number; program: number; reason: string }) => void
}

interface LoadedSplitManifestLayer {
  manifestUrl: string
  manifest: SplitManifest
  entries: Map<string, SplitManifestEntry>
  isLocal: boolean
}

/**
 * 3-tier lazy per-instrument `.sf2` / `.sf3` slice provider driven by `requiredPrograms`:
 *   L1 Engine RAM (skip if still mounted) -> L2 Persistent SoundBankCache (0 network bytes) ->
 *   L3 Local bundled slice (if present) -> Ordered CDN fallback mirrors.
 * Content-addressed by `entry.sha256` when present so 20+ scores share a single cached instrument slice.
 */
export class SplitManifestSoundBankProvider implements SoundBankProvider {
  readonly name = "split-manifest-sf2"
  readonly #options: SplitManifestSoundBankOptions
  readonly #cache: SoundBankCache | undefined
  #layers: LoadedSplitManifestLayer[] | undefined = void 0
  readonly #loadedKeys = new Set<string>()
  readonly #inflight = new Map<string, Promise<void>>()
  #ramHits = 0
  #cacheHits = 0
  #networkFetches = 0

  constructor(options: SplitManifestSoundBankOptions) {
    this.#options = options
    const isCacheEnabled = defaultTo(options.isCacheEnabled, true)
    this.#cache = isCacheEnabled
      ? defaultTo(options.cache, createDefaultSoundBankCache())
      : void 0
  }

  getStats(): SplitManifestCacheStats {
    return {
      ramHits: this.#ramHits,
      cacheHits: this.#cacheHits,
      networkFetches: this.#networkFetches,
    }
  }

  async hydrate(context: SoundBankHydrationContext): Promise<void> {
    const layers = await this.#ensureLayers()

    // Query live engine slots when available so LRU-evicted slots are automatically re-mounted from L2 cache.
    let liveMountedKeys: Set<string> | undefined = void 0
    if (isFunction(context.getSlotStats)) {
      try {
        const stats = await context.getSlotStats()
        liveMountedKeys = new Set<string>()
        for (const slot of stats.loadedSlots) {
          liveMountedKeys.add(slotKey({ bank: slot.bank, program: slot.program }))
        }
      } catch {
        liveMountedKeys = void 0
      }
    }

    const tasks: Promise<void>[] = []
    for (const req of context.requiredPrograms) {
      const key = slotKey({ bank: req.bank, program: req.program })
      const isAlreadyMounted = isNotNil(liveMountedKeys)
        ? liveMountedKeys.has(key)
        : this.#loadedKeys.has(key)
      if (isAlreadyMounted) {
        this.#ramHits += 1
        continue
      }

      const existingInflight = this.#inflight.get(key)
      if (isNotNil(existingInflight)) {
        tasks.push(existingInflight)
        continue
      }

      const candidates = this.#collectSlotCandidates({ key, layers })
      if (candidates.length === 0) {
        continue
      }

      const task = this.#resolveAndMount({
        key,
        bank: req.bank,
        program: req.program,
        candidates,
        context,
      })
      this.#inflight.set(key, task)
      tasks.push(task)
    }

    await Promise.all(tasks)
  }

  #resolveUrl(raw: string): string {
    if (isFunction(this.#options.resolveAssetUrl)) {
      return this.#options.resolveAssetUrl(raw)
    }
    return raw
  }

  async #fetchLayer(args: {
    manifestUrl: string
    isLocal: boolean
  }): Promise<LoadedSplitManifestLayer> {
    const fetchImpl = defaultTo(this.#options.fetcher, globalThis.fetch)
    if (!isFunction(fetchImpl)) {
      throw new Error("fetch is unavailable to load SoundFont split manifest")
    }
    const effectiveUrl = this.#resolveUrl(args.manifestUrl)
    const response = await fetchImpl(effectiveUrl)
    if (!response.ok) {
      throw new Error(`failed to fetch split manifest (${response.status}): ${effectiveUrl}`)
    }
    const parsed = (await response.json()) as SplitManifest
    const entries = new Map<string, SplitManifestEntry>()
    for (const entry of parsed.entries) {
      entries.set(slotKey({ bank: entry.bank, program: entry.program }), entry)
    }
    const baseUrl = isFunction(this.#options.resolveAssetUrl) && !isAbsoluteSliceUrl(args.manifestUrl)
      ? args.manifestUrl
      : effectiveUrl
    return {
      manifestUrl: baseUrl,
      manifest: parsed,
      entries,
      isLocal: args.isLocal,
    }
  }

  async #ensureLayers(): Promise<LoadedSplitManifestLayer[]> {
    if (isNotNil(this.#layers)) {
      return this.#layers
    }

    const loaded: LoadedSplitManifestLayer[] = []
    const errors: string[] = []

    if (isString(this.#options.localManifestUrl) && this.#options.localManifestUrl.trim().length > 0) {
      try {
        loaded.push(
          await this.#fetchLayer({
            manifestUrl: this.#options.localManifestUrl.trim(),
            isLocal: true,
          }),
        )
      } catch (error: unknown) {
        errors.push(error instanceof Error ? error.message : String(error))
      }
    }

    const remoteUrls: string[] = []
    if (isString(this.#options.manifestUrl) && this.#options.manifestUrl.trim().length > 0) {
      remoteUrls.push(this.#options.manifestUrl.trim())
    }
    if (isNotNil(this.#options.fallbackManifestUrls)) {
      for (const raw of this.#options.fallbackManifestUrls) {
        const trimmed = raw.trim()
        if (trimmed.length > 0 && !remoteUrls.includes(trimmed)) {
          remoteUrls.push(trimmed)
        }
      }
    }

    for (const remoteUrl of remoteUrls) {
      try {
        loaded.push(await this.#fetchLayer({ manifestUrl: remoteUrl, isLocal: false }))
        break
      } catch (error: unknown) {
        errors.push(error instanceof Error ? error.message : String(error))
      }
    }

    if (loaded.length === 0) {
      throw new Error(
        errors.length > 0
          ? errors.join("; ")
          : "SplitManifestSoundBankProvider requires manifestUrl, localManifestUrl, or fallbackManifestUrls",
      )
    }

    this.#layers = loaded
    return loaded
  }

  #collectSlotCandidates(args: {
    key: string
    layers: readonly LoadedSplitManifestLayer[]
  }): Array<{ entry: SplitManifestEntry; sliceUrl: string; isLocal: boolean }> {
    const out: Array<{ entry: SplitManifestEntry; sliceUrl: string; isLocal: boolean }> = []
    const seenUrls = new Set<string>()
    for (const layer of args.layers) {
      const entry = layer.entries.get(args.key)
      if (isNil(entry)) {
        continue
      }
      const base = defaultTo(layer.manifest.baseUrl, layer.manifestUrl)
      const rawSlice = resolveSliceUrl({ file: entry.file, baseUrl: base })
      const resolvedSlice = this.#resolveUrl(rawSlice)
      if (!seenUrls.has(resolvedSlice)) {
        seenUrls.add(resolvedSlice)
        out.push({ entry, sliceUrl: resolvedSlice, isLocal: layer.isLocal })
      }
    }
    return out
  }

  async #resolveAndMount(args: {
    key: string
    bank: number
    program: number
    candidates: readonly { entry: SplitManifestEntry; sliceUrl: string; isLocal: boolean }[]
    context: SoundBankHydrationContext
  }): Promise<void> {
    try {
      const primary = args.candidates[0]
      if (isNil(primary)) {
        return
      }
      const cacheKey = isNotNil(primary.entry.sha256)
        ? `sf2:sha256:${primary.entry.sha256}`
        : `sf2:url:${primary.sliceUrl}`

      // L2: Check persistent shared SoundBankCache first (0 network bytes).
      let bytes: Uint8Array | undefined = void 0
      if (isNotNil(this.#cache)) {
        try {
          bytes = await this.#cache.get(cacheKey)
        } catch {
          bytes = void 0
        }
      }

      if (isNotNil(bytes)) {
        this.#cacheHits += 1
      } else {
        // L3: Try local bundled slice first, then fallback CDN mirrors in order.
        const fetchImpl = defaultTo(this.#options.fetcher, globalThis.fetch)
        if (!isFunction(fetchImpl)) {
          throw new Error("fetch is unavailable to load SoundFont slice")
        }
        const fetchErrors: string[] = []
        for (const candidate of args.candidates) {
          try {
            const response = await fetchImpl(candidate.sliceUrl)
            if (!response.ok) {
              throw new Error(
                `failed to fetch SoundFont slice (${response.status}): ${candidate.sliceUrl}`,
              )
            }
            bytes = new Uint8Array(await response.arrayBuffer())
            this.#networkFetches += 1
            break
          } catch (error: unknown) {
            fetchErrors.push(error instanceof Error ? error.message : String(error))
          }
        }
        if (isNil(bytes)) {
          throw new Error(fetchErrors.join("; "))
        }

        if (isNotNil(this.#cache)) {
          await this.#cache.set({ key: cacheKey, bytes }).catch(() => void 0)
        }
      }

      await args.context.loadSoundFontSlot({
        bank: args.bank,
        program: args.program,
        bytes,
      })
      this.#loadedKeys.add(args.key)
    } catch (error: unknown) {
      if (isFunction(this.#options.onSlotError)) {
        this.#options.onSlotError({
          bank: args.bank,
          program: args.program,
          reason: error instanceof Error ? error.message : String(error),
        })
      }
    } finally {
      this.#inflight.delete(args.key)
    }
  }
}

function slotKey(args: { bank: number; program: number }): string {
  return `${args.bank}:${args.program}`
}
