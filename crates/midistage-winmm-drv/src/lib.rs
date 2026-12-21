#[cfg(not(midistage_winmm_dll_only))]
pub mod bridge;
pub mod protocol;
pub mod registry_setup;

#[cfg(windows)]
pub mod win32_ffi;

#[cfg(windows)]
pub mod winmm_exports;

/// Pure-Rust Windows user-mode WinMM driver DLL (`midistage_winmm.dll`) compiled automatically by
/// `build.rs` and embedded directly inside the host Rust binary (`museason.exe`), so apps do not
/// need to ship loose `.dll` or external setup `.exe` files. Empty on non-Windows targets.
#[cfg(all(windows, not(midistage_winmm_dll_only)))]
pub const EMBEDDED_WINMM_DLL: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/midistage_winmm.dll"));

#[cfg(not(all(windows, not(midistage_winmm_dll_only))))]
pub const EMBEDDED_WINMM_DLL: &[u8] = &[];

#[cfg(not(midistage_winmm_dll_only))]
pub use bridge::{InboundMidiCallback, WinmmVirtualBridge};
pub use protocol::{
    inbound_pipe_name, outbound_pipe_name, sanitize_winmm_port_name, WinmmDriverStatus,
    WinmmWirePacket, DEFAULT_DLL_FILENAME, DEFAULT_PIPE_PREFIX, DEFAULT_PORT_NAME,
};
#[cfg(not(midistage_winmm_dll_only))]
pub use registry_setup::{install_embedded_driver, uninstall_embedded_driver};
pub use registry_setup::{
    default_installed_dll_path, install_driver, query_driver_status, read_configured_port_name,
    set_configured_port_name, set_in_process_port_name_override, uninstall_driver,
};
