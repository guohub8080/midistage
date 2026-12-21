import fs from "node:fs"
import path from "node:path"
import { fileURLToPath } from "node:url"
import { describe, expect, it } from "vitest"

import { createPlayer, isTauriRuntime, SplitManifestSoundBankProvider } from "../src/index.js"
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
