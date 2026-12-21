declare module "@tauri-apps/api/core" {
  // eslint-disable-next-line max-params -- Tauri invoke(cmd, args) signature is fixed by @tauri-apps/api/core
  export function invoke<T = unknown>(
    cmd: string,
    args?: Record<string, unknown>,
  ): Promise<T>
}
