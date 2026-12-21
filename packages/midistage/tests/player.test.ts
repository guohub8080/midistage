import fs from "node:fs"
import path from "node:path"
import { fileURLToPath } from "node:url"
import { defaultTo, has } from "es-toolkit/compat"
import { describe, expect, it, vi } from "vitest"

import {
  BUILTIN_SYNTH_IDS,
  BUILTIN_SYNTH_PRESETS,
  computeSha256Hex,
  computeSha256HexSync,
  createPlayer,
  createSoundFontLibrary,
  decodeMidiMessage,
  decodePackedMidiOutBatch,
  isBuiltinSynthId,
  isTauriRuntime,
  MemorySoundBankCache,
  SplitManifestSoundBankProvider,
} from "../src/index.js"
import { createWebPlayer, SilentClockBackend } from "../src/web/index.js"
import type {
  PlaybackScore,
  SoundAssetPreloadProgress,
  SoundFontSlotTarget,
  TauriInvokeFn,
  TauriInvokeOptions,
} from "../src/types.js"

const sampleScore: PlaybackScore = {
  ppqn: 480,
  timeSignatures: [{ tick: 0, numerator: 4, denominator: 4 }],
  tempoEvents: [{ tick: 0, bpm: 120, curve: "step" }],
  tracks: [
    {
      id: "piano",
      name: "Piano",
      defaultChannel: 0,
      defaultBank: 0,
      defaultProgram: 0,
      notes: [
        {
          startTick: 0,
          durationTicks: 480,
          pitch: 60,
          velocity: 100,
          noteId: "n1",
          measureId: "m1",
        },
        {
          startTick: 480,
          durationTicks: 480,
          pitch: 64,
          velocity: 100,
          noteId: "n2",
          measureId: "m1",
        },
      ],
    },
  ],
}

describe("midistage runtime and capability fallback", () => {
  it("detects Tauri runtime safely without @tauri-apps imports", () => {
    expect(isTauriRuntime()).toBe(false)
    Reflect.set(globalThis, "__TAURI_INTERNALS__", { version: 2 })
    try {
      expect(isTauriRuntime()).toBe(true)
    } finally {
      Reflect.deleteProperty(globalThis, "__TAURI_INTERNALS__")
    }
    expect(isTauriRuntime()).toBe(false)
  })

  it("falls back cleanly to silent-clock and none MIDI in headless Node with full diagnostics", async () => {
    const player = await createPlayer()
    const caps = player.getCapabilities()

    expect(caps.audio.activeBackend).toBe("silent-clock")
    expect(caps.audio.attempts.map((a) => a.backend)).toEqual([
      "tauri-native",
      "web-wasm-worklet",
      "silent-clock",
    ])
    expect(caps.audio.attempts[0]?.isOk).toBe(false)
    expect(caps.audio.attempts[1]?.isOk).toBe(false)
    expect(caps.audio.attempts[2]?.isOk).toBe(true)

    expect(caps.midi.activeBackend).toBe("none")
    expect(caps.midi.attempts.length).toBeGreaterThanOrEqual(2)

    const summary = await player.loadScore(sampleScore)
    expect(summary.durationTicks).toBe(960)
    expect(summary.durationSeconds).toBeCloseTo(1.0, 5)

    await player.seekBarBeat({ bar: 1, beat: 2 })
    const snap = await player.getPlayhead()
    expect(snap.tick).toBe(480)
    expect(snap.bar).toBe(1)
    expect(snap.beat).toBe(2)

    await player.dispose()
  })

  it("supports createWebPlayer independently without Tauri attempts", async () => {
    const player = await createWebPlayer()
    const caps = player.getCapabilities()
    expect(caps.audio.attempts.some((a) => a.backend === "tauri-native")).toBe(false)
    expect(caps.audio.activeBackend).toBe("silent-clock")
    await player.dispose()
  })

  it("drives SilentClockBackend loop and speed ratio cleanly", async () => {
    const clock = new SilentClockBackend()
    await clock.loadScore(sampleScore)
    await clock.setLoopRange({ startTick: 0, endTick: 480 })
    await clock.setSpeedRatio(2.0)
    await clock.seekTick(240)
    const snap = await clock.getPlayhead()
    expect(snap.isLoopEnabled).toBe(true)
    expect(snap.speedRatio).toBe(2.0)
    expect(snap.tick).toBe(240)
    await clock.dispose()
  })

  it("lazily hydrates only requiredPrograms via SplitManifestSoundBankProvider", async () => {
    const requestedUrls: string[] = []
    const mountedSlots: SoundFontSlotTarget[] = []

    const mockFetch = async (input: string | URL | Request): Promise<Response> => {
      const url = String(input)
      requestedUrls.push(url)
      if (url.endsWith("manifest.json")) {
        return new Response(
          JSON.stringify({
            version: 1,
            entries: [
              { bank: 0, program: 0, file: "0-0-piano.sf2" },
              { bank: 0, program: 40, file: "0-40-violin.sf2" },
              { bank: 128, program: 0, file: "128-0-drums.sf2" },
            ],
          }),
          { status: 200 },
        )
      }
      return new Response(new Uint8Array([0x52, 0x49, 0x46, 0x46]), { status: 200 })
    }

    const provider = new SplitManifestSoundBankProvider({
      manifestUrl: "https://cdn.example.com/sf2/manifest.json",
      fetcher: mockFetch as typeof fetch,
    })

    await provider.hydrate({
      requiredPrograms: [
        { bank: 0, program: 0, minNote: 60, maxNote: 72 },
        { bank: 128, program: 0, minNote: 36, maxNote: 42 },
      ],
      loadFullSoundFont: async () => void 0,
      loadSoundFontSlot: async (slot) => {
        mountedSlots.push(slot)
      },
    })

    // Violin (0:40) was NOT required, so it must NOT be fetched.
    expect(requestedUrls).toEqual([
      "https://cdn.example.com/sf2/manifest.json",
      "https://cdn.example.com/sf2/0-0-piano.sf2",
      "https://cdn.example.com/sf2/128-0-drums.sf2",
    ])
    expect(mountedSlots.map((s) => `${s.bank}:${s.program}`)).toEqual(["0:0", "128:0"])
  })

  it("reuses shared instruments across 20 scores with zero repeat network fetches via 3-tier cache", async () => {
    let sliceFetchCount = 0
    const sharedCache = new MemorySoundBankCache({ maxBytes: 1024 * 1024 })
    const mockFetch = async (input: string | URL | Request): Promise<Response> => {
      const url = String(input)
      if (url.endsWith("manifest.json")) {
        return new Response(
          JSON.stringify({
            version: 1,
            entries: [
              {
                bank: 0,
                program: 0,
                file: "bank000-prog000.deadbeef.sf2",
                sha256: "deadbeef00000000000000000000000000000000000000000000000000000000",
              },
              {
                bank: 128,
                program: 0,
                file: "bank128-prog000.cafebabe.sf2",
                sha256: "cafebabe00000000000000000000000000000000000000000000000000000000",
              },
            ],
          }),
          { status: 200 },
        )
      }
      sliceFetchCount += 1
      return new Response(new Uint8Array([0x52, 0x49, 0x46, 0x46, 1, 2, 3, 4]), { status: 200 })
    }

    // Score 1: cold start -> fetches Piano (0:0) + Drums (128:0) once from CDN.
    const liveRamSlots = new Set<string>()
    const provider1 = new SplitManifestSoundBankProvider({
      manifestUrl: "https://cdn.example.com/sf2/manifest.json",
      fetcher: mockFetch as typeof fetch,
      cache: sharedCache,
    })
    const makeCtx = () => ({
      requiredPrograms: [
        { bank: 0, program: 0, minNote: 60, maxNote: 72 },
        { bank: 128, program: 0, minNote: 36, maxNote: 42 },
      ],
      loadFullSoundFont: async () => void 0,
      loadSoundFontSlot: async (slot: SoundFontSlotTarget) => {
        liveRamSlots.add(`${slot.bank}:${slot.program}`)
      },
      getSlotStats: async () => ({
        sf2SlotCount: liveRamSlots.size,
        sampleSlotCount: 0,
        approxBytes: 0,
        maxSlotCount: 16,
        maxSlotBytes: 64 * 1024 * 1024,
        evictedCount: 0,
        loadedSlots: Array.from(liveRamSlots).map((k) => {
          const [b, p] = k.split(":")
          return { bank: Number(b), program: Number(p), kind: "sf2", approxBytes: 8 }
        }),
      }),
    })

    await provider1.hydrate(makeCtx())
    expect(sliceFetchCount).toBe(2)
    expect(provider1.getStats()).toEqual({ ramHits: 0, cacheHits: 0, networkFetches: 2 })

    // Scores 2..11 on the same player: 100% L1 Engine RAM hits (0 disk, 0 network).
    for (let i = 0; i < 10; i += 1) {
      await provider1.hydrate(makeCtx())
    }
    expect(sliceFetchCount).toBe(2)
    expect(provider1.getStats().ramHits).toBe(20)

    // Scores 12..20 after page reload / LRU eviction (new provider + empty RAM): 100% L2 cache hits (0 network!).
    liveRamSlots.clear()
    const provider2 = new SplitManifestSoundBankProvider({
      manifestUrl: "https://cdn.example.com/sf2/manifest.json",
      fetcher: mockFetch as typeof fetch,
      cache: sharedCache,
    })
    await provider2.hydrate(makeCtx())
    expect(sliceFetchCount).toBe(2)
    expect(provider2.getStats()).toEqual({ ramHits: 0, cacheHits: 2, networkFetches: 0 })
  })

  it("evicts oldest entries from MemorySoundBankCache when byte budget is exceeded", async () => {
    const cache = new MemorySoundBankCache({ maxBytes: 10 })
    await cache.set({ key: "a", bytes: new Uint8Array(6) })
    await cache.set({ key: "b", bytes: new Uint8Array(4) })
    // Touch "a" so "b" becomes least recently used.
    expect(await cache.get("a")).toBeDefined()
    await cache.set({ key: "c", bytes: new Uint8Array(4) })

    expect(await cache.get("a")).toBeDefined()
    expect(await cache.get("c")).toBeDefined()
    expect(await cache.get("b")).toBeUndefined()
    expect(cache.getTotalBytes()).toBe(10)
  })

  it("registers named SoundFont & Sampler IDs, auto-hydrates tracks on loadScore, and shares across players", async () => {
    let cdnFetchCount = 0
    const cache = new MemorySoundBankCache({ maxBytes: 1024 * 1024 })
    const resolvedInputs: string[] = []

    const mockFetch = async (input: string | URL | Request): Promise<Response> => {
      const url = String(input)
      cdnFetchCount += 1
      if (url.startsWith("blob:")) {
        return new Response(new Uint8Array([0x52, 0x49, 0x46, 0x46, 9, 9]), { status: 200 })
      }
      return new Response(new Uint8Array([0x52, 0x49, 0x46, 0x46, 1, 2, 3, 4]), { status: 200 })
    }

    const sharedLibrary = createSoundFontLibrary({
      cache,
      fetcher: mockFetch as typeof fetch,
      resolveAssetUrl: (input) => {
        const raw = input instanceof URL ? input.toString() : input
        resolvedInputs.push(raw)
        if (raw.startsWith("http://") || raw.startsWith("https://") || raw.startsWith("blob:")) {
          return raw
        }
        return `https://book.example.com/books/demo/${raw.replace(/^\.?\//, "")}`
      },
      sources: [
        {
          id: "guohub/steinway-d",
          url: "./assets/steinway.sf2",
          sha256: "aaaa000000000000000000000000000000000000000000000000000000000001",
        },
        {
          id: "guohub/guzheng-solo",
          kind: "sample",
          pcm: new Int16Array([0, 12000, -12000, 0]),
          sampleRate: 48_000,
          channels: 1,
          sampleConfig: { rootPitch: 60 },
        },
      ],
    })

    const player1 = await createWebPlayer({ soundFontLibrary: sharedLibrary })
    const player2 = await createWebPlayer({ soundFontLibrary: sharedLibrary })

    const mixedScore: PlaybackScore = {
      ppqn: 480,
      timeSignatures: [{ tick: 0, numerator: 4, denominator: 4 }],
      tempoEvents: [{ tick: 0, bpm: 120, curve: "step" }],
      tracks: [
        {
          id: "piano-track",
          name: "Piano",
          defaultChannel: 0,
          soundFontId: "guohub/steinway-d",
          notes: [{ startTick: 0, durationTicks: 480, pitch: 60, velocity: 100 }],
        },
        {
          id: "guzheng-track",
          name: "Guzheng",
          defaultChannel: 1,
          soundFontId: "guohub/guzheng-solo",
          notes: [{ startTick: 0, durationTicks: 480, pitch: 67, velocity: 95 }],
        },
        {
          id: "unregistered-track",
          name: "Fallback",
          defaultChannel: 2,
          soundFontId: "vendor/not-loaded-yet",
          notes: [{ startTick: 0, durationTicks: 480, pitch: 72, velocity: 90 }],
        },
      ],
    }

    // Player 1 auto-hydrates both the named SF2 (via resolveAssetUrl) and the named Sampler!
    const summary1 = await player1.loadScore(mixedScore)
    expect(summary1.requiredSoundFonts).toEqual([
      "guohub/guzheng-solo",
      "guohub/steinway-d",
      "vendor/not-loaded-yet",
    ])
    expect(summary1.missingSoundFonts).toEqual(["vendor/not-loaded-yet"])
    expect(await player1.hasSoundFont("guohub/steinway-d")).toBe(true)
    expect(await player1.hasSoundFont("guohub/guzheng-solo")).toBe(true)
    expect(cdnFetchCount).toBe(1)
    expect(resolvedInputs).toContain("./assets/steinway.sf2")

    // Player 2 shares the same SoundFontLibrary -> zero additional network fetches!
    const summary2 = await player2.loadScore(mixedScore)
    expect(summary2.missingSoundFonts).toEqual(["vendor/not-loaded-yet"])
    expect(cdnFetchCount).toBe(1)
    expect(sharedLibrary.getStats().cacheHits).toBeGreaterThanOrEqual(1)

    // ExPubBook encrypted asset safety: blob: URLs must NEVER be persisted into SoundBankCache.
    await player1.loadSoundFont({
      id: "book/encrypted-harp",
      url: "blob:https://book.example.com/ephemeral-decrypted-harp",
      sha256: "bbbb000000000000000000000000000000000000000000000000000000000002",
    })
    expect(await player1.hasSoundFont("book/encrypted-harp")).toBe(true)
    expect(await cache.get("sha256:bbbb000000000000000000000000000000000000000000000000000000000002")).toBeUndefined()

    const listed = await player1.listSoundFonts()
    expect(listed.map((item) => item.id).sort()).toEqual([
      "book/encrypted-harp",
      "guohub/guzheng-solo",
      "guohub/steinway-d",
    ])

    await player1.unregisterSoundFont("guohub/guzheng-solo")
    expect(await player1.hasSoundFont("guohub/guzheng-solo")).toBe(false)

    await player1.dispose()
    await player2.dispose()
  })

  it("loads SoundAssetManifest, streams preload progress, verifies SHA-256, and reports offline readiness", async () => {
    // 1. Verify both sync pure-TS and async Web Crypto SHA-256 against NIST test vectors.
    const emptyHash = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    const abcHash = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    expect(computeSha256HexSync(new Uint8Array(0))).toBe(emptyHash)
    expect(await computeSha256Hex(new TextEncoder().encode("abc"))).toBe(abcHash)
    expect(computeSha256HexSync(new TextEncoder().encode("abc"))).toBe(abcHash)

    const pianoBytes = new Uint8Array([0x52, 0x49, 0x46, 0x46, 10, 20, 30, 40, 50, 60, 70, 80])
    const guzhengWavBytes = new Uint8Array([0x52, 0x49, 0x46, 0x46, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10])
    const pianoSha = computeSha256HexSync(pianoBytes)
    const guzhengSha = computeSha256HexSync(guzhengWavBytes)

    let networkCalls = 0
    const cache = new MemorySoundBankCache({ maxBytes: 1024 * 1024 })

    const makeStreamResponse = (bytes: Uint8Array): Response => {
      const half = Math.floor(bytes.byteLength / 2)
      const stream = new ReadableStream<Uint8Array>({
        start(controller) {
          controller.enqueue(bytes.slice(0, half))
          controller.enqueue(bytes.slice(half))
          controller.close()
        },
      })
      return new Response(stream, {
        status: 200,
        headers: { "content-length": String(bytes.byteLength) },
      })
    }

    const mockFetch = async (input: string | URL | Request): Promise<Response> => {
      const url = String(input)
      if (url === "https://book.example.com/books/piano-101/assets/soundfonts.json") {
        return new Response(
          JSON.stringify({
            version: 1,
            entries: [
              {
                id: "guohub/steinway-d",
                file: "steinway.sf2",
                sha256: pianoSha,
                sizeBytes: pianoBytes.byteLength,
                label: "Steinway Model D",
              },
              {
                id: "guohub/guzheng-solo",
                kind: "sample",
                file: "guzheng-c4.wav",
                sha256: guzhengSha,
                sizeBytes: guzhengWavBytes.byteLength,
                label: "Guzheng Solo",
                sampleConfig: { rootPitch: 60 },
              },
            ],
          }),
          { status: 200 },
        )
      }
      networkCalls += 1
      if (url === "https://book.example.com/books/piano-101/assets/steinway.sf2") {
        return makeStreamResponse(pianoBytes)
      }
      if (url === "https://book.example.com/books/piano-101/assets/guzheng-c4.wav") {
        return makeStreamResponse(guzhengWavBytes)
      }
      return new Response("not found", { status: 404 })
    }

    const resolveBookAsset = (input: string | URL): string => {
      const raw = input instanceof URL ? input.toString() : input
      if (raw.startsWith("http://") || raw.startsWith("https://") || raw.startsWith("blob:")) {
        return raw
      }
      return `https://book.example.com/books/piano-101/${raw.replace(/^\.?\//, "")}`
    }

    const library = createSoundFontLibrary({
      cache,
      fetcher: mockFetch as typeof fetch,
      resolveAssetUrl: resolveBookAsset,
    })
    const player = await createWebPlayer({ soundFontLibrary: library })

    const registered = await player.loadSoundFontManifest("./assets/soundfonts.json")
    expect(registered.map((s) => s.id)).toEqual(["guohub/steinway-d", "guohub/guzheng-solo"])

    // Before preload: offline inspection reports 0 cached, 2 missing, 0 network requests!
    const before = await player.inspectSoundFontsOffline()
    expect(before.isFullyReady).toBe(false)
    expect(before.cachedCount).toBe(0)
    expect(before.missingCount).toBe(2)
    expect(before.missingBytes).toBe(pianoBytes.byteLength + guzhengWavBytes.byteLength)
    expect(networkCalls).toBe(0)

    // Preload concurrently with streaming byte-level progress and engine warming.
    const progressEvents: SoundAssetPreloadProgress[] = []
    const report = await player.preloadSoundFonts({
      concurrency: 2,
      onProgress: (p) => {
        progressEvents.push(p)
      },
    })
    expect(report.totalCount).toBe(2)
    expect(report.succeededCount).toBe(2)
    expect(report.failedCount).toBe(0)
    expect(report.networkFetchCount).toBe(2)
    expect(report.totalBytes).toBe(pianoBytes.byteLength + guzhengWavBytes.byteLength)
    expect(progressEvents.some((e) => e.status === "downloading")).toBe(true)
    expect(progressEvents.some((e) => e.status === "warming")).toBe(true)
    expect(progressEvents[progressEvents.length - 1]?.ratio).toBe(1)
    expect(await player.hasSoundFont("guohub/steinway-d")).toBe(true)
    expect(await player.hasSoundFont("guohub/guzheng-solo")).toBe(true)

    // After preload: offline inspection reports 100% ready with 0 additional network calls.
    const after = await player.inspectSoundFontsOffline()
    expect(after.isFullyReady).toBe(true)
    expect(after.cachedCount).toBe(2)
    expect(after.missingCount).toBe(0)
    expect(after.cachedBytes).toBe(pianoBytes.byteLength + guzhengWavBytes.byteLength)

    // Second player sharing cache preloads with 100% cache hits and 0 network fetches!
    const library2 = createSoundFontLibrary({
      cache,
      fetcher: mockFetch as typeof fetch,
      resolveAssetUrl: resolveBookAsset,
    })
    const player2 = await createWebPlayer({ soundFontLibrary: library2 })
    await player2.loadSoundFontManifest("./assets/soundfonts.json")
    const report2 = await player2.preloadSoundFonts()
    expect(report2.cacheHitCount).toBe(2)
    expect(report2.networkFetchCount).toBe(0)
    expect(networkCalls).toBe(2)

    await player.dispose()
    await player2.dispose()
  })

  it("rejects tampered bytes on SHA-256 mismatch without poisoning cache and respects AbortSignal", async () => {
    const cache = new MemorySoundBankCache({ maxBytes: 1024 * 1024 })
    const mockFetch = async (): Promise<Response> =>
      new Response(new Uint8Array([1, 2, 3, 4]), { status: 200 })

    const library = createSoundFontLibrary({
      cache,
      fetcher: mockFetch as typeof fetch,
    })
    library.registerManifest({
      version: 1,
      entries: [
        {
          id: "guohub/corrupted-sf2",
          url: "https://cdn.example.com/corrupted.sf2",
          sha256: "0000000000000000000000000000000000000000000000000000000000000000",
        },
      ],
    })

    const badReport = await library.preload()
    expect(badReport.failedCount).toBe(1)
    expect(badReport.items[0]?.isOk).toBe(false)
    expect(badReport.items[0]?.error).toContain("SHA-256 mismatch")

    // Corrupted payload must NOT be persisted in cache.
    const offline = await library.inspectOfflineStatus()
    expect(offline.cachedCount).toBe(0)
    expect(offline.isFullyReady).toBe(false)

    // Pre-aborted AbortSignal exits cleanly with error status.
    const controller = new AbortController()
    controller.abort()
    const abortedReport = await library.preload({ signal: controller.signal })
    expect(abortedReport.failedCount).toBe(1)
    expect(abortedReport.items[0]?.error).toContain("aborted")
  })

  it("connects directly to Tauri 2 __TAURI_INTERNALS__.invoke with zero @tauri-apps/api and raw binary IPC", async () => {
    const calls: Array<{
      cmd: string
      args: unknown
      headers?: Headers | Record<string, string>
    }> = []

    /* eslint-disable max-params -- Tauri 2 invoke(cmd, args, options) signature */
    const mockTauriInvoke = async <T>(
      cmd: string,
      args?: unknown,
      options?: TauriInvokeOptions,
    ): Promise<T> => {
    /* eslint-enable max-params */
      calls.push({ cmd, args, headers: options?.headers })
      if (cmd === "plugin:midistage|init_audio") {
        return {
          isReady: true,
          sampleRate: 48_000,
          deviceName: "Mock WASAPI Shared",
          attempts: [{ backend: "tauri-native-cpal", isOk: true }],
        } as T
      }
      if (cmd === "plugin:midistage|init_midi") {
        return {
          isReady: true,
          ports: [{ id: "0", index: 0, name: "Mock MIDI Out" }],
          attempts: [{ backend: "tauri-native-midir", isOk: true }],
        } as T
      }
      if (cmd === "plugin:midistage|has_soundfont") {
        return false as T
      }
      if (cmd === "plugin:midistage|register_soundfont_bytes") {
        return {
          id: "国乐/古筝",
          kind: "sf2",
          sha256: "abc",
          approxBytes: 4,
          presetCount: 1,
          isReusedFromCache: false,
        } as T
      }
      if (cmd === "plugin:midistage|register_sample_pcm") {
        return {
          id: "guohub/pluck",
          kind: "sampler",
          sha256: "def",
          approxBytes: 4,
          presetCount: 1,
          isReusedFromCache: false,
        } as T
      }
      if (cmd === "plugin:midistage|load_midi") {
        return {
          ppqn: 480,
          durationTicks: 480,
          durationSeconds: 0.5,
          tracks: [],
          requiredPrograms: [],
          requiredSoundFonts: [],
          missingSoundFonts: [],
        } as T
      }
      return void 0 as T
    }

    Reflect.set(globalThis, "__TAURI_INTERNALS__", { invoke: mockTauriInvoke })
    try {
      const player = await createPlayer()
      const caps = player.getCapabilities()
      expect(caps.audio.activeBackend).toBe("tauri-native")
      expect(caps.midi.activeBackend).toBe("tauri-native")

      // 1. Register SoundFont with Unicode ID -> raw Uint8Array body + percent-encoded UTF-8 header.
      const sf2Payload = new Uint8Array([0x52, 0x49, 0x46, 0x46])
      await player.loadSoundFont({ id: "国乐/古筝", bytes: sf2Payload })
      const sf2Call = calls.find((c) => c.cmd === "plugin:midistage|register_soundfont_bytes")
      expect(sf2Call?.args instanceof Uint8Array).toBe(true)
      expect(Array.from(sf2Call?.args as Uint8Array)).toEqual([0x52, 0x49, 0x46, 0x46])
      const sf2Headers = sf2Call?.headers as Record<string, string> | undefined
      const decodedMeta = JSON.parse(
        decodeURIComponent(defaultTo(sf2Headers?.["x-midistage-meta"], "")),
      ) as { id: string }
      expect(decodedMeta.id).toBe("国乐/古筝")

      // 2. Register PCM sample -> raw little-endian i16 bytes (zero JSON array!).
      await player.loadSoundFont({
        id: "guohub/pluck",
        kind: "sample",
        pcm: new Int16Array([0x0102, -1]),
        sampleRate: 48_000,
        channels: 1,
      })
      const pcmCall = calls.find((c) => c.cmd === "plugin:midistage|register_sample_pcm")
      expect(pcmCall?.args instanceof Uint8Array).toBe(true)
      expect(Array.from(pcmCall?.args as Uint8Array)).toEqual([0x02, 0x01, 0xff, 0xff])

      // 3. Load MIDI -> raw Uint8Array directly.
      await player.loadMidi(new Uint8Array([0x4d, 0x54, 0x68, 0x64]))
      const midiCall = calls.find((c) => c.cmd === "plugin:midistage|load_midi")
      expect(midiCall?.args instanceof Uint8Array).toBe(true)

      await player.dispose()
    } finally {
      Reflect.deleteProperty(globalThis, "__TAURI_INTERNALS__")
    }

    // 4. When Tauri host has NOT installed tauri-plugin-midistage, fall back cleanly with diagnostics.
    Reflect.set(globalThis, "__TAURI_INTERNALS__", {
      invoke: async () => {
        throw new Error("plugin midistage not found")
      },
    })
    try {
      const fallbackPlayer = await createPlayer()
      const caps = fallbackPlayer.getCapabilities()
      expect(caps.audio.activeBackend).toBe("silent-clock")
      expect(caps.audio.attempts[0]?.backend).toBe("tauri-native")
      expect(caps.audio.attempts[0]?.isOk).toBe(false)
      expect(caps.audio.attempts[0]?.reason).toContain("plugin midistage not found")
      await fallbackPlayer.dispose()
    } finally {
      Reflect.deleteProperty(globalThis, "__TAURI_INTERNALS__")
    }

    // 5. Custom tauriInvoke injection works even without window.__TAURI_INTERNALS__ (sandboxed iframe bridge).
    const iframePlayer = await createPlayer({ tauriInvoke: mockTauriInvoke })
    expect(iframePlayer.getCapabilities().audio.activeBackend).toBe("tauri-native")
    await iframePlayer.dispose()
  })

  it("supports local-first -> CDN-fallback layered manifests and SplitManifestSoundBankProvider offline mode", async () => {
    const pianoLocalBytes = new Uint8Array([1, 2, 3, 4])
    const pianoSha = await computeSha256Hex(pianoLocalBytes)
    const clarinetCdnBytes = new Uint8Array([5, 6, 7, 8, 9])
    const clarinetSha = await computeSha256Hex(clarinetCdnBytes)
    const drumLocalBytes = new Uint8Array([10, 11, 12])
    const drumSha = await computeSha256Hex(drumLocalBytes)

    const fetchedUrls: string[] = []
    const mockFetch = (async (input: string | URL) => {
      const url = input instanceof URL ? input.toString() : input
      fetchedUrls.push(url)

      if (url === "/soundfonts/soundfonts.json") {
        return new Response(
          JSON.stringify({
            version: 1,
            entries: [
              {
                id: "expub/piano-upright-kw/0-0-upright-piano-kw",
                kind: "sf2",
                file: "banks/piano-upright-kw/piano.sf3",
                sizeBytes: pianoLocalBytes.byteLength,
                sha256: pianoSha,
              },
            ],
          }),
          { status: 200 },
        )
      }
      if (url === "https://cdn-down.example/soundfonts.json") {
        return new Response("down", { status: 503 })
      }
      if (url === "https://cdn-ok.example/soundfonts.json") {
        return new Response(
          JSON.stringify({
            version: 1,
            entries: [
              {
                id: "expub/piano-upright-kw/0-0-upright-piano-kw",
                kind: "sf2",
                file: "banks/piano-upright-kw/piano.sf3",
                sizeBytes: pianoLocalBytes.byteLength,
                sha256: pianoSha,
              },
              {
                id: "expub/clarinet/0-0-clarinet",
                kind: "sf2",
                file: "banks/clarinet/clarinet.sf3",
                sizeBytes: clarinetCdnBytes.byteLength,
                sha256: clarinetSha,
              },
            ],
          }),
          { status: 200 },
        )
      }
      if (url === "/soundfonts/banks/piano-upright-kw/piano.sf3") {
        return new Response(pianoLocalBytes, { status: 200 })
      }
      if (url === "https://cdn-ok.example/banks/clarinet/clarinet.sf3") {
        // Simulate mirror #1 slice hiccup so mirror #2 fallback takes over automatically!
        return new Response("edge error", { status: 502 })
      }
      if (url === "https://cdn-backup.example/banks/clarinet/clarinet.sf3") {
        return new Response(clarinetCdnBytes, { status: 200 })
      }
      if (url === "/soundfonts/banks/gm-generaluser/manifest.json") {
        return new Response(
          JSON.stringify({
            version: 1,
            entries: [
              {
                bank: 128,
                program: 0,
                file: "drum.sf3",
                sha256: drumSha,
              },
            ],
          }),
          { status: 200 },
        )
      }
      if (url === "/soundfonts/banks/gm-generaluser/drum.sf3") {
        return new Response(drumLocalBytes, { status: 200 })
      }
      return new Response("not found", { status: 404 })
    }) as unknown as typeof fetch

    const attempts: Array<{ url: string; isLocal: boolean; isOk: boolean }> = []
    const lib = createSoundFontLibrary({
      fetcher: mockFetch,
      cache: new MemorySoundBankCache(),
      shouldVerifySha256: true,
    })

    const sources = await lib.loadManifest({
      localManifestUrl: "/soundfonts/soundfonts.json",
      fallbackManifestUrls: [
        "https://cdn-down.example/soundfonts.json",
        "https://cdn-ok.example/soundfonts.json",
        "https://cdn-backup.example/soundfonts.json",
      ],
      onManifestAttempt: (a) => {
        attempts.push({ url: a.url, isLocal: a.isLocal, isOk: a.isOk })
      },
    })

    expect(sources.length).toBe(2)
    expect(attempts).toEqual([
      { url: "/soundfonts/soundfonts.json", isLocal: true, isOk: true },
      { url: "https://cdn-down.example/soundfonts.json", isLocal: false, isOk: false },
      { url: "https://cdn-ok.example/soundfonts.json", isLocal: false, isOk: true },
    ])

    // 1. Locally bundled piano keeps primary root-relative URL and gains CDN fallbacks
    const pianoSrc = lib.get("expub/piano-upright-kw/0-0-upright-piano-kw")
    expect(pianoSrc?.url).toBe("/soundfonts/banks/piano-upright-kw/piano.sf3")
    expect(pianoSrc?.isBundledLocal).toBe(true)
    expect(pianoSrc?.fallbackUrls).toEqual([
      "https://cdn-ok.example/banks/piano-upright-kw/piano.sf3",
      "https://cdn-backup.example/banks/piano-upright-kw/piano.sf3",
    ])

    // 2. Offline status marks bundled local entry ready immediately, unbundled CDN entry missing
    const offlineBefore = await lib.inspectOfflineStatus()
    expect(offlineBefore.cachedCount).toBe(1)
    expect(offlineBefore.missingCount).toBe(1)
    expect(offlineBefore.entries.find((e) => e.id.includes("piano"))?.isBundledLocal).toBe(true)
    expect(offlineBefore.entries.find((e) => e.id.includes("clarinet"))?.isBundledLocal).toBe(false)

    // 3. Piano resolves from local URL; unbundled clarinet falls over from mirror #1 (502) -> mirror #2 (200)
    const resolvedPiano = await lib.resolveBytes(pianoSrc!)
    expect(Array.from(resolvedPiano)).toEqual([1, 2, 3, 4])

    const clarinetSrc = lib.get("expub/clarinet/0-0-clarinet")
    const resolvedClarinet = await lib.resolveBytes(clarinetSrc!)
    expect(Array.from(resolvedClarinet)).toEqual([5, 6, 7, 8, 9])
    expect(fetchedUrls).toContain("/soundfonts/banks/piano-upright-kw/piano.sf3")
    expect(fetchedUrls).toContain("https://cdn-backup.example/banks/clarinet/clarinet.sf3")

    // 4. Fully offline mode: local manifest succeeds while all CDN mirrors fail -> does NOT throw!
    const offlineOnlyLib = createSoundFontLibrary({
      fetcher: mockFetch,
      cache: new MemorySoundBankCache(),
    })
    const offlineSources = await offlineOnlyLib.loadManifest({
      localManifestUrl: "/soundfonts/soundfonts.json",
      fallbackManifestUrls: ["https://cdn-down.example/soundfonts.json"],
    })
    expect(offlineSources.length).toBe(1)
    expect(offlineSources[0]?.isBundledLocal).toBe(true)

    // 5. SplitManifestSoundBankProvider local-first works offline even when fallback CDN is down
    const mounted: Array<{ bank: number; program: number; bytes: Uint8Array }> = []
    const splitProvider = new SplitManifestSoundBankProvider({
      localManifestUrl: "/soundfonts/banks/gm-generaluser/manifest.json",
      fallbackManifestUrls: ["https://cdn-down.example/banks/gm-generaluser/manifest.json"],
      fetcher: mockFetch,
      cache: new MemorySoundBankCache(),
    })
    await splitProvider.hydrate({
      requiredPrograms: [{ bank: 128, program: 0, minNote: 36, maxNote: 60 }],
      loadFullSoundFont: async () => void 0,
      loadSoundFontSlot: async (slot) => {
        mounted.push(slot)
      },
    })
    expect(mounted.length).toBe(1)
    expect(Array.from(mounted[0]!.bytes)).toEqual([10, 11, 12])
  })

  it("auto-routes Tauri bundle.resources (zero-copy filePath) vs Web localManifestUrl cleanly", async () => {
    const pianoBytes = new Uint8Array([9, 8, 7, 6])
    const erhuBytes = new Uint8Array([4, 3, 2, 1])
    const webFetched: string[] = []
    const tauriCalls: Array<{ cmd: string; args: unknown }> = []
    let shouldFailNativeFile = false

    const mockFetch = (async (input: string | URL) => {
      const url = input instanceof URL ? input.toString() : input
      webFetched.push(url)
      if (url === "/soundfonts/soundfonts.json") {
        return new Response(
          JSON.stringify({
            version: 1,
            entries: [
              { id: "expub/erhu/0-0-erhu", kind: "sf2", file: "banks/erhu/erhu.sf3" },
            ],
          }),
          { status: 200 },
        )
      }
      if (url === "https://cdn.example/soundfonts.json") {
        return new Response(
          JSON.stringify({
            version: 1,
            entries: [
              { id: "expub/erhu/0-0-erhu", kind: "sf2", file: "banks/erhu/erhu.sf3" },
              { id: "expub/piano/0-0-piano", kind: "sf2", file: "banks/piano/piano.sf3" },
            ],
          }),
          { status: 200 },
        )
      }
      if (url === "/soundfonts/banks/erhu/erhu.sf3") {
        return new Response(erhuBytes, { status: 200 })
      }
      if (url === "https://cdn.example/banks/piano/piano.sf3") {
        return new Response(pianoBytes, { status: 200 })
      }
      return new Response("not found", { status: 404 })
    }) as unknown as typeof fetch

    // 1. Pure Web browser: skips `tauriLocal`, hits `localManifestUrl` (web-local) -> CDN cleanly!
    const webAttempts: Array<{ origin?: string; isOk: boolean }> = []
    const webLib = createSoundFontLibrary({ fetcher: mockFetch, cache: new MemorySoundBankCache() })
    await webLib.loadManifest({
      tauriLocal: { baseDir: "resource", manifestPath: "soundfonts/soundfonts.json" },
      localManifestUrl: "/soundfonts/soundfonts.json",
      fallbackManifestUrls: ["https://cdn.example/soundfonts.json"],
      onManifestAttempt: (a) => {
        webAttempts.push({ origin: a.origin, isOk: a.isOk })
      },
    })
    expect(webAttempts).toEqual([
      { origin: "web-local", isOk: true },
      { origin: "cdn", isOk: true },
    ])
    expect(webLib.get("expub/erhu/0-0-erhu")?.url).toBe("/soundfonts/banks/erhu/erhu.sf3")
    expect(webLib.get("expub/erhu/0-0-erhu")?.filePath).toBeUndefined()

    // 2. Tauri 2 native runtime: hits `plugin:midistage|resolve_soundfont_manifest` FIRST,
    //    registers bundled SoundFont directly via `register_soundfont_file` (zero HTTP fetch!),
    //    and falls back to HTTP/CDN bytes if native file fails!
    webFetched.length = 0
    // eslint-disable-next-line max-params -- Tauri 2 invoke(cmd, args) runtime mock
    const mockTauriInvoke = (async (cmd: string, args?: unknown) => {
      tauriCalls.push({ cmd, args })
      if (cmd === "plugin:midistage|init_audio") {
        return { isReady: true, sampleRate: 48_000, attempts: [{ backend: "cpal", isOk: true }] }
      }
      if (cmd === "plugin:midistage|init_midi") {
        return { isReady: false, ports: [], attempts: [] }
      }
      if (cmd === "plugin:midistage|resolve_soundfont_manifest") {
        return {
          manifestPath: "C:\\App\\resources\\soundfonts\\soundfonts.json",
          baseDir: "resource",
          manifest: {
            version: 1,
            entries: [
              { id: "expub/erhu/0-0-erhu", kind: "sf2", file: "banks/erhu/erhu.sf3" },
            ],
          },
          resolvedFiles: {
            "expub/erhu/0-0-erhu": "C:\\App\\resources\\soundfonts\\banks\\erhu\\erhu.sf3",
          },
        }
      }
      if (cmd === "plugin:midistage|has_soundfont") {
        return false
      }
      if (cmd === "plugin:midistage|register_soundfont_file") {
        if (shouldFailNativeFile) {
          throw new Error("simulated missing resource file on disk")
        }
        const payload = args as { id: string; filePath: string }
        return {
          id: payload.id,
          kind: "sf2",
          sha256: "native",
          approxBytes: 1234,
          presetCount: 1,
          isReusedFromCache: false,
        }
      }
      if (cmd === "plugin:midistage|register_soundfont_bytes") {
        return {
          id: "expub/erhu/0-0-erhu",
          kind: "sf2",
          sha256: "fallback-bytes",
          approxBytes: erhuBytes.byteLength,
          presetCount: 1,
          isReusedFromCache: false,
        }
      }
      return void 0
    }) as unknown as TauriInvokeFn

    const tauriLib = createSoundFontLibrary({ fetcher: mockFetch, cache: new MemorySoundBankCache() })
    const tauriPlayer = await createPlayer({
      tauriInvoke: mockTauriInvoke,
      soundFontLibrary: tauriLib,
    })

    const tauriAttempts: Array<{ origin?: string; isOk: boolean }> = []
    await tauriPlayer.loadSoundFontManifest({
      tauriLocal: { baseDir: "resource", manifestPath: "soundfonts/soundfonts.json" },
      localManifestUrl: "/soundfonts/soundfonts.json",
      fallbackManifestUrls: ["https://cdn.example/soundfonts.json"],
      onManifestAttempt: (a) => {
        tauriAttempts.push({ origin: a.origin, isOk: a.isOk })
      },
    })
    expect(tauriAttempts).toEqual([
      { origin: "tauri-native", isOk: true },
      { origin: "web-local", isOk: true },
      { origin: "cdn", isOk: true },
    ])

    const erhuSrc = tauriLib.get("expub/erhu/0-0-erhu")
    expect(erhuSrc?.filePath).toBe("C:\\App\\resources\\soundfonts\\banks\\erhu\\erhu.sf3")
    expect(erhuSrc?.url).toBe("/soundfonts/banks/erhu/erhu.sf3")
    expect(erhuSrc?.fallbackUrls).toEqual(["https://cdn.example/banks/erhu/erhu.sf3"])

    // Load bundled erhu -> hits native zero-copy `register_soundfont_file`, NOT web fetch!
    const nativeInfo = await tauriPlayer.loadSoundFont(erhuSrc!)
    expect(nativeInfo.sha256).toBe("native")
    expect(webFetched).not.toContain("/soundfonts/banks/erhu/erhu.sf3")

    // Simulate missing disk resource -> seamlessly recovers via WebView/CDN bytes!
    shouldFailNativeFile = true
    const recoveredInfo = await tauriPlayer.loadSoundFont(erhuSrc!)
    expect(recoveredInfo.sha256).toBe("fallback-bytes")
    expect(webFetched).toContain("/soundfonts/banks/erhu/erhu.sf3")
    await tauriPlayer.dispose()
  })

  it("supports kind=synth (inline SynthPatch, manifest .synth.json, and Tauri native synth routing)", async () => {
    const patchBytes = new TextEncoder().encode(
      JSON.stringify({
        version: 1,
        name: "Pipa Pluck",
        engine: "pluck",
        pickPosition: 0.14,
        damping: 0.24,
        decay: 0.994,
      }),
    )
    const patchSha = await computeSha256Hex(patchBytes)

    const mockFetch = (async (input: string | URL) => {
      const url = input instanceof URL ? input.toString() : input
      if (url === "https://cdn.example/soundfonts.json") {
        return new Response(
          JSON.stringify({
            version: 1,
            entries: [
              {
                id: "expub/synth/pluck-pipa",
                kind: "synth",
                file: "synths/expub-core/pluck-pipa.synth.json",
                sizeBytes: patchBytes.byteLength,
                sha256: patchSha,
              },
            ],
          }),
          { status: 200 },
        )
      }
      if (url === "https://cdn.example/synths/expub-core/pluck-pipa.synth.json") {
        return new Response(patchBytes, { status: 200 })
      }
      return new Response("not found", { status: 404 })
    }) as unknown as typeof fetch

    // 1. Web / Silent-clock player: inline synthPatch + remote .synth.json manifest
    const lib = createSoundFontLibrary({
      fetcher: mockFetch,
      cache: new MemorySoundBankCache(),
      shouldVerifySha256: true,
    })
    const player = await createWebPlayer({ soundFontLibrary: lib })
    await player.loadSoundFontManifest("https://cdn.example/soundfonts.json")

    const inlineInfo = await player.loadSoundFont({
      id: "local/chip-lead",
      kind: "synth",
      synthPatch: {
        version: 1,
        name: "NES Square",
        engine: "chiptune",
        waveform: "pulse",
        dutyCycle: 0.25,
      },
    })
    expect(inlineInfo.kind).toBe("synth")
    expect(await player.hasSoundFont("local/chip-lead")).toBe(true)

    const offlineInline = await player.inspectSoundFontsOffline(["local/chip-lead"])
    expect(offlineInline.isFullyReady).toBe(true)
    expect(offlineInline.entries[0]?.kind).toBe("synth")

    const summary = await player.loadScore({
      ppqn: 480,
      tracks: [
        {
          id: "t0",
          name: "Pipa",
          soundFontId: "expub/synth/pluck-pipa",
          notes: [{ startTick: 0, durationTicks: 480, pitch: 69, velocity: 100 }],
        },
      ],
    })
    expect(summary.missingSoundFonts).toEqual([])
    expect(await player.hasSoundFont("expub/synth/pluck-pipa")).toBe(true)
    await player.dispose()

    // 2. Tauri 2 native player: inline patch -> register_synth_json, local filePath -> register_synth_file
    const tauriCmds: string[] = []
    // eslint-disable-next-line max-params -- Tauri 2 invoke(cmd, args) runtime mock
    const mockTauri = (async (cmd: string, args?: unknown) => {
      tauriCmds.push(cmd)
      if (cmd === "plugin:midistage|init_audio") {
        return { isReady: true, sampleRate: 48_000, attempts: [{ backend: "cpal", isOk: true }] }
      }
      if (cmd === "plugin:midistage|init_midi") {
        return { isReady: false, ports: [], attempts: [] }
      }
      if (cmd === "plugin:midistage|register_synth_json") {
        const id = has(args, "id") ? String((args as { id: string }).id) : "raw"
        return {
          id,
          kind: "synth",
          sha256: "tauri-synth-json",
          approxBytes: 120,
          presetCount: 1,
          isReusedFromCache: false,
        }
      }
      if (cmd === "plugin:midistage|register_synth_file") {
        const payload = args as { id: string; filePath: string }
        return {
          id: payload.id,
          kind: "synth",
          sha256: "tauri-synth-file",
          approxBytes: 120,
          presetCount: 1,
          isReusedFromCache: false,
        }
      }
      return void 0
    }) as unknown as TauriInvokeFn

    const tauriPlayer = await createPlayer({ tauriInvoke: mockTauri })
    const resInline = await tauriPlayer.loadSoundFont({
      id: "native/fm-chimes",
      kind: "synth",
      synthPatch: { version: 1, engine: "fm", algorithm: "dual_pair" },
    })
    expect(resInline.kind).toBe("synth")
    expect(resInline.sha256).toBe("tauri-synth-json")

    const resFile = await tauriPlayer.loadSoundFont({
      id: "native/pluck-pipa",
      kind: "synth",
      filePath: "C:\\App\\resources\\soundfonts\\synths\\expub-core\\pluck-pipa.synth.json",
    })
    expect(resFile.sha256).toBe("tauri-synth-file")
    expect(tauriCmds).toContain("plugin:midistage|register_synth_json")
    expect(tauriCmds).toContain("plugin:midistage|register_synth_file")
    await tauriPlayer.dispose()
  })

  it("supports Tauri Rust MIDI IN/OUT shortcuts (onMidiIn/onMidiOut), native permissions, and DrumKit synth", async () => {
    const tauriCalls: Array<{ cmd: string; args: unknown }> = []
    const callbacks = new Map<number, (event: { payload?: unknown }) => void>()
    const eventNameToCbId = new Map<string, number>()
    let nextCbId = 100

    // eslint-disable-next-line max-params -- Tauri 2 invoke(cmd, args) runtime mock
    const mockTauriInvoke = (async (cmd: string, args?: unknown) => {
      tauriCalls.push({ cmd, args })
      if (cmd === "plugin:midistage|init_audio") {
        return { isReady: true, sampleRate: 48_000, attempts: [{ backend: "cpal", isOk: true }] }
      }
      if (cmd === "plugin:midistage|init_midi") {
        return { isReady: true, ports: [], attempts: [{ backend: "midir", isOk: true }] }
      }
      if (cmd === "plugin:midistage|list_midi_input_ports") {
        return [{ id: "native-midi-in-0", index: 0, name: "Yamaha P-125 USB" }]
      }
      if (cmd === "plugin:midistage|select_midi_input_port") {
        return "Yamaha P-125 USB"
      }
      if (cmd === "plugin:midistage|register_synth_json") {
        return {
          id: "expub/synth/drum-kit-808",
          kind: "synth",
          sha256: "drum-sha",
          approxBytes: 120,
          presetCount: 1,
          isReusedFromCache: false,
        }
      }
      if (cmd === "plugin:event|listen") {
        const listenArgs = args as { event: string; handler: number }
        eventNameToCbId.set(listenArgs.event, listenArgs.handler)
        return listenArgs.handler
      }
      return void 0
    }) as unknown as TauriInvokeFn

    Reflect.set(globalThis, "__TAURI_INTERNALS__", {
      invoke: mockTauriInvoke,
      transformCallback: (cb: (event: { payload?: unknown }) => void) => {
        const id = nextCbId
        nextCbId += 1
        callbacks.set(id, cb)
        return id
      },
    })

    try {
      const player = await createPlayer()
      expect(await player.getMidiPermissionState()).toBe("native")
      expect(await player.requestMidiAccess()).toEqual({
        state: "native",
        activeBackend: "tauri-native",
        isReady: true,
      })

      await player.loadSoundFont({
        id: "expub/synth/drum-kit-808",
        kind: "synth",
        synthPatch: { version: 1, engine: "drum_kit", punch: 1.2 },
      })
      await player.setLiveSoundFont({ channel: 9, soundFontId: "expub/synth/drum-kit-808" })
      await player.sendLiveMidi({ status: 0x99, data1: 36, data2: 112 })

      const inPorts = await player.listMidiInputPorts()
      expect(inPorts).toEqual([{ id: "native-midi-in-0", index: 0, name: "Yamaha P-125 USB" }])

      const receivedIn: Array<{ kind: string; channel: number; note?: number; velocity?: number }> =
        []
      const offIn = player.onMidiIn((msg) => {
        receivedIn.push({
          kind: msg.kind,
          channel: msg.channel,
          note: msg.note,
          velocity: msg.velocity,
        })
      })
      await player.selectMidiInputPort({ portId: "native-midi-in-0", shouldRouteToAudio: true })

      // Simulate native Rust midir input mirroring event to WebView UI
      const inHandlerId = eventNameToCbId.get("midistage://midi-input")
      callbacks.get(defaultTo(inHandlerId, -1))?.({
        payload: { status: 0x90, data1: 60, data2: 96, timestampMicros: 12_500 },
      })
      expect(receivedIn).toEqual([{ kind: "noteon", channel: 0, note: 60, velocity: 96 }])
      offIn()

      // Subscribe via onMidiOut -> triggers Rust set_observe_midi_output(true) and decodes batch
      const receivedOut: Array<{
        sampleOffset: number
        kind: string
        note?: number
        velocity?: number
      }> = []
      const offOut = player.onMidiOut((msg) => {
        receivedOut.push({
          sampleOffset: msg.sampleOffset,
          kind: msg.kind,
          note: msg.note,
          velocity: msg.velocity,
        })
      })
      const outHandlerId = eventNameToCbId.get("midistage://midi-output")
      callbacks.get(defaultTo(outHandlerId, -1))?.({
        payload: [
          { sampleOffset: 16, status: 0x92, data1: 64, data2: 110 },
          { sampleOffset: 80, status: 0x92, data1: 64, data2: 0 },
        ],
      })
      expect(receivedOut).toEqual([
        { sampleOffset: 16, kind: "noteon", note: 64, velocity: 110 },
        { sampleOffset: 80, kind: "noteoff", note: 64, velocity: 0 },
      ])
      offOut()

      expect(
        tauriCalls.some(
          (c) =>
            c.cmd === "plugin:midistage|set_observe_midi_output" &&
            (c.args as { isEnabled?: boolean })?.isEnabled === true,
        ),
      ).toBe(true)
      expect(
        tauriCalls.some(
          (c) =>
            c.cmd === "plugin:midistage|set_observe_midi_output" &&
            (c.args as { isEnabled?: boolean })?.isEnabled === false,
        ),
      ).toBe(true)
      expect(tauriCalls.some((c) => c.cmd === "plugin:midistage|select_midi_input_port")).toBe(true)
      expect(tauriCalls.some((c) => c.cmd === "plugin:midistage|set_live_soundfont")).toBe(true)
      expect(tauriCalls.some((c) => c.cmd === "plugin:midistage|send_live_midi")).toBe(true)
      await player.dispose()
    } finally {
      Reflect.deleteProperty(globalThis, "__TAURI_INTERNALS__")
    }
  })

  it("defers Web MIDI browser permission prompt by default (lazy), supports requestMidiAccess(), and falls back cleanly on Tauri", async () => {
    // 1. Verify decoded MIDI helpers & packed 8-byte WASM batch unpacking
    expect(decodeMidiMessage({ status: 0x90, data1: 60, data2: 100, timestampMs: 1 })).toMatchObject({
      kind: "noteon",
      channel: 0,
      note: 60,
      velocity: 100,
    })
    expect(decodeMidiMessage({ status: 0x90, data1: 60, data2: 0, timestampMs: 1 })).toMatchObject({
      kind: "noteoff",
      channel: 0,
      note: 60,
      velocity: 0,
    })
    expect(decodeMidiMessage({ status: 0xb2, data1: 64, data2: 127, timestampMs: 1 })).toMatchObject({
      kind: "cc",
      channel: 2,
      controller: 64,
      value: 127,
    })
    expect(decodeMidiMessage({ status: 0xe0, data1: 0, data2: 64, timestampMs: 1 })).toMatchObject({
      kind: "pitchbend",
      channel: 0,
      value: 8192,
    })

    const packedBuf = new ArrayBuffer(16)
    const packedView = new DataView(packedBuf)
    packedView.setUint32(0, 24, true)
    packedView.setUint8(4, 0x91)
    packedView.setUint8(5, 67)
    packedView.setUint8(6, 88)
    packedView.setUint32(8, 96, true)
    packedView.setUint8(12, 0xc1)
    packedView.setUint8(13, 40)
    packedView.setUint8(14, 0)
    const unpacked = decodePackedMidiOutBatch({ buffer: packedBuf, timestampMs: 5 })
    expect(unpacked.map((m) => ({ sampleOffset: m.sampleOffset, kind: m.kind, note: m.note, value: m.value }))).toEqual([
      { sampleOffset: 24, kind: "noteon", note: 67, value: void 0 },
      { sampleOffset: 96, kind: "program", note: void 0, value: 40 },
    ])

    // 2. Mock browser navigator with lazy permission state = "prompt"
    const sentWebMidiOut: number[][] = []
    let mockPermState: "prompt" | "granted" | "denied" = "prompt"
    let requestMidiCalls = 0
    const mockInputPort = {
      id: "web-in-0",
      name: "USB MIDI Controller",
      onmidimessage: null as ((ev: { data?: Uint8Array; timeStamp?: number }) => void) | null,
    }
    const mockOutputPort = {
      id: "web-out-0",
      name: "Roland Digital Piano",
      send: (data: number[] | Uint8Array) => {
        sentWebMidiOut.push(Array.from(data))
      },
    }
    const mockAccess = {
      inputs: { values: () => [mockInputPort].values() },
      outputs: { values: () => [mockOutputPort].values() },
    }
    const mockNavigator = {
      permissions: {
        query: async () => ({ state: mockPermState }),
      },
      requestMIDIAccess: async () => {
        requestMidiCalls += 1
        if (mockPermState === "denied") {
          throw new Error("SecurityError: MIDI permission denied")
        }
        mockPermState = "granted"
        return mockAccess
      },
    }
    vi.stubGlobal("navigator", mockNavigator)

    try {
      // Lazy mode MUST NOT trigger requestMIDIAccess popup on startup when state is "prompt"!
      const webPlayer = await createWebPlayer()
      expect(requestMidiCalls).toBe(0)
      expect(await webPlayer.getMidiPermissionState()).toBe("prompt")
      expect(webPlayer.getCapabilities().midi.activeBackend).toBe("none")

      // Explicit user-gesture requestMidiAccess() requests permission and attaches Web MIDI cleanly
      const grantRes = await webPlayer.requestMidiAccess()
      expect(requestMidiCalls).toBe(1)
      expect(grantRes).toEqual({
        state: "granted",
        activeBackend: "web-midi",
        isReady: true,
      })
      expect(await webPlayer.getMidiPermissionState()).toBe("granted")
      expect(webPlayer.getCapabilities().midi.activeBackend).toBe("web-midi")

      const webInEvents: Array<{ kind: string; note?: number; velocity?: number }> = []
      const offWebIn = webPlayer.onMidiIn((e) => {
        webInEvents.push({ kind: e.kind, note: e.note, velocity: e.velocity })
      })
      await webPlayer.selectMidiInputPort({ portId: "web-in-0", shouldRouteToAudio: true })
      mockInputPort.onmidimessage?.({ data: new Uint8Array([0x90, 72, 105]), timeStamp: 42 })
      expect(webInEvents).toEqual([{ kind: "noteon", note: 72, velocity: 105 }])
      offWebIn()
      await webPlayer.dispose()

      // When permission is ALREADY "granted", startup silently connects with zero prompt!
      const autoGrantedPlayer = await createWebPlayer()
      expect(autoGrantedPlayer.getCapabilities().midi.activeBackend).toBe("web-midi")
      expect(await autoGrantedPlayer.getMidiPermissionState()).toBe("granted")
      await autoGrantedPlayer.dispose()

      // When Tauri native audio succeeds but native midir fails, falls back independently to WebView Web MIDI!
      const tauriCalls: Array<{ cmd: string; args: unknown }> = []
      const callbacks = new Map<number, (event: { payload?: unknown }) => void>()
      const eventNameToCbId = new Map<string, number>()
      let nextCbId = 200
      // eslint-disable-next-line max-params -- Tauri 2 invoke(cmd, args) runtime mock
      const mockTauriInvoke = (async (cmd: string, args?: unknown) => {
        tauriCalls.push({ cmd, args })
        if (cmd === "plugin:midistage|init_audio") {
          return { isReady: true, sampleRate: 48_000, attempts: [{ backend: "cpal", isOk: true }] }
        }
        if (cmd === "plugin:midistage|init_midi") {
          return {
            isReady: false,
            ports: [],
            attempts: [{ backend: "tauri-native-midir", isOk: false, reason: "android_api_below_29" }],
          }
        }
        if (cmd === "plugin:event|listen") {
          const listenArgs = args as { event: string; handler: number }
          eventNameToCbId.set(listenArgs.event, listenArgs.handler)
          return listenArgs.handler
        }
        return void 0
      }) as unknown as TauriInvokeFn

      Reflect.set(globalThis, "__TAURI_INTERNALS__", {
        invoke: mockTauriInvoke,
        transformCallback: (cb: (event: { payload?: unknown }) => void) => {
          const id = nextCbId
          nextCbId += 1
          callbacks.set(id, cb)
          return id
        },
      })
      try {
        const hybridPlayer = await createPlayer()
        const caps = hybridPlayer.getCapabilities()
        expect(caps.audio.activeBackend).toBe("tauri-native")
        expect(caps.midi.activeBackend).toBe("web-midi")
        expect(await hybridPlayer.getMidiPermissionState()).toBe("granted")

        // Web MIDI input routes into Rust `send_live_midi` + fires `onMidiIn`
        const hybridIn: number[] = []
        const offHybridIn = hybridPlayer.onMidiIn((m) => {
          if (m.kind === "noteon") {
            hybridIn.push(defaultTo(m.note, -1))
          }
        })
        await hybridPlayer.selectMidiInputPort({ portId: "web-in-0", shouldRouteToAudio: true })
        mockInputPort.onmidimessage?.({ data: new Uint8Array([0x90, 62, 99]), timeStamp: 10 })
        expect(hybridIn).toEqual([62])
        expect(tauriCalls.some((c) => c.cmd === "plugin:midistage|send_live_midi")).toBe(true)
        offHybridIn()

        // Selecting Web MIDI output enables Rust observe mirroring and forwards batches to Web MIDI output!
        await hybridPlayer.selectMidiPort("web-out-0")
        const outHandlerId = eventNameToCbId.get("midistage://midi-output")
        callbacks.get(defaultTo(outHandlerId, -1))?.({
          payload: [{ sampleOffset: 0, status: 0x90, data1: 65, data2: 100 }],
        })
        expect(sentWebMidiOut).toEqual([[0x90, 65, 100]])
        await hybridPlayer.dispose()
      } finally {
        Reflect.deleteProperty(globalThis, "__TAURI_INTERNALS__")
      }

      // Denied permission returns state: "denied" cleanly without crashing
      mockPermState = "denied"
      const deniedPlayer = await createWebPlayer()
      expect(await deniedPlayer.getMidiPermissionState()).toBe("denied")
      const deniedRes = await deniedPlayer.requestMidiAccess()
      expect(deniedRes.isReady).toBe(false)
      expect(deniedRes.state).toBe("denied")
      await deniedPlayer.dispose()
    } finally {
      vi.unstubAllGlobals()
    }
  })

  it("lets users customize virtual MIDI device display names and input/output port aliases", async () => {
    // 1. Tauri native: createVirtualMidiInput/Output + custom displayName on existing ports
    const tauriCalls: Array<{ cmd: string; args: unknown }> = []
    const callbacks = new Map<number, (event: { payload?: unknown }) => void>()
    const eventNameToCbId = new Map<string, number>()
    let nextCbId = 300

    // eslint-disable-next-line max-params -- Tauri 2 invoke(cmd, args) runtime mock
    const mockTauriInvoke = (async (cmd: string, args?: unknown) => {
      tauriCalls.push({ cmd, args })
      if (cmd === "plugin:midistage|init_audio") {
        return { isReady: true, sampleRate: 48_000, attempts: [{ backend: "cpal", isOk: true }] }
      }
      if (cmd === "plugin:midistage|init_midi") {
        return {
          isReady: true,
          ports: [{ id: "native-midi-0", index: 0, name: "loopMIDI Port" }],
          canCreateVirtualPorts: true,
          attempts: [{ backend: "tauri-native-midir", isOk: true }],
        }
      }
      if (cmd === "plugin:midistage|list_midi_ports") {
        return [{ id: "native-midi-0", index: 0, name: "loopMIDI Port" }]
      }
      if (cmd === "plugin:midistage|list_midi_input_ports") {
        return [{ id: "native-midi-in-0", index: 0, name: "loopMIDI Port" }]
      }
      if (cmd === "plugin:midistage|select_midi_input_port") {
        const payload = args as { displayName?: string }
        return defaultTo(payload.displayName, "loopMIDI Port")
      }
      if (cmd === "plugin:midistage|create_virtual_midi_input") {
        const payload = args as { name?: string; clientName?: string }
        const name = defaultTo(payload.name, "MidiStage In")
        return {
          name,
          clientName: defaultTo(payload.clientName, name),
          direction: "input",
          isVirtual: true,
        }
      }
      if (cmd === "plugin:midistage|create_virtual_midi_output") {
        const payload = args as { name?: string; clientName?: string }
        const name = defaultTo(payload.name, "MidiStage Out")
        return {
          name,
          clientName: defaultTo(payload.clientName, name),
          direction: "output",
          isVirtual: true,
        }
      }
      if (cmd === "plugin:event|listen") {
        const listenArgs = args as { event: string; handler: number }
        eventNameToCbId.set(listenArgs.event, listenArgs.handler)
        return listenArgs.handler
      }
      return void 0
    }) as unknown as TauriInvokeFn

    Reflect.set(globalThis, "__TAURI_INTERNALS__", {
      invoke: mockTauriInvoke,
      transformCallback: (cb: (event: { payload?: unknown }) => void) => {
        const id = nextCbId
        nextCbId += 1
        callbacks.set(id, cb)
        return id
      },
    })

    try {
      const player = await createPlayer()
      expect(player.getCapabilities().midi.canCreateVirtualPorts).toBe(true)

      const receivedIn: Array<{ portName?: string; note?: number }> = []
      const offIn = player.onMidiIn((msg) => {
        receivedIn.push({ portName: msg.portName, note: msg.note })
      })

      const vIn = await player.createVirtualMidiInput({
        name: "我的虚拟钢琴",
        clientName: "ExPubStudio",
        shouldRouteToAudio: true,
      })
      expect(vIn).toEqual({
        name: "我的虚拟钢琴",
        clientName: "ExPubStudio",
        direction: "input",
        isVirtual: true,
      })

      const inHandlerId = eventNameToCbId.get("midistage://midi-input")
      callbacks.get(defaultTo(inHandlerId, -1))?.({
        payload: { status: 0x90, data1: 60, data2: 100, timestampMicros: 1000 },
      })
      expect(receivedIn).toEqual([{ portName: "我的虚拟钢琴", note: 60 }])

      // Switching to an existing virtual port (e.g. Windows loopMIDI) with a custom displayName alias
      await player.selectMidiInputPort({
        portId: "native-midi-in-0",
        displayName: "练琴虚拟通道 A",
      })
      callbacks.get(defaultTo(inHandlerId, -1))?.({
        payload: { status: 0x90, data1: 64, data2: 95, timestampMicros: 2000 },
      })
      expect(receivedIn[1]).toEqual({ portName: "练琴虚拟通道 A", note: 64 })

      // Output port supports both custom displayName and virtual output creation
      await player.selectMidiPort({ portId: "native-midi-0", displayName: "谱面输出通道" })
      const vOut = await player.createVirtualMidiOutput({ name: "我的谱面虚拟输出" })
      expect(vOut).toEqual({
        name: "我的谱面虚拟输出",
        clientName: "我的谱面虚拟输出",
        direction: "output",
        isVirtual: true,
      })
      expect(
        tauriCalls.some(
          (c) =>
            c.cmd === "plugin:midistage|select_midi_port" &&
            (c.args as { displayName?: string })?.displayName === "谱面输出通道",
        ),
      ).toBe(true)

      offIn()
      await player.dispose()
    } finally {
      Reflect.deleteProperty(globalThis, "__TAURI_INTERNALS__")
    }

    // 2. Pure Web: honestly reports canCreateVirtualPorts: false, rejects virtual port creation,
    //    and still supports custom displayName when listening to an existing Web MIDI port!
    const mockInputPort = {
      id: "web-loop-0",
      name: "loopMIDI Port 1",
      onmidimessage: null as ((ev: { data?: Uint8Array; timeStamp?: number }) => void) | null,
    }
    vi.stubGlobal("navigator", {
      permissions: { query: async () => ({ state: "granted" }) },
      requestMIDIAccess: async () => ({
        inputs: { values: () => [mockInputPort].values() },
        outputs: { values: () => [].values() },
      }),
    })
    try {
      const webPlayer = await createWebPlayer()
      expect(webPlayer.getCapabilities().midi.canCreateVirtualPorts).toBe(false)
      await expect(webPlayer.createVirtualMidiInput({ name: "My Virtual" })).rejects.toThrow(
        "virtual_midi_unsupported_in_web_midi",
      )
      await expect(webPlayer.createVirtualMidiOutput({ name: "My Virtual Out" })).rejects.toThrow(
        "virtual_midi_unsupported_in_web_midi",
      )

      const webPortNames: Array<string | undefined> = []
      const offWeb = webPlayer.onMidiIn((m) => {
        webPortNames.push(m.portName)
      })
      await webPlayer.selectMidiInputPort({ portId: "web-loop-0", displayName: "自定义显示名" })
      mockInputPort.onmidimessage?.({ data: new Uint8Array([0x90, 69, 90]), timeStamp: 12 })
      expect(webPortNames).toEqual(["自定义显示名"])
      offWeb()
      await webPlayer.dispose()
    } finally {
      vi.unstubAllGlobals()
    }
  })

  it("exposes 24 zero-config built-in midistage/* synth IDs ready without extra setup", async () => {
    expect(BUILTIN_SYNTH_IDS.length).toBe(24)
    expect(BUILTIN_SYNTH_PRESETS.length).toBe(24)
    expect(isBuiltinSynthId("midistage/piano-physical-grand")).toBe(true)
    expect(isBuiltinSynthId("midistage/drum-kit-808")).toBe(true)
    expect(isBuiltinSynthId("custom/not-builtin")).toBe(false)

    const player = await createWebPlayer()
    expect(await player.hasSoundFont("midistage/piano-physical-grand")).toBe(true)
    expect(await player.hasSoundFont("midistage/violin-bowed-solo")).toBe(true)
    expect(await player.hasSoundFont("midistage/drum-kit-808")).toBe(true)

    const summary = await player.loadScore({
      ppqn: 480,
      tracks: [
        {
          id: "piano",
          soundFontId: "midistage/piano-physical-grand",
          notes: [{ startTick: 0, durationTicks: 480, pitch: 60, velocity: 100 }],
        },
        {
          id: "drums",
          defaultChannel: 9,
          soundFontId: "midistage/drum-kit-808",
          notes: [{ startTick: 0, durationTicks: 240, pitch: 36, velocity: 110, channel: 9 }],
        },
      ],
    })
    expect(summary.missingSoundFonts).toEqual([])
    await player.dispose()
  })

  it("supports bidirectional sendMidiOut, setLocalAudioMuted, MIDI Thru, and Windows WinMM driver diagnostics", async () => {
    // 1. Tauri native: bidirectional virtual MIDI + sendMidiOut + setLocalAudioMuted + getWinmmDriverStatus
    const tauriCalls: Array<{ cmd: string; args: unknown }> = []
    // eslint-disable-next-line max-params -- Tauri 2 invoke(cmd, args) runtime mock
    const mockTauriInvoke = (async (cmd: string, args?: unknown) => {
      tauriCalls.push({ cmd, args })
      if (cmd === "plugin:midistage|init_audio") {
        return { isReady: true, sampleRate: 48_000, attempts: [{ backend: "cpal", isOk: true }] }
      }
      if (cmd === "plugin:midistage|init_midi") {
        return {
          isReady: true,
          ports: [],
          canCreateVirtualPorts: true,
          attempts: [{ backend: "tauri-native-midir", isOk: true }],
        }
      }
      if (cmd === "plugin:midistage|get_winmm_driver_status") {
        return {
          isSupportedOs: true,
          hasEmbeddedDll: true,
          isRegistered: false,
          registrySlot: null,
          dllPath: null,
          portName: "MidiStage",
        }
      }
      if (cmd === "plugin:midistage|install_winmm_driver") {
        const payload = args as { portName?: string }
        return {
          isSupportedOs: true,
          hasEmbeddedDll: true,
          isRegistered: true,
          registrySlot: "midi1",
          dllPath: "C:\\ProgramData\\MidiStage\\midistage_winmm.dll",
          portName: defaultTo(payload.portName, "MidiStage"),
        }
      }
      if (cmd === "plugin:midistage|uninstall_winmm_driver") {
        return {
          isSupportedOs: true,
          hasEmbeddedDll: true,
          isRegistered: false,
          registrySlot: null,
          dllPath: null,
          portName: "museason",
        }
      }
      if (cmd === "plugin:midistage|create_virtual_midi_input") {
        const payload = args as {
          name?: string
          clientName?: string
          shouldForwardToMidiOut?: boolean
        }
        return {
          name: defaultTo(payload.name, "museason"),
          clientName: defaultTo(payload.clientName, "museason"),
          direction: "input",
          isVirtual: true,
          transport: "winmm-user-drv",
          isDriverRegistered: true,
        }
      }
      if (cmd === "plugin:midistage|create_virtual_midi_output") {
        const payload = args as { name?: string; clientName?: string }
        return {
          name: defaultTo(payload.name, "museason"),
          clientName: defaultTo(payload.clientName, "museason"),
          direction: "output",
          isVirtual: true,
          transport: "winmm-user-drv",
          isDriverRegistered: true,
        }
      }
      return void 0
    }) as unknown as TauriInvokeFn

    Reflect.set(globalThis, "__TAURI_INTERNALS__", { invoke: mockTauriInvoke })
    try {
      const player = await createPlayer()
      const winmm = await player.getWinmmDriverStatus()
      expect(winmm.isSupportedOs).toBe(true)
      expect(winmm.hasEmbeddedDll).toBe(true)
      expect(winmm.isRegistered).toBe(false)

      const installed = await player.installWinmmDriver({ portName: "museason" })
      expect(installed.isRegistered).toBe(true)
      expect(installed.portName).toBe("museason")

      const uninstalled = await player.uninstallWinmmDriver()
      expect(uninstalled.isRegistered).toBe(false)

      const vIn = await player.createVirtualMidiInput({
        name: "museason",
        shouldRouteToAudio: true,
        shouldForwardToMidiOut: true,
      })
      expect(vIn.transport).toBe("winmm-user-drv")
      expect(vIn.isDriverRegistered).toBe(true)

      const vOut = await player.createVirtualMidiOutput({ name: "museason" })
      expect(vOut.transport).toBe("winmm-user-drv")
      expect(vOut.isDriverRegistered).toBe(true)

      await player.setLocalAudioMuted(true)
      await player.sendMidiOut({ status: 0x90, data1: 60, data2: 112 })
      await player.setLocalAudioMuted(false)

      expect(
        tauriCalls.some(
          (c) =>
            c.cmd === "plugin:midistage|create_virtual_midi_input" &&
            (c.args as { shouldForwardToMidiOut?: boolean })?.shouldForwardToMidiOut === true,
        ),
      ).toBe(true)
      expect(
        tauriCalls.some(
          (c) =>
            c.cmd === "plugin:midistage|set_local_audio_muted" &&
            (c.args as { isMuted?: boolean })?.isMuted === true,
        ),
      ).toBe(true)
      expect(
        tauriCalls.some(
          (c) =>
            c.cmd === "plugin:midistage|send_midi_out" &&
            (c.args as { status?: number; data1?: number; data2?: number })?.data1 === 60,
        ),
      ).toBe(true)

      await player.dispose()
    } finally {
      Reflect.deleteProperty(globalThis, "__TAURI_INTERNALS__")
    }

    // 2. Pure Web: sendMidiOut forwards to selected Web MIDI port & onMidiOut, plus MIDI Thru!
    const sentWebMidiOut: number[][] = []
    const mockOutputPort = {
      id: "web-out-thru",
      name: "Mock Hardware Out",
      send: (data: number[] | Uint8Array) => {
        sentWebMidiOut.push(Array.from(data))
      },
    }
    const mockInputPort = {
      id: "web-in-thru",
      name: "Mock Keyboard In",
      onmidimessage: null as ((ev: { data?: Uint8Array; timeStamp?: number }) => void) | null,
    }
    vi.stubGlobal("navigator", {
      permissions: { query: async () => ({ state: "granted" }) },
      requestMIDIAccess: async () => ({
        inputs: { values: () => [mockInputPort].values() },
        outputs: { values: () => [mockOutputPort].values() },
      }),
    })
    try {
      const webPlayer = await createWebPlayer()
      const webWinmm = await webPlayer.getWinmmDriverStatus()
      expect(webWinmm.isSupportedOs).toBe(false)
      expect(webWinmm.hasEmbeddedDll).toBe(false)
      expect(webWinmm.isRegistered).toBe(false)
      await expect(webPlayer.installWinmmDriver({ portName: "museason" })).rejects.toThrow(
        "winmm_driver_requires_tauri_windows",
      )
      await expect(webPlayer.uninstallWinmmDriver()).rejects.toThrow(
        "winmm_driver_requires_tauri_windows",
      )

      await webPlayer.setLocalAudioMuted(true)
      await webPlayer.selectMidiPort("web-out-thru")
      const observedOut: Array<{ kind: string; note?: number; velocity?: number }> = []
      const offOut = webPlayer.onMidiOut((m) => {
        observedOut.push({ kind: m.kind, note: m.note, velocity: m.velocity })
      })

      await webPlayer.sendMidiOut({ status: 0x90, data1: 67, data2: 100 })
      expect(sentWebMidiOut).toEqual([[0x90, 67, 100]])
      expect(observedOut).toEqual([{ kind: "noteon", note: 67, velocity: 100 }])

      // Enable MIDI Thru on input -> incoming keyboard note forwards directly to Web MIDI OUT!
      await webPlayer.selectMidiInputPort({
        portId: "web-in-thru",
        shouldRouteToAudio: false,
        shouldForwardToMidiOut: true,
      })
      mockInputPort.onmidimessage?.({ data: new Uint8Array([0x90, 72, 118]), timeStamp: 55 })
      expect(sentWebMidiOut).toEqual([
        [0x90, 67, 100],
        [0x90, 72, 118],
      ])
      expect(observedOut[1]).toEqual({ kind: "noteon", note: 72, velocity: 118 })

      offOut()
      await webPlayer.dispose()
    } finally {
      vi.unstubAllGlobals()
    }
  })

  it("enforces pure web source isolation (zero @tauri-apps and zero SharedArrayBuffer)", () => {
    const testDir = path.dirname(fileURLToPath(import.meta.url))
    const webDir = path.resolve(testDir, "..", "src", "web")
    const workletDir = path.resolve(testDir, "..", "src", "worklet")

    for (const dir of [webDir, workletDir]) {
      for (const fileName of fs.readdirSync(dir)) {
        const content = fs.readFileSync(path.join(dir, fileName), "utf8")
        expect(content).not.toContain("@tauri-apps")
        expect(content).not.toContain("SharedArrayBuffer")
      }
    }
  })
})
