import { defaultTo, has } from "es-toolkit/compat"
import { isError, isNotNil, isString } from "es-toolkit/predicate"

/**
 * Detects Tauri 2 runtime without importing any `@tauri-apps/*` modules.
 */
export function isTauriRuntime(): boolean {
  if (has(globalThis, "__TAURI_INTERNALS__")) {
    const marker = Reflect.get(globalThis, "__TAURI_INTERNALS__")
    return isNotNil(marker)
  }
  return false
}

export interface Deferred<T> {
  promise: Promise<T>
  resolve: (value: T) => void
  reject: (reason: Error) => void
}

export function createDeferred<T>(): Deferred<T> {
  let resolveFn: ((value: T) => void) | undefined = void 0
  let rejectFn: ((reason: Error) => void) | undefined = void 0

  // eslint-disable-next-line max-params -- Promise executor signature is fixed by ECMAScript spec
  const promise = new Promise<T>((resolve, reject) => {
    resolveFn = resolve
    rejectFn = (reason: Error) => {
      reject(reason)
    }
  })

  return {
    promise,
    resolve: (value: T) => {
      if (isNotNil(resolveFn)) {
        resolveFn(value)
      }
    },
    reject: (reason: Error) => {
      if (isNotNil(rejectFn)) {
        rejectFn(reason)
      }
    },
  }
}

export function toErrorMessage(error: unknown): string {
  if (isError(error)) {
    return error.message
  }
  if (isString(error)) {
    return error
  }
  return defaultTo(String(error), "unknown error")
}
