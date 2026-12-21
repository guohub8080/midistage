use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use crate::protocol::{WinmmWirePacket, DEFAULT_PIPE_PREFIX};

pub type InboundMidiCallback = Arc<dyn Fn(u8, u8, u8) + Send + Sync + 'static>;

/// Host-side bidirectional IPC bridge connecting the running app (`museason` / `tauri-plugin-midistage`)
/// to our pure-Rust Windows user-mode WinMM driver DLL (`midistage_winmm.dll`) over Windows Named Pipes.
///
/// - **Inbound (`\\.\pipe\<prefix>-in`)**: receives MIDI sent by external DAWs (Cubase / Ableton / FL Studio /
///   Reaper) via `modMessage` and delivers it straight to `on_midi_from_daw` (zero JS round-trip!).
/// - **Outbound (`\\.\pipe\<prefix>-out`)**: broadcasts MIDI played or emitted by the host app to every
///   connected external DAW listening via `midMessage`.
pub struct WinmmVirtualBridge {
    pipe_prefix: String,
    shutdown: Arc<AtomicBool>,
    inbound_cb: Arc<Mutex<Option<InboundMidiCallback>>>,
    #[cfg(windows)]
    outbound_clients: Arc<Mutex<Vec<crate::win32_ffi::OwnedHandle>>>,
    in_thread: Option<JoinHandle<()>>,
    out_thread: Option<JoinHandle<()>>,
}

impl WinmmVirtualBridge {
    /// Starts the bidirectional Windows Named Pipe servers for the given `pipe_prefix`
    /// (defaults to `DEFAULT_PIPE_PREFIX` = `"midistage-winmm"`).
    pub fn start(pipe_prefix: Option<&str>) -> Result<Self, String> {
        let prefix = pipe_prefix
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_PIPE_PREFIX)
            .to_owned();

        let shutdown = Arc::new(AtomicBool::new(false));
        let inbound_cb: Arc<Mutex<Option<InboundMidiCallback>>> = Arc::new(Mutex::new(None));

        #[cfg(windows)]
        {
            use crate::protocol::{inbound_pipe_name, outbound_pipe_name};

            let outbound_clients: Arc<Mutex<Vec<crate::win32_ffi::OwnedHandle>>> =
                Arc::new(Mutex::new(Vec::new()));

            let in_name = inbound_pipe_name(&prefix);
            let out_name = outbound_pipe_name(&prefix);

            let shutdown_in = Arc::clone(&shutdown);
            let cb_for_in = Arc::clone(&inbound_cb);
            let in_thread = std::thread::Builder::new()
                .name("midistage-winmm-in-srv".to_owned())
                .spawn(move || inbound_accept_loop(&in_name, shutdown_in, cb_for_in))
                .map_err(|err| format!("failed to spawn WinMM inbound pipe server: {err}"))?;

            let shutdown_out = Arc::clone(&shutdown);
            let clients_for_out = Arc::clone(&outbound_clients);
            let out_thread = std::thread::Builder::new()
                .name("midistage-winmm-out-srv".to_owned())
                .spawn(move || outbound_accept_loop(&out_name, shutdown_out, clients_for_out))
                .map_err(|err| format!("failed to spawn WinMM outbound pipe server: {err}"))?;

            Ok(Self {
                pipe_prefix: prefix,
                shutdown,
                inbound_cb,
                outbound_clients,
                in_thread: Some(in_thread),
                out_thread: Some(out_thread),
            })
        }

        #[cfg(not(windows))]
        {
            Ok(Self {
                pipe_prefix: prefix,
                shutdown,
                inbound_cb,
                in_thread: None,
                out_thread: None,
            })
        }
    }

    pub fn pipe_prefix(&self) -> &str {
        &self.pipe_prefix
    }

    /// Attaches or detaches the host callback invoked for every MIDI message sent by external DAWs.
    pub fn set_inbound_callback(&self, cb: Option<InboundMidiCallback>) {
        if let Ok(mut guard) = self.inbound_cb.lock() {
            *guard = cb;
        }
    }

    /// Broadcasts a single channel voice MIDI message to all connected external DAW `midMessage` readers.
    pub fn send_midi(&self, status: u8, data1: u8, data2: u8) {
        let Some(pkt) = WinmmWirePacket::from_channel_voice(status, data1, data2) else {
            return;
        };
        self.write_raw_bytes(&pkt.to_bytes());
    }

    /// Broadcasts a batch of MIDI messages in one contiguous write per connected DAW reader.
    pub fn send_batch(&self, messages: &[(u8, u8, u8)]) {
        if messages.is_empty() {
            return;
        }
        let mut buf = Vec::with_capacity(messages.len() * WinmmWirePacket::SIZE);
        for &(status, d1, d2) in messages {
            if let Some(pkt) = WinmmWirePacket::from_channel_voice(status, d1, d2) {
                buf.extend_from_slice(&pkt.to_bytes());
            }
        }
        if !buf.is_empty() {
            self.write_raw_bytes(&buf);
        }
    }

    pub fn connected_output_client_count(&self) -> usize {
        #[cfg(windows)]
        {
            self.outbound_clients
                .lock()
                .map(|guard| guard.len())
                .unwrap_or(0)
        }
        #[cfg(not(windows))]
        {
            0
        }
    }

    #[cfg(windows)]
    fn write_raw_bytes(&self, bytes: &[u8]) {
        use std::ffi::c_void;
        use crate::win32_ffi::WriteFile;

        let Ok(mut guard) = self.outbound_clients.lock() else {
            return;
        };
        if guard.is_empty() {
            return;
        }
        guard.retain(|client| {
            let mut written: u32 = 0;
            let ok = unsafe {
                WriteFile(
                    client.raw(),
                    bytes.as_ptr() as *const c_void,
                    bytes.len() as u32,
                    &mut written,
                    std::ptr::null_mut(),
                )
            };
            ok != 0 && (written as usize) == bytes.len()
        });
    }

    #[cfg(not(windows))]
    fn write_raw_bytes(&self, _bytes: &[u8]) {}
}

impl Drop for WinmmVirtualBridge {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        if let Ok(mut guard) = self.inbound_cb.lock() {
            *guard = None;
        }

        #[cfg(windows)]
        {
            use crate::protocol::{inbound_pipe_name, outbound_pipe_name};
            use crate::win32_ffi::{
                to_wide_nul, CreateFileW, OwnedHandle, FILE_ATTRIBUTE_NORMAL, GENERIC_READ,
                GENERIC_WRITE, OPEN_EXISTING,
            };

            // Close all active outbound client handles so DAW readers observe clean EOF immediately.
            if let Ok(mut guard) = self.outbound_clients.lock() {
                guard.clear();
            }

            // Poke both server pipes once to unblock `ConnectNamedPipe`.
            let in_w = to_wide_nul(&inbound_pipe_name(&self.pipe_prefix));
            let _ = OwnedHandle::from_raw(unsafe {
                CreateFileW(
                    in_w.as_ptr(),
                    GENERIC_WRITE,
                    0,
                    std::ptr::null_mut(),
                    OPEN_EXISTING,
                    FILE_ATTRIBUTE_NORMAL,
                    0,
                )
            });

            let out_w = to_wide_nul(&outbound_pipe_name(&self.pipe_prefix));
            let _ = OwnedHandle::from_raw(unsafe {
                CreateFileW(
                    out_w.as_ptr(),
                    GENERIC_READ,
                    0,
                    std::ptr::null_mut(),
                    OPEN_EXISTING,
                    FILE_ATTRIBUTE_NORMAL,
                    0,
                )
            });
        }

        if let Some(handle) = self.in_thread.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.out_thread.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(windows)]
fn inbound_accept_loop(
    pipe_name: &str,
    shutdown: Arc<AtomicBool>,
    inbound_cb: Arc<Mutex<Option<InboundMidiCallback>>>,
) {
    use std::ffi::c_void;
    use std::time::Duration;

    use crate::win32_ffi::{
        to_wide_nul, ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetLastError,
        OwnedHandle, ReadFile, ERROR_PIPE_CONNECTED, PIPE_ACCESS_INBOUND, PIPE_READMODE_BYTE,
        PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
    };

    let pipe_w = to_wide_nul(pipe_name);

    while !shutdown.load(Ordering::SeqCst) {
        let Some(pipe) = OwnedHandle::from_raw(unsafe {
            CreateNamedPipeW(
                pipe_w.as_ptr(),
                PIPE_ACCESS_INBOUND,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                PIPE_UNLIMITED_INSTANCES,
                0,
                4096,
                0,
                std::ptr::null_mut(),
            )
        }) else {
            std::thread::sleep(Duration::from_millis(50));
            continue;
        };

        let connected = unsafe { ConnectNamedPipe(pipe.raw(), std::ptr::null_mut()) };
        if connected == 0 && unsafe { GetLastError() } != ERROR_PIPE_CONNECTED {
            continue;
        }
        if shutdown.load(Ordering::SeqCst) {
            unsafe {
                let _ = DisconnectNamedPipe(pipe.raw());
            }
            break;
        }

        // Handle each connected DAW sender on its own lightweight reader thread so multiple DAWs work concurrently.
        let shutdown_client = Arc::clone(&shutdown);
        let cb_client = Arc::clone(&inbound_cb);
        let _ = std::thread::Builder::new()
            .name("midistage-winmm-in-cli".to_owned())
            .spawn(move || {
                let mut buf = [0_u8; 256];
                let mut leftover = [0_u8; WinmmWirePacket::SIZE];
                let mut leftover_len = 0_usize;

                while !shutdown_client.load(Ordering::Relaxed) {
                    let mut read_bytes: u32 = 0;
                    let ok = unsafe {
                        ReadFile(
                            pipe.raw(),
                            buf.as_mut_ptr() as *mut c_void,
                            buf.len() as u32,
                            &mut read_bytes,
                            std::ptr::null_mut(),
                        )
                    };
                    if ok == 0 || read_bytes == 0 {
                        break;
                    }

                    let cb_snapshot = cb_client.lock().ok().and_then(|guard| guard.clone());
                    let slice = &buf[..read_bytes as usize];
                    for &byte in slice {
                        leftover[leftover_len] = byte;
                        leftover_len += 1;
                        if leftover_len == WinmmWirePacket::SIZE {
                            leftover_len = 0;
                            if let (Some(pkt), Some(ref cb)) =
                                (WinmmWirePacket::from_bytes(leftover), &cb_snapshot)
                            {
                                cb(pkt.status, pkt.data1, pkt.data2);
                            }
                        }
                    }
                }
                unsafe {
                    let _ = DisconnectNamedPipe(pipe.raw());
                }
            });
    }
}

#[cfg(windows)]
fn outbound_accept_loop(
    pipe_name: &str,
    shutdown: Arc<AtomicBool>,
    outbound_clients: Arc<Mutex<Vec<crate::win32_ffi::OwnedHandle>>>,
) {
    use std::time::Duration;

    use crate::win32_ffi::{
        to_wide_nul, ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetLastError,
        OwnedHandle, ERROR_PIPE_CONNECTED, PIPE_ACCESS_OUTBOUND, PIPE_READMODE_BYTE,
        PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
    };

    let pipe_w = to_wide_nul(pipe_name);

    while !shutdown.load(Ordering::SeqCst) {
        let Some(pipe) = OwnedHandle::from_raw(unsafe {
            CreateNamedPipeW(
                pipe_w.as_ptr(),
                PIPE_ACCESS_OUTBOUND,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                PIPE_UNLIMITED_INSTANCES,
                4096,
                0,
                0,
                std::ptr::null_mut(),
            )
        }) else {
            std::thread::sleep(Duration::from_millis(50));
            continue;
        };

        let connected = unsafe { ConnectNamedPipe(pipe.raw(), std::ptr::null_mut()) };
        if connected == 0 && unsafe { GetLastError() } != ERROR_PIPE_CONNECTED {
            continue;
        }
        if shutdown.load(Ordering::SeqCst) {
            unsafe {
                let _ = DisconnectNamedPipe(pipe.raw());
            }
            break;
        }
        if let Ok(mut guard) = outbound_clients.lock() {
            guard.push(pipe);
        }
    }
}
