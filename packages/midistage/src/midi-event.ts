import { defaultTo } from "es-toolkit/compat"
import { isNil } from "es-toolkit/predicate"

import type { MidiInputMessage, MidiMessageKind, MidiOutputMessage } from "./types.js"

/**
 * Decodes raw 2- or 3-byte MIDI channel voice bytes into a rich structured event
 * (`kind`, `channel`, `note`, `velocity`, `controller`, `value`) while preserving raw bytes.
 * Note-On messages with velocity `0` are normalized to `kind: "noteoff"`.
 */
export function decodeMidiMessage(args: {
  status: number
  data1: number
  data2: number
  timestampMs?: number
  portName?: string
}): MidiInputMessage {
  const status = args.status & 0xff
  const cmd = status & 0xf0
  const channel = status & 0x0f
  const data1 = args.data1 & 0x7f
  const data2 = args.data2 & 0x7f
  const timestampMs = defaultTo(args.timestampMs, Date.now())
  const portField = isNil(args.portName) ? {} : { portName: args.portName }

  if (cmd === 0x80) {
    return {
      status,
      data1,
      data2,
      timestampMs,
      kind: "noteoff",
      channel,
      note: data1,
      velocity: data2,
      ...portField,
    }
  }
  if (cmd === 0x90) {
    const kind: MidiMessageKind = data2 === 0 ? "noteoff" : "noteon"
    return {
      status,
      data1,
      data2,
      timestampMs,
      kind,
      channel,
      note: data1,
      velocity: data2,
      ...portField,
    }
  }
  if (cmd === 0xa0) {
    return {
      status,
      data1,
      data2,
      timestampMs,
      kind: "poly_aftertouch",
      channel,
      note: data1,
      velocity: data2,
      value: data2,
      ...portField,
    }
  }
  if (cmd === 0xb0) {
    return {
      status,
      data1,
      data2,
      timestampMs,
      kind: "cc",
      channel,
      controller: data1,
      value: data2,
      ...portField,
    }
  }
  if (cmd === 0xc0) {
    return {
      status,
      data1,
      data2: 0,
      timestampMs,
      kind: "program",
      channel,
      value: data1,
      ...portField,
    }
  }
  if (cmd === 0xd0) {
    return {
      status,
      data1,
      data2: 0,
      timestampMs,
      kind: "channel_aftertouch",
      channel,
      value: data1,
      ...portField,
    }
  }
  if (cmd === 0xe0) {
    return {
      status,
      data1,
      data2,
      timestampMs,
      kind: "pitchbend",
      channel,
      value: data1 | (data2 << 7),
      ...portField,
    }
  }

  return {
    status,
    data1,
    data2,
    timestampMs,
    kind: "other",
    channel,
    ...portField,
  }
}

export function decodeMidiOutputMessage(args: {
  sampleOffset: number
  status: number
  data1: number
  data2: number
  timestampMs?: number
}): MidiOutputMessage {
  const base = decodeMidiMessage({
    status: args.status,
    data1: args.data1,
    data2: args.data2,
    timestampMs: args.timestampMs,
  })
  return {
    ...base,
    sampleOffset: args.sampleOffset,
  }
}

/**
 * Unpacks the 8-byte-per-packet binary buffer produced by `midistage-wasm` (`ms_midi_out_ptr`):
 * `[u32_le sample_offset, u8 status, u8 data1, u8 data2, u8 reserved]`.
 */
export function decodePackedMidiOutBatch(args: {
  buffer: ArrayBuffer
  timestampMs?: number
}): MidiOutputMessage[] {
  const bytes = new Uint8Array(args.buffer)
  const view = new DataView(args.buffer)
  const timestampMs = defaultTo(args.timestampMs, Date.now())
  const messages: MidiOutputMessage[] = []

  for (let offset = 0; offset + 8 <= bytes.byteLength; offset += 8) {
    const status = bytes[offset + 4]
    const data1 = bytes[offset + 5]
    const data2 = bytes[offset + 6]
    if (isNil(status) || isNil(data1) || isNil(data2)) {
      continue
    }
    const sampleOffset = view.getUint32(offset, true)
    messages.push(
      decodeMidiOutputMessage({
        sampleOffset,
        status,
        data1,
        data2,
        timestampMs,
      }),
    )
  }

  return messages
}
