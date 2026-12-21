import { defaultTo, has } from "es-toolkit/compat"
import { isFunction, isNil, isNotNil } from "es-toolkit/predicate"

import { toErrorMessage } from "../runtime.js"
import type {
  CapabilityAttempt,
  MidiInputListener,
  MidiInputPortInfo,
  MidiOutputPortInfo,
} from "../types.js"

interface WebMidiOutputLike {
  id: string
  name?: string | null
  // eslint-disable-next-line max-params -- W3C Web MIDI MIDIOutput.send(data, timestamp) signature is fixed by spec
  send: (data: number[] | Uint8Array, timestamp?: number) => void
}

interface WebMidiMessageEventLike {
  data?: Uint8Array | null
  timeStamp?: number
}

interface WebMidiInputLike {
  id: string
  name?: string | null
  onmidimessage: ((event: WebMidiMessageEventLike) => void) | null
}

interface WebMidiAccessLike {
  outputs: {
    values: () => IterableIterator<WebMidiOutputLike>
  }
  inputs?: {
    values: () => IterableIterator<WebMidiInputLike>
  }
}

export interface WebMidiProbeResult {
  manager?: WebMidiManager
  attempt: CapabilityAttempt
}

export class WebMidiManager {
  readonly #access: WebMidiAccessLike
  #selectedOutput: WebMidiOutputLike | undefined = void 0
  #selectedInput: WebMidiInputLike | undefined = void 0

  private constructor(access: WebMidiAccessLike) {
    this.#access = access
  }

  static async probe(): Promise<WebMidiProbeResult> {
    const nav = globalThis.navigator
    if (isNil(nav) || !has(nav, "requestMIDIAccess")) {
      return {
        attempt: {
          backend: "web-midi",
          isOk: false,
          reason: "web_midi_unsupported: navigator.requestMIDIAccess is unavailable (e.g. Safari/WKWebView or non-browser)",
        },
      }
    }

    const requestFn = Reflect.get(nav, "requestMIDIAccess")
    if (!isFunction(requestFn)) {
      return {
        attempt: {
          backend: "web-midi",
          isOk: false,
          reason: "web_midi_unsupported: requestMIDIAccess is not callable",
        },
      }
    }

    try {
      // eslint-disable-next-line @typescript-eslint/naming-convention -- W3C Web MIDI MIDIOptions.sysex property is fixed by spec
      const access = (await requestFn.call(nav, { sysex: false })) as WebMidiAccessLike
      return {
        manager: new WebMidiManager(access),
        attempt: {
          backend: "web-midi",
          isOk: true,
        },
      }
    } catch (error: unknown) {
      return {
        attempt: {
          backend: "web-midi",
          isOk: false,
          reason: `web_midi_denied_or_failed: ${toErrorMessage(error)}`,
        },
      }
    }
  }

  listPorts(): MidiOutputPortInfo[] {
    const ports: MidiOutputPortInfo[] = []
    let index = 0
    for (const output of this.#access.outputs.values()) {
      ports.push({
        id: output.id,
        index,
        name: defaultTo(output.name, `Web MIDI Output ${index}`),
      })
      index += 1
    }
    return ports
  }

  selectPort(portId?: string): boolean {
    if (isNil(portId)) {
      this.#selectedOutput = void 0
      return false
    }
    for (const output of this.#access.outputs.values()) {
      if (output.id === portId) {
        this.#selectedOutput = output
        return true
      }
    }
    throw new Error(`Web MIDI port not found: ${portId}`)
  }

  hasSelectedPort(): boolean {
    return isNotNil(this.#selectedOutput)
  }

  listInputPorts(): MidiInputPortInfo[] {
    if (isNil(this.#access.inputs)) {
      return []
    }
    const ports: MidiInputPortInfo[] = []
    let index = 0
    for (const input of this.#access.inputs.values()) {
      ports.push({
        id: input.id,
        index,
        name: defaultTo(input.name, `Web MIDI Input ${index}`),
      })
      index += 1
    }
    return ports
  }

  disconnectInput(): void {
    if (isNotNil(this.#selectedInput)) {
      this.#selectedInput.onmidimessage = null
      this.#selectedInput = void 0
    }
  }

  selectInputPort(args: { portId?: string; onMessage?: MidiInputListener }): boolean {
    this.disconnectInput()
    if (isNil(args.portId)) {
      return false
    }
    if (isNil(this.#access.inputs)) {
      throw new Error(`Web MIDI input port not found: ${args.portId}`)
    }
    for (const input of this.#access.inputs.values()) {
      if (input.id === args.portId) {
        this.#selectedInput = input
        input.onmidimessage = (event: WebMidiMessageEventLike) => {
          const data = event.data
          if (isNil(data) || data.length < 2) {
            return
          }
          const status = defaultTo(data[0], 0)
          if (status < 0x80 || status >= 0xf0) {
            return
          }
          const cmd = status & 0xf0
          const data1 = defaultTo(data[1], 0) & 0x7f
          const data2 =
            cmd === 0xc0 || cmd === 0xd0 ? 0 : defaultTo(data[2], 0) & 0x7f
          if (isFunction(args.onMessage)) {
            args.onMessage({
              status,
              data1,
              data2,
              timestampMs: defaultTo(event.timeStamp, Date.now()),
            })
          }
        }
        return true
      }
    }
    throw new Error(`Web MIDI input port not found: ${args.portId}`)
  }

  sendPackedBatch(buffer: ArrayBuffer): void {
    const target = this.#selectedOutput
    if (isNil(target)) {
      return
    }
    const bytes = new Uint8Array(buffer)
    for (let offset = 0; offset + 8 <= bytes.byteLength; offset += 8) {
      const status = bytes[offset + 4]
      const data1 = bytes[offset + 5]
      const data2 = bytes[offset + 6]
      if (isNil(status) || isNil(data1) || isNil(data2)) {
        continue
      }
      const statusHi = status & 0xf0
      if (statusHi === 0xc0 || statusHi === 0xd0) {
        target.send([status, data1])
      } else {
        target.send([status, data1, data2])
      }
    }
  }
}
