import { defaultTo } from "es-toolkit/compat"
import { isFunction, isNil, isNotNil } from "es-toolkit/predicate"

import { createDefaultSoundBankCache } from "./soundbank-cache.js"
import type { SoundBankCache } from "./soundbank-cache.js"
import type { SoundBankHydrationContext, SoundBankProvider } from "./types.js"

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
  manifestUrl: string
  fetcher?: typeof fetch
  /** Persistent cross-score cache (defaults to Browser Cache API -> IndexedDB -> Memory LRU). */
  cache?: SoundBankCache
  isCacheEnabled?: boolean
  onSlotError?: (info: { bank: number; program: number; reason: string }) => void
}

/**
 * 3-tier lazy per-instrument `.sf2` slice provider driven by `requiredPrograms`:
 *   L1 Engine RAM (skip if still mounted) -> L2 Persistent SoundBankCache (0 network bytes) -> L3 CDN fetch.
 * Content-addressed by `entry.sha256` when present so 20+ scores share a single cached instrument slice.
 */
export class SplitManifestSoundBankProvider implements SoundBankProvider {
  readonly name = "split-manifest-sf2"
  readonly #options: SplitManifestSoundBankOptions
  readonly #cache: SoundBankCache | undefined
  #manifest: SplitManifest | undefined = void 0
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
    const manifest = await this.#ensureManifest()
    const entryMap = new Map<string, SplitManifestEntry>()
    for (const entry of manifest.entries) {
      entryMap.set(slotKey({ bank: entry.bank, program: entry.program }), entry)
    }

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
      const entry = entryMap.get(key)
      if (isNil(entry)) {
        continue
      }

      const task = this.#resolveAndMount({
        key,
        entry,
        manifest,
        context,
      })
      this.#inflight.set(key, task)
      tasks.push(task)
    }

    await Promise.all(tasks)
  }

  async #ensureManifest(): Promise<SplitManifest> {
    if (isNotNil(this.#manifest)) {
      return this.#manifest
    }
    const fetchImpl = defaultTo(this.#options.fetcher, globalThis.fetch)
    if (!isFunction(fetchImpl)) {
      throw new Error("fetch is unavailable to load SoundFont split manifest")
    }
    const response = await fetchImpl(this.#options.manifestUrl)
    if (!response.ok) {
      throw new Error(`failed to fetch split manifest (${response.status}): ${this.#options.manifestUrl}`)
    }
    const parsed = (await response.json()) as SplitManifest
    this.#manifest = parsed
    return parsed
  }

  async #resolveAndMount(args: {
    key: string
    entry: SplitManifestEntry
    manifest: SplitManifest
    context: SoundBankHydrationContext
  }): Promise<void> {
    try {
      const base = defaultTo(args.manifest.baseUrl, this.#options.manifestUrl)
      const sliceUrl = new URL(args.entry.file, base).toString()
      const cacheKey = isNotNil(args.entry.sha256)
        ? `sf2:sha256:${args.entry.sha256}`
        : `sf2:url:${sliceUrl}`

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
        // L3: Fetch once from CDN and persist into shared SoundBankCache.
        const fetchImpl = defaultTo(this.#options.fetcher, globalThis.fetch)
        if (!isFunction(fetchImpl)) {
          throw new Error("fetch is unavailable to load SoundFont slice")
        }
        const response = await fetchImpl(sliceUrl)
        if (!response.ok) {
          throw new Error(`failed to fetch SoundFont slice (${response.status}): ${sliceUrl}`)
        }
        bytes = new Uint8Array(await response.arrayBuffer())
        this.#networkFetches += 1

        if (isNotNil(this.#cache)) {
          await this.#cache.set({ key: cacheKey, bytes }).catch(() => void 0)
        }
      }

      await args.context.loadSoundFontSlot({
        bank: args.entry.bank,
        program: args.entry.program,
        bytes,
      })
      this.#loadedKeys.add(args.key)
    } catch (error: unknown) {
      if (isFunction(this.#options.onSlotError)) {
        this.#options.onSlotError({
          bank: args.entry.bank,
          program: args.entry.program,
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
