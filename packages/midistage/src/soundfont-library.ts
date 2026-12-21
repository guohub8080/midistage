import { defaultTo, isArray } from "es-toolkit/compat"
import { isFunction, isNil, isNotNil, isString } from "es-toolkit/predicate"

import { createDefaultSoundBankCache } from "./soundbank-cache.js"
import type { SoundBankCache } from "./soundbank-cache.js"
import type { SoundFontSource } from "./types.js"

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
}

export interface SoundFontLibraryStats {
  registeredCount: number
  cacheHits: number
  networkFetches: number
  customLoads: number
}

function isVolatileUrl(rawUrl: string): boolean {
  const lower = rawUrl.trim().toLowerCase()
  return lower.startsWith("blob:") || lower.startsWith("data:")
}

/**
 * Framework-agnostic, zero-global-singleton registry of named SoundFont (`.sf2`) & Sampler sources.
 * Can be shared across multiple `PlayerClient` instances or passed via an app/ExPubBook context.
 */
export class SoundFontLibrary {
  readonly #sources = new Map<string, SoundFontSource>()
  readonly #cache: SoundBankCache | undefined
  readonly #fetcher: typeof fetch | undefined
  readonly #resolveAssetUrl: AssetUrlResolver | undefined
  readonly #inflight = new Map<string, Promise<Uint8Array>>()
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

    if (isNotNil(options?.sources)) {
      this.register(options.sources)
    }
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
    if (isNotNil(source.bytes)) {
      return source.bytes.slice()
    }

    const dedupKey = this.#buildDedupKey(source)
    const existing = this.#inflight.get(dedupKey)
    if (isNotNil(existing)) {
      return (await existing).slice()
    }

    const task = this.#loadUncachedOrCached(source)
    this.#inflight.set(dedupKey, task)
    try {
      const resolved = await task
      return resolved.slice()
    } finally {
      this.#inflight.delete(dedupKey)
    }
  }

  #resolveEffectiveUrl(rawUrl: string | URL): string {
    if (isFunction(this.#resolveAssetUrl)) {
      return this.#resolveAssetUrl(rawUrl)
    }
    return rawUrl instanceof URL ? rawUrl.toString() : rawUrl
  }

  #buildDedupKey(source: SoundFontSource): string {
    if (isString(source.sha256) && source.sha256.length > 0) {
      return `sha256:${source.sha256}`
    }
    if (isNotNil(source.url)) {
      return `url:${this.#resolveEffectiveUrl(source.url)}`
    }
    return `id:${source.id}`
  }

  async #loadUncachedOrCached(source: SoundFontSource): Promise<Uint8Array> {
    const resolvedUrl = isNotNil(source.url) ? this.#resolveEffectiveUrl(source.url) : void 0
    const isVolatile = isNotNil(resolvedUrl) && isVolatileUrl(resolvedUrl)
    const shouldPersist =
      !isVolatile &&
      defaultTo(source.shouldPersistCache, isNotNil(resolvedUrl) || isString(source.sha256))

    const cacheKey =
      isString(source.sha256) && source.sha256.length > 0
        ? `ms:sha256:${source.sha256}`
        : isNotNil(resolvedUrl)
          ? `ms:url:${resolvedUrl}`
          : void 0

    if (shouldPersist && isNotNil(this.#cache) && isNotNil(cacheKey)) {
      try {
        const cached = await this.#cache.get(cacheKey)
        if (isNotNil(cached)) {
          this.#cacheHits += 1
          return cached
        }
      } catch {
        // Ignore transient storage errors and fall through to loader/network.
      }
    }

    let bytes: Uint8Array
    if (isFunction(source.load)) {
      const loaded = await source.load()
      bytes = loaded instanceof Uint8Array ? loaded.slice() : new Uint8Array(loaded)
      this.#customLoads += 1
    } else if (isNotNil(resolvedUrl)) {
      const fetchImpl = defaultTo(this.#fetcher, globalThis.fetch)
      if (!isFunction(fetchImpl)) {
        throw new Error(`fetch is unavailable to load SoundFont "${source.id}"`)
      }
      const response = await fetchImpl(resolvedUrl)
      if (!response.ok) {
        throw new Error(
          `failed to fetch SoundFont "${source.id}" (${response.status}): ${resolvedUrl}`,
        )
      }
      bytes = new Uint8Array(await response.arrayBuffer())
      this.#networkFetches += 1
    } else {
      throw new Error(
        `SoundFontSource "${source.id}" must provide bytes, url, filePath, load(), or pcm`,
      )
    }

    if (shouldPersist && isNotNil(this.#cache) && isNotNil(cacheKey)) {
      await this.#cache.set({ key: cacheKey, bytes }).catch(() => void 0)
    }

    return bytes
  }
}

export function createSoundFontLibrary(options?: SoundFontLibraryOptions): SoundFontLibrary {
  return new SoundFontLibrary(options)
}
