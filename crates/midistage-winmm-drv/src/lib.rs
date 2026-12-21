pub mod bridge;
pub mod protocol;
pub mod registry_setup;

#[cfg(windows)]
pub mod win32_ffi;

#[cfg(windows)]
pub mod winmm_exports;

pub use bridge::{InboundMidiCallback, WinmmVirtualBridge};
pub use protocol::{
    inbound_pipe_name, outbound_pipe_name, sanitize_winmm_port_name, WinmmDriverStatus,
    WinmmWirePacket, DEFAULT_DLL_FILENAME, DEFAULT_PIPE_PREFIX, DEFAULT_PORT_NAME,
};
pub use registry_setup::{
    install_driver, query_driver_status, read_configured_port_name, set_configured_port_name,
    set_in_process_port_name_override, uninstall_driver,
};
