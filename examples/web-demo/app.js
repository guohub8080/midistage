import { defaultTo } from "es-toolkit/compat"
import { isNil, isNotNil } from "es-toolkit/predicate"
import { createWebPlayer } from "midistage/web"

function buildDemoScore() {
  const ppqn = 480
  const pianoNotes = []
  const drumNotes = []

  // Bar 1 (4/4, ticks 0..1920): C major arpeggio
  const bar1Pitches = [60, 64, 67, 72, 67, 64, 60, 67]
  for (let i = 0; i < bar1Pitches.length; i += 1) {
    pianoNotes.push({
      startTick: i * 240,
      durationTicks: 220,
      pitch: bar1Pitches[i],
      velocity: 100,
      noteId: `m1-n${i + 1}`,
      measureId: "measure-1",
    })
  }
  for (let b = 0; b < 4; b += 1) {
    drumNotes.push({
      startTick: b * 480,
      durationTicks: 180,
      pitch: b % 2 === 0 ? 36 : 38,
      velocity: 105,
      channel: 9,
      noteId: `m1-d${b + 1}`,
      measureId: "measure-1",
    })
  }

  // Bar 2 (7/8, ticks 1920..3600): odd-meter 2+2+3 groove
  const bar2Pitches = [62, 65, 69, 74, 72, 69, 65]
  for (let i = 0; i < bar2Pitches.length; i += 1) {
    pianoNotes.push({
      startTick: 1920 + i * 240,
      durationTicks: 220,
      pitch: bar2Pitches[i],
      velocity: i === 0 || i === 4 ? 112 : 92,
      noteId: `m2-n${i + 1}`,
      measureId: "measure-2",
    })
    drumNotes.push({
      startTick: 1920 + i * 240,
      durationTicks: 140,
      pitch: i === 0 || i === 4 ? 36 : 42,
      velocity: 95,
      channel: 9,
      noteId: `m2-d${i + 1}`,
      measureId: "measure-2",
    })
  }

  // Bar 3 (6/8, ticks 3600..5040): compound meter with accelerando to 144 BPM
  const bar3Pitches = [67, 71, 74, 79, 76, 72]
  for (let i = 0; i < bar3Pitches.length; i += 1) {
    pianoNotes.push({
      startTick: 3600 + i * 240,
      durationTicks: 220,
      pitch: bar3Pitches[i],
      velocity: i === 0 || i === 3 ? 115 : 94,
      noteId: `m3-n${i + 1}`,
      measureId: "measure-3",
    })
    drumNotes.push({
      startTick: 3600 + i * 240,
      durationTicks: 140,
      pitch: i === 0 ? 36 : i === 3 ? 38 : 42,
      velocity: 100,
      channel: 9,
      noteId: `m3-d${i + 1}`,
      measureId: "measure-3",
    })
  }

  return {
    ppqn,
    timeSignatures: [
      { tick: 0, numerator: 4, denominator: 4 },
      { tick: 1920, numerator: 7, denominator: 8 },
      { tick: 3600, numerator: 6, denominator: 8 },
    ],
    tempoEvents: [
      { tick: 0, bpm: 112, curve: "step" },
      { tick: 1920, bpm: 112, curve: "linear_bpm" },
      { tick: 5040, bpm: 144, curve: "step" },
    ],
    tracks: [
      {
        id: "piano",
        name: "Grand Piano",
        defaultChannel: 0,
        defaultBank: 0,
        defaultProgram: 0,
        notes: pianoNotes,
      },
      {
        id: "drums",
        name: "Drum Kit (Ch10)",
        defaultChannel: 9,
        defaultBank: 128,
        defaultProgram: 0,
        notes: drumNotes,
      },
    ],
  }
}

const el = (id) => document.getElementById(id)

let player = void 0
let durationTicks = 1
let isLoopOn = false
let isMetroOn = false
let isSeeking = false
let trackStates = []

function setStatus(text) {
  el("status-line").textContent = text
}

function renderTracks() {
  const container = el("tracks-list")
  container.innerHTML = ""
  for (const track of trackStates) {
    const row = document.createElement("div")
    row.className = "track-row"

    const info = document.createElement("span")
    info.textContent = `#${track.trackIndex + 1} ${track.name} (${track.noteCount} notes)`

    const controls = document.createElement("div")
    controls.className = "row"

    const btnMute = document.createElement("button")
    btnMute.textContent = track.isMuted ? "Muted" : "Mute"
    if (track.isMuted) {
      btnMute.classList.add("active")
    }
    btnMute.onclick = async () => {
      track.isMuted = !track.isMuted
      await player.setTrackMute({ trackIndex: track.trackIndex, isMuted: track.isMuted })
      renderTracks()
    }

    const btnSolo = document.createElement("button")
    btnSolo.textContent = track.isSolo ? "Soloed" : "Solo"
    if (track.isSolo) {
      btnSolo.classList.add("active")
    }
    btnSolo.onclick = async () => {
      track.isSolo = !track.isSolo
      await player.setTrackSolo({ trackIndex: track.trackIndex, isSolo: track.isSolo })
      renderTracks()
    }

    controls.append(btnMute, btnSolo)
    row.append(info, controls)
    container.append(row)
  }
}

function renderSummary(summary) {
  durationTicks = Math.max(1, summary.durationTicks)
  el("seek-slider").max = String(durationTicks)
  trackStates = summary.tracks.map((t) => ({ ...t }))
  renderTracks()

  const progEl = el("req-programs")
  progEl.innerHTML = ""
  for (const req of summary.requiredPrograms) {
    const pill = document.createElement("span")
    pill.className = "pill"
    pill.textContent = `bank ${req.bank} / prog ${req.program} [${req.minNote}-${req.maxNote}]`
    progEl.append(pill)
  }
}

function updatePlayheadUi(snap) {
  el("lcd-barbeat").textContent = `${snap.bar} : ${snap.beat}`
  el("lcd-meter").textContent = `${snap.numerator}/${snap.denominator}`
  el("lcd-time").textContent = `${snap.seconds.toFixed(2)} / ${snap.durationSeconds.toFixed(2)}`
  const measureLabel = isNotNil(snap.activeMeasureId) ? `${snap.activeMeasureId} / ` : ""
  el("lcd-tick").textContent = `${measureLabel}${snap.tick}`

  if (!isSeeking) {
    el("seek-slider").value = String(Math.min(durationTicks, snap.tick))
  }

  const notesEl = el("active-notes")
  notesEl.innerHTML = ""
  if (snap.activeNoteIds.length === 0) {
    const empty = document.createElement("span")
    empty.className = "pill"
    empty.textContent = "—"
    notesEl.append(empty)
  } else {
    for (const id of snap.activeNoteIds) {
      const pill = document.createElement("span")
      pill.className = "pill lit"
      pill.textContent = id
      notesEl.append(pill)
    }
  }
}

async function handleFile(file) {
  const bytes = new Uint8Array(await file.arrayBuffer())
  const lower = file.name.toLowerCase()
  if (lower.endsWith(".sf2")) {
    setStatus(`Loading SoundFont ${file.name} (${(bytes.byteLength / 1024).toFixed(1)} KB)...`)
    await player.loadSoundFontFull(bytes)
    setStatus(`Loaded SoundFont: ${file.name}`)
    return
  }
  if (lower.endsWith(".mid") || lower.endsWith(".midi")) {
    setStatus(`Loading MIDI ${file.name}...`)
    const summary = await player.loadMidi(bytes)
    renderSummary(summary)
    setStatus(`Loaded MIDI: ${file.name} (${summary.durationSeconds.toFixed(2)}s, ${summary.tracks.length} tracks)`)
    return
  }
  if (
    lower.endsWith(".wav") ||
    lower.endsWith(".mp3") ||
    lower.endsWith(".ogg") ||
    lower.endsWith(".flac") ||
    lower.endsWith(".m4a")
  ) {
    const rootPitch = Number(el("select-sample-root").value)
    setStatus(`Loading custom sampler ${file.name} (root=${rootPitch}) onto Piano slot (0:0)...`)
    const opts = {
      bank: 0,
      program: 0,
      shouldReplaceSlot: true,
      config: {
        rootPitch,
        loopMode: "none",
        shouldTrackPitch: true,
      },
    }
    if (lower.endsWith(".wav")) {
      await player.loadSampleZone({ ...opts, wavBytes: bytes })
    } else {
      await player.loadSampleZone({ ...opts, audioBytes: bytes })
    }
    setStatus(`Mounted custom sample "${file.name}" on slot (0:0, root=${rootPitch}) — press Play!`)
    return
  }
  setStatus(`Unsupported file extension: ${file.name} (drop .mid, .sf2, or .wav/.mp3/.ogg)`)
}

async function boot() {
  el("badge-coi").textContent = String(Boolean(globalThis.crossOriginIsolated))

  player = await createWebPlayer({
    workletUrl: new URL("/dist/worklet.js", window.location.origin),
    wasmUrl: new URL("/dist/wasm/midistage_wasm.wasm", window.location.origin),
  })

  const caps = player.getCapabilities()
  el("badge-audio").textContent = caps.audio.activeBackend
  el("badge-midi").textContent = caps.midi.activeBackend
  el("diag-json").textContent = JSON.stringify(caps, void 0, 2)

  player.subscribePlayhead(updatePlayheadUi)

  const ports = await player.listMidiPorts()
  const portSelect = el("select-midi-port")
  for (const port of ports) {
    const opt = document.createElement("option")
    opt.value = port.id
    opt.textContent = port.name
    portSelect.append(opt)
  }
  portSelect.onchange = async () => {
    const val = portSelect.value
    await player.selectMidiPort(val.length > 0 ? val : void 0)
  }

  el("btn-load-demo").onclick = async () => {
    const summary = await player.loadScore(buildDemoScore())
    renderSummary(summary)
    setStatus("Loaded built-in demo score (4/4 -> 7/8 -> 6/8 + accelerando). Press Play!")
  }

  el("btn-pick-midi").onclick = () => el("input-midi").click()
  el("input-midi").onchange = async (event) => {
    const file = event.target.files?.[0]
    if (isNotNil(file)) {
      await handleFile(file)
    }
  }

  el("btn-pick-sf2").onclick = () => el("input-sf2").click()
  el("input-sf2").onchange = async (event) => {
    const file = event.target.files?.[0]
    if (isNotNil(file)) {
      await handleFile(file)
    }
  }

  el("btn-pick-sample").onclick = () => el("input-sample").click()
  el("input-sample").onchange = async (event) => {
    const file = event.target.files?.[0]
    if (isNotNil(file)) {
      await handleFile(file)
    }
  }

  el("btn-clear-sf2").onclick = async () => {
    await player.clearSoundFontFull()
    await player.unloadSampleSlot({ bank: 0, program: 0 })
    setStatus("Cleared external SoundFont & custom sample — active 0 KB built-in waveform fallback.")
  }

  const dropzone = el("dropzone")
  dropzone.ondragover = (event) => {
    event.preventDefault()
    dropzone.classList.add("dragover")
  }
  dropzone.ondragleave = () => dropzone.classList.remove("dragover")
  dropzone.ondrop = async (event) => {
    event.preventDefault()
    dropzone.classList.remove("dragover")
    const files = defaultTo(event.dataTransfer?.files, [])
    for (const file of files) {
      await handleFile(file)
    }
  }

  el("btn-play").onclick = () => player.play()
  el("btn-pause").onclick = () => player.pause()
  el("btn-stop").onclick = () => player.stop()

  const seekSlider = el("seek-slider")
  seekSlider.onpointerdown = () => {
    isSeeking = true
  }
  seekSlider.onpointerup = () => {
    isSeeking = false
  }
  seekSlider.onchange = async () => {
    await player.seekTick(Number(seekSlider.value))
    isSeeking = false
  }

  el("range-speed").oninput = async (event) => {
    const ratio = Number(event.target.value)
    el("val-speed").textContent = `${ratio.toFixed(2)}x`
    await player.setSpeedRatio(ratio)
  }

  el("range-transpose").oninput = async (event) => {
    const st = Number(event.target.value)
    el("val-transpose").textContent = `${st > 0 ? "+" : ""}${st} st`
    await player.setTranspose(st)
  }

  el("btn-loop").onclick = async () => {
    isLoopOn = !isLoopOn
    const btn = el("btn-loop")
    btn.textContent = isLoopOn ? "A-B Loop: Bar 2 (7/8)" : "A-B Loop: OFF"
    btn.classList.toggle("active", isLoopOn)
    if (isLoopOn) {
      await player.setLoopRange({
        startTick: Math.min(1920, Math.floor(durationTicks / 4)),
        endTick: Math.min(3600, Math.max(1921, Math.floor((durationTicks * 3) / 4))),
      })
    } else {
      await player.setLoopRange(void 0)
    }
  }

  el("btn-metro").onclick = async () => {
    isMetroOn = !isMetroOn
    const btn = el("btn-metro")
    btn.textContent = isMetroOn ? "Metronome: ON" : "Metronome: OFF"
    btn.classList.toggle("active", isMetroOn)
    await player.setMetronome({ isEnabled: isMetroOn, volume: 0.85 })
  }

  // Pre-load built-in demo so user can hit Play immediately.
  const summary = await player.loadScore(buildDemoScore())
  renderSummary(summary)
  setStatus("Built-in demo ready (0 KB fallback synth). Press Play or drop a .mid / .sf2 file.")
}

boot().catch((err) => {
  const msg = isNil(err) ? "unknown init error" : String(err)
  setStatus(`Init error: ${msg}`)
  el("diag-json").textContent = msg
})
