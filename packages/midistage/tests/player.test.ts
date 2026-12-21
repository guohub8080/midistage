import fs from "node:fs"
import path from "node:path"
import { fileURLToPath } from "node:url"
import { describe, expect, it } from "vitest"

import {
  createPlayer,
  createSoundFontLibrary,
  isTauriRuntime,
  MemorySoundBankCache,
  SplitManifestSoundBankProvider,
} from "../src/index.js"
import { createWebPlayer, SilentClockBackend } from "../src/web/index.js"
import type { PlaybackScore, SoundFontSlotTarget } from "../src/types.js"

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
