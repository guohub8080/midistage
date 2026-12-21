import { defaultTo, has } from "es-toolkit/compat"
import { isFunction, isNil, isNotNil } from "es-toolkit/predicate"

import { createDeferred } from "./runtime.js"

const DEFAULT_CACHE_NAME = "midistage-soundbanks-v1"
const DEFAULT_MAX_CACHE_BYTES = 100 * 1024 * 1024 // 100 MiB

export interface SoundBankCacheEntry {
  key: string
  bytes: Uint8Array
}

export interface SoundBankCache {
  readonly name: string
  get: (key: string) => Promise<Uint8Array | undefined>
  set: (entry: SoundBankCacheEntry) => Promise<void>
  delete: (key: string) => Promise<void>
  clear: () => Promise<void>
}

export interface SoundBankCacheOptions {
  cacheName?: string
  maxBytes?: number
}

interface MemoryRecord {
  bytes: Uint8Array
  lastUsed: number
}

/**
 * In-memory byte-budgeted LRU SoundBank cache (usable in Node, SSR, tests, and shared SPA sessions).
 */
export class MemorySoundBankCache implements SoundBankCache {
  readonly name = "memory-lru"
  readonly #maxBytes: number
  readonly #entries = new Map<string, MemoryRecord>()
  #totalBytes = 0
  #clock = 1

  constructor(options?: SoundBankCacheOptions) {
    this.#maxBytes = defaultTo(options?.maxBytes, DEFAULT_MAX_CACHE_BYTES)
  }

  async get(key: string): Promise<Uint8Array | undefined> {
    const rec = this.#entries.get(key)
    if (isNil(rec)) {
      return void 0
    }
    this.#clock += 1
    rec.lastUsed = this.#clock
    return rec.bytes.slice()
  }

  async set(entry: SoundBankCacheEntry): Promise<void> {
    const copy = entry.bytes.slice()
    if (this.#maxBytes > 0 && copy.byteLength > this.#maxBytes) {
      return
    }
    const existing = this.#entries.get(entry.key)
    if (isNotNil(existing)) {
      this.#totalBytes -= existing.bytes.byteLength
    }
    this.#clock += 1
    this.#entries.set(entry.key, { bytes: copy, lastUsed: this.#clock })
    this.#totalBytes += copy.byteLength
    this.#evictIfNeeded(entry.key)
  }

  async delete(key: string): Promise<void> {
    const existing = this.#entries.get(key)
    if (isNotNil(existing)) {
      this.#totalBytes -= existing.bytes.byteLength
      this.#entries.delete(key)
    }
  }

  async clear(): Promise<void> {
    this.#entries.clear()
    this.#totalBytes = 0
  }

  getTotalBytes(): number {
    return this.#totalBytes
  }

  getEntryCount(): number {
    return this.#entries.size
  }

  #evictIfNeeded(protectedKey: string): void {
    if (this.#maxBytes <= 0) {
      return
    }
    while (this.#totalBytes > this.#maxBytes) {
      let oldestKey: string | undefined = void 0
      let oldestClock = Number.POSITIVE_INFINITY
      for (const [k, rec] of this.#entries.entries()) {
        if (k === protectedKey) {
          continue
        }
        if (rec.lastUsed < oldestClock) {
          oldestClock = rec.lastUsed
          oldestKey = k
        }
      }
      if (isNil(oldestKey)) {
        break
      }
      const removed = this.#entries.get(oldestKey)
      if (isNotNil(removed)) {
        this.#totalBytes -= removed.bytes.byteLength
        this.#entries.delete(oldestKey)
      }
    }
  }
}

interface CacheIndexRecord {
  key: string
  bytes: number
  lastUsedAt: number
}

const CACHE_INDEX_URL = "https://midistage.cache.local/__index__.json"

function sliceCacheUrl(key: string): string {
  return `https://midistage.cache.local/slices/${encodeURIComponent(key)}`
}

/**
 * Browser Cache API persistent SoundBank cache with byte-budget LRU eviction.
 * Shares downloaded instrument slices across page reloads, tabs, and 20+ score pages on the same origin.
 */
export class BrowserCacheApiSoundBankCache implements SoundBankCache {
  readonly name = "browser-cache-api"
  readonly #cacheName: string
  readonly #maxBytes: number

  constructor(options?: SoundBankCacheOptions) {
    this.#cacheName = defaultTo(options?.cacheName, DEFAULT_CACHE_NAME)
    this.#maxBytes = defaultTo(options?.maxBytes, DEFAULT_MAX_CACHE_BYTES)
  }

  async get(key: string): Promise<Uint8Array | undefined> {
    const cache = await this.#open()
    const response = await cache.match(sliceCacheUrl(key))
    if (isNil(response)) {
      return void 0
    }
    const bytes = new Uint8Array(await response.arrayBuffer())
    await this.#touchIndex({ cache, key, byteLength: bytes.byteLength })
    return bytes
  }

  async set(entry: SoundBankCacheEntry): Promise<void> {
    if (this.#maxBytes > 0 && entry.bytes.byteLength > this.#maxBytes) {
      return
    }
    const cache = await this.#open()
    const body = entry.bytes.slice()
    await cache.put(
      sliceCacheUrl(entry.key),
      new Response(body, {
        headers: {
          "Content-Type": "application/octet-stream",
        },
      }),
    )
    await this.#touchIndex({ cache, key: entry.key, byteLength: body.byteLength })
    await this.#evictIfNeeded({ cache, protectedKey: entry.key })
  }

  async delete(key: string): Promise<void> {
    const cache = await this.#open()
    await cache.delete(sliceCacheUrl(key))
    const records = await this.#readIndex(cache)
    const filtered = records.filter((r) => r.key !== key)
    await this.#writeIndex({ cache, records: filtered })
  }

  async clear(): Promise<void> {
    await globalThis.caches.delete(this.#cacheName)
  }

  #open(): Promise<Cache> {
    return globalThis.caches.open(this.#cacheName)
  }

  async #readIndex(cache: Cache): Promise<CacheIndexRecord[]> {
    const res = await cache.match(CACHE_INDEX_URL)
    if (isNil(res)) {
      return []
    }
    try {
      const parsed = (await res.json()) as CacheIndexRecord[]
      return Array.isArray(parsed) ? parsed : []
    } catch {
      return []
    }
  }

  async #writeIndex(args: { cache: Cache; records: CacheIndexRecord[] }): Promise<void> {
    await args.cache.put(
      CACHE_INDEX_URL,
      new Response(JSON.stringify(args.records), {
        headers: { "Content-Type": "application/json" },
      }),
    )
  }

  async #touchIndex(args: { cache: Cache; key: string; byteLength: number }): Promise<void> {
    const records = await this.#readIndex(args.cache)
    const now = Date.now()
    let isFound = false
    for (const rec of records) {
      if (rec.key === args.key) {
        rec.bytes = args.byteLength
        rec.lastUsedAt = now
        isFound = true
        break
      }
    }
    if (!isFound) {
      records.push({ key: args.key, bytes: args.byteLength, lastUsedAt: now })
    }
    await this.#writeIndex({ cache: args.cache, records })
  }

  async #evictIfNeeded(args: { cache: Cache; protectedKey: string }): Promise<void> {
    if (this.#maxBytes <= 0) {
      return
    }
    const records = await this.#readIndex(args.cache)
    let total = 0
    for (const rec of records) {
      total += rec.bytes
    }
    if (total <= this.#maxBytes) {
      return
    }

    const sorted = sortByLastUsedAsc(records)
    const kept: CacheIndexRecord[] = []
    for (const rec of sorted) {
      if (total > this.#maxBytes && rec.key !== args.protectedKey) {
        await args.cache.delete(sliceCacheUrl(rec.key))
        total -= rec.bytes
      } else {
        kept.push(rec)
      }
    }
    await this.#writeIndex({ cache: args.cache, records: kept })
  }
}

interface IdbSliceRecord {
  key: string
  bytes: ArrayBuffer
  size: number
  lastUsedAt: number
}

const IDB_STORE = "slices"

/**
 * IndexedDB persistent SoundBank cache with byte-budget LRU eviction.
 */
export class IndexedDbSoundBankCache implements SoundBankCache {
  readonly name = "indexeddb"
  readonly #dbName: string
  readonly #maxBytes: number

  constructor(options?: SoundBankCacheOptions) {
    this.#dbName = defaultTo(options?.cacheName, DEFAULT_CACHE_NAME)
    this.#maxBytes = defaultTo(options?.maxBytes, DEFAULT_MAX_CACHE_BYTES)
  }

  async get(key: string): Promise<Uint8Array | undefined> {
    const db = await this.#openDb()
    try {
      const rec = await this.#getRecord({ db, key })
      if (isNil(rec)) {
        return void 0
      }
      rec.lastUsedAt = Date.now()
      await this.#putRecord({ db, rec })
      return new Uint8Array(rec.bytes.slice(0))
    } finally {
      db.close()
    }
  }

  async set(entry: SoundBankCacheEntry): Promise<void> {
    if (this.#maxBytes > 0 && entry.bytes.byteLength > this.#maxBytes) {
      return
    }
    const db = await this.#openDb()
    try {
      const copy = entry.bytes.slice()
      await this.#putRecord({
        db,
        rec: {
          key: entry.key,
          bytes: copy.buffer,
          size: copy.byteLength,
          lastUsedAt: Date.now(),
        },
      })
      await this.#evictIfNeeded({ db, protectedKey: entry.key })
    } finally {
      db.close()
    }
  }

  async delete(key: string): Promise<void> {
    const db = await this.#openDb()
    try {
      const deferred = createDeferred<void>()
      const tx = db.transaction(IDB_STORE, "readwrite")
      tx.objectStore(IDB_STORE).delete(key)
      tx.oncomplete = () => deferred.resolve(void 0)
      tx.onerror = () => deferred.reject(new Error("IndexedDB delete failed"))
      await deferred.promise
    } finally {
      db.close()
    }
  }

  async clear(): Promise<void> {
    const db = await this.#openDb()
    try {
      const deferred = createDeferred<void>()
      const tx = db.transaction(IDB_STORE, "readwrite")
      tx.objectStore(IDB_STORE).clear()
      tx.oncomplete = () => deferred.resolve(void 0)
      tx.onerror = () => deferred.reject(new Error("IndexedDB clear failed"))
      await deferred.promise
    } finally {
      db.close()
    }
  }

  #openDb(): Promise<IDBDatabase> {
    const deferred = createDeferred<IDBDatabase>()
    const request = globalThis.indexedDB.open(this.#dbName, 1)
    request.onupgradeneeded = () => {
      const db = request.result
      if (!db.objectStoreNames.contains(IDB_STORE)) {
        db.createObjectStore(IDB_STORE, { keyPath: "key" })
      }
    }
    request.onsuccess = () => deferred.resolve(request.result)
    request.onerror = () => deferred.reject(new Error("IndexedDB open failed"))
    return deferred.promise
  }

  #getRecord(args: { db: IDBDatabase; key: string }): Promise<IdbSliceRecord | undefined> {
    const deferred = createDeferred<IdbSliceRecord | undefined>()
    const tx = args.db.transaction(IDB_STORE, "readonly")
    const req = tx.objectStore(IDB_STORE).get(args.key)
    req.onsuccess = () => deferred.resolve(req.result as IdbSliceRecord | undefined)
    req.onerror = () => deferred.reject(new Error("IndexedDB get failed"))
    return deferred.promise
  }

  #putRecord(args: { db: IDBDatabase; rec: IdbSliceRecord }): Promise<void> {
    const deferred = createDeferred<void>()
    const tx = args.db.transaction(IDB_STORE, "readwrite")
    tx.objectStore(IDB_STORE).put(args.rec)
    tx.oncomplete = () => deferred.resolve(void 0)
    tx.onerror = () => deferred.reject(new Error("IndexedDB put failed"))
    return deferred.promise
  }

  async #evictIfNeeded(args: { db: IDBDatabase; protectedKey: string }): Promise<void> {
    if (this.#maxBytes <= 0) {
      return
    }
    const allDeferred = createDeferred<IdbSliceRecord[]>()
    const tx = args.db.transaction(IDB_STORE, "readwrite")
    const store = tx.objectStore(IDB_STORE)
    const req = store.getAll()
    req.onsuccess = () => allDeferred.resolve(req.result as IdbSliceRecord[])
    req.onerror = () => allDeferred.reject(new Error("IndexedDB getAll failed"))
    const all = await allDeferred.promise

    let total = 0
    for (const rec of all) {
      total += rec.size
    }
    if (total <= this.#maxBytes) {
      return
    }

    const sorted = sortByLastUsedAsc(all)
    const evictTx = args.db.transaction(IDB_STORE, "readwrite")
    const evictStore = evictTx.objectStore(IDB_STORE)
    for (const rec of sorted) {
      if (total <= this.#maxBytes) {
        break
      }
      if (rec.key === args.protectedKey) {
        continue
      }
      evictStore.delete(rec.key)
      total -= rec.size
    }
  }
}

/**
 * Selects the best persistent SoundBank cache available in the current runtime:
 *   Browser Cache API -> IndexedDB -> In-memory LRU fallback.
 */
export function createDefaultSoundBankCache(options?: SoundBankCacheOptions): SoundBankCache {
  if (has(globalThis, "caches")) {
    const cachesObj = Reflect.get(globalThis, "caches")
    if (isNotNil(cachesObj) && has(cachesObj, "open") && isFunction(Reflect.get(cachesObj, "open"))) {
      return new BrowserCacheApiSoundBankCache(options)
    }
  }
  if (has(globalThis, "indexedDB")) {
    const idbObj = Reflect.get(globalThis, "indexedDB")
    if (isNotNil(idbObj) && has(idbObj, "open") && isFunction(Reflect.get(idbObj, "open"))) {
      return new IndexedDbSoundBankCache(options)
    }
  }
  return new MemorySoundBankCache(options)
}

function sortByLastUsedAsc<T extends { lastUsedAt: number }>(items: readonly T[]): T[] {
  const sorted = [...items]
  for (let i = 0; i < sorted.length; i += 1) {
    let minIdx = i
    for (let j = i + 1; j < sorted.length; j += 1) {
      const cur = sorted[j]
      const best = sorted[minIdx]
      if (isNotNil(cur) && isNotNil(best) && cur.lastUsedAt < best.lastUsedAt) {
        minIdx = j
      }
    }
    if (minIdx !== i) {
      const tmp = sorted[i]
      const swapped = sorted[minIdx]
      if (isNotNil(tmp) && isNotNil(swapped)) {
        sorted[i] = swapped
        sorted[minIdx] = tmp
      }
    }
  }
  return sorted
}
