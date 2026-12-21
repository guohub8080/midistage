#![cfg(windows)]

use std::ffi::c_void;

// --- Win32 Handle / Error / Pipe Constants ---
pub const INVALID_HANDLE_VALUE: isize = -1;
pub const ERROR_PIPE_CONNECTED: u32 = 535;
pub const ERROR_SUCCESS: u32 = 0;
pub const ERROR_CANCELLED: u32 = 1223;
pub const SEE_MASK_NOCLOSEPROCESS: u32 = 0x0000_0040;
pub const SW_HIDE: i32 = 0;
pub const WAIT_OBJECT_0: u32 = 0;

#[repr(C)]
pub struct ShellExecuteInfoW {
    pub cb_size: u32,
    pub f_mask: u32,
    pub hwnd: isize,
    pub lp_verb: *const u16,
    pub lp_file: *const u16,
    pub lp_parameters: *const u16,
    pub lp_directory: *const u16,
    pub n_show: i32,
    pub h_inst_app: isize,
    pub lp_id_list: *mut c_void,
    pub lp_class: *const u16,
    pub hkey_class: isize,
    pub dw_hot_key: u32,
    pub h_icon_or_monitor: isize,
    pub h_process: isize,
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(std::mem::size_of::<ShellExecuteInfoW>() == 112);
#[cfg(target_pointer_width = "32")]
const _: () = assert!(std::mem::size_of::<ShellExecuteInfoW>() == 60);

pub const GENERIC_READ: u32 = 0x8000_0000;
pub const GENERIC_WRITE: u32 = 0x4000_0000;
pub const OPEN_EXISTING: u32 = 3;
pub const FILE_ATTRIBUTE_NORMAL: u32 = 0x0000_0080;

pub const PIPE_ACCESS_INBOUND: u32 = 0x0000_0001;
pub const PIPE_ACCESS_OUTBOUND: u32 = 0x0000_0002;
pub const PIPE_TYPE_BYTE: u32 = 0x0000_0000;
pub const PIPE_READMODE_BYTE: u32 = 0x0000_0000;
pub const PIPE_WAIT: u32 = 0x0000_0000;
pub const PIPE_UNLIMITED_INSTANCES: u32 = 255;

// --- Registry Constants ---
pub const HKEY_CURRENT_USER: isize = -2147483647_i32 as isize; // 0x80000001
pub const HKEY_LOCAL_MACHINE: isize = -2147483646_i32 as isize; // 0x80000002
pub const KEY_READ: u32 = 0x0002_0019;
pub const KEY_WRITE: u32 = 0x0002_0006;
pub const KEY_WOW64_64KEY: u32 = 0x0100;
pub const REG_SZ: u32 = 1;

// --- WinMM DriverProc Messages (mmiscapi.h / mmddk.h) ---
pub const DRV_LOAD: u32 = 0x0001;
pub const DRV_ENABLE: u32 = 0x0002;
pub const DRV_OPEN: u32 = 0x0003;
pub const DRV_CLOSE: u32 = 0x0004;
pub const DRV_DISABLE: u32 = 0x0005;
pub const DRV_FREE: u32 = 0x0006;
pub const DRV_CONFIGURE: u32 = 0x0007;
pub const DRV_QUERYCONFIGURE: u32 = 0x0008;
pub const DRV_INSTALL: u32 = 0x0009;
pub const DRV_REMOVE: u32 = 0x000A;
pub const DRV_EXITSESSION: u32 = 0x000B;
pub const DRV_POWER: u32 = 0x000F;
pub const DRVCNF_OK: isize = 0x0001;

// --- WinMM Error Codes (mmsyscom.h) ---
pub const MMSYSERR_NOERROR: u32 = 0;
pub const MMSYSERR_BADDEVICEID: u32 = 2;
pub const MMSYSERR_INVALHANDLE: u32 = 5;
pub const MMSYSERR_NOTSUPPORTED: u32 = 8;
pub const MMSYSERR_INVALPARAM: u32 = 11;

// --- WinMM modMessage / midMessage IDs (mmddk.h 10.0.26100.0) ---
pub const DRVM_INIT: u32 = 100;
pub const DRVM_EXIT: u32 = 101;
pub const DRVM_DISABLE: u32 = 102;
pub const DRVM_ENABLE: u32 = 103;
pub const DRVM_INIT_EX: u32 = 104;

pub const MODM_GETNUMDEVS: u32 = 1;
pub const MODM_GETDEVCAPS: u32 = 2;
pub const MODM_OPEN: u32 = 3;
pub const MODM_CLOSE: u32 = 4;
pub const MODM_PREPARE: u32 = 5;
pub const MODM_UNPREPARE: u32 = 6;
pub const MODM_DATA: u32 = 7;
pub const MODM_LONGDATA: u32 = 8;
pub const MODM_RESET: u32 = 9;

pub const MIDM_GETNUMDEVS: u32 = 53;
pub const MIDM_GETDEVCAPS: u32 = 54;
pub const MIDM_OPEN: u32 = 55;
pub const MIDM_CLOSE: u32 = 56;
pub const MIDM_PREPARE: u32 = 57;
pub const MIDM_UNPREPARE: u32 = 58;
pub const MIDM_ADDBUFFER: u32 = 59;
pub const MIDM_START: u32 = 60;
pub const MIDM_STOP: u32 = 61;
pub const MIDM_RESET: u32 = 62;

// --- WinMM Callback Messages (mmeapi.h) ---
pub const MIM_OPEN: u32 = 0x03C1;
pub const MIM_CLOSE: u32 = 0x03C2;
pub const MIM_DATA: u32 = 0x03C3;
pub const MOM_OPEN: u32 = 0x03C7;
pub const MOM_CLOSE: u32 = 0x03C8;
pub const MOM_DONE: u32 = 0x03C9;

pub const MM_UNMAPPED: u16 = 0xFFFF;
pub const MM_PID_UNMAPPED: u16 = 0xFFFF;
pub const MOD_MIDIPORT: u16 = 1;
pub const MHDR_DONE: u32 = 0x0000_0001;
pub const MHDR_INQUEUE: u32 = 0x0000_0004;

pub const DCB_TYPEMASK: u32 = 0x0007;

// --- Packed WinMM C ABI Structs (`#include "pshpack1.h"` in mmeapi.h & mmddk.h) ---

#[repr(C, packed(1))]
#[derive(Clone, Copy)]
pub struct MidiOutCapsW {
    pub w_mid: u16,
    pub w_pid: u16,
    pub v_driver_version: u32,
    pub sz_pname: [u16; 32],
    pub w_technology: u16,
    pub w_voices: u16,
    pub w_notes: u16,
    pub w_channel_mask: u16,
    pub dw_support: u32,
}

#[repr(C, packed(1))]
#[derive(Clone, Copy)]
pub struct MidiOutCapsA {
    pub w_mid: u16,
    pub w_pid: u16,
    pub v_driver_version: u32,
    pub sz_pname: [u8; 32],
    pub w_technology: u16,
    pub w_voices: u16,
    pub w_notes: u16,
    pub w_channel_mask: u16,
    pub dw_support: u32,
}

#[repr(C, packed(1))]
#[derive(Clone, Copy)]
pub struct MidiInCapsW {
    pub w_mid: u16,
    pub w_pid: u16,
    pub v_driver_version: u32,
    pub sz_pname: [u16; 32],
    pub dw_support: u32,
}

#[repr(C, packed(1))]
#[derive(Clone, Copy)]
pub struct MidiInCapsA {
    pub w_mid: u16,
    pub w_pid: u16,
    pub v_driver_version: u32,
    pub sz_pname: [u8; 32],
    pub dw_support: u32,
}

#[repr(C, packed(1))]
#[derive(Clone, Copy)]
pub struct MidiOpenStrmId {
    pub dw_stream_id: u32,
    pub u_device_id: u32,
}

#[repr(C, packed(1))]
#[derive(Clone, Copy)]
pub struct MidiOpenDesc {
    pub h_midi: isize,
    pub dw_callback: usize,
    pub dw_instance: usize,
    pub dn_dev_node: usize,
    pub c_ids: u32,
    pub rg_ids: [MidiOpenStrmId; 1],
}

#[repr(C, packed(1))]
#[derive(Clone, Copy)]
pub struct MidiHdr {
    pub lp_data: *mut u8,
    pub dw_buffer_length: u32,
    pub dw_bytes_recorded: u32,
    pub dw_user: usize,
    pub dw_flags: u32,
    pub lp_next: *mut MidiHdr,
    pub reserved: usize,
    pub dw_offset: u32,
    pub dw_reserved: [usize; 8],
}

// Compile-time ABI layout verification against Windows SDK 10.0.26100.0 `mmeapi.h`.
const _: () = assert!(std::mem::size_of::<MidiOutCapsW>() == 84);
const _: () = assert!(std::mem::size_of::<MidiOutCapsA>() == 52);
const _: () = assert!(std::mem::size_of::<MidiInCapsW>() == 76);
const _: () = assert!(std::mem::size_of::<MidiInCapsA>() == 44);

/// RAII wrapper for a Win32 `HANDLE`.
pub struct OwnedHandle(isize);

impl OwnedHandle {
    pub fn from_raw(raw: isize) -> Option<Self> {
        if raw == 0 || raw == INVALID_HANDLE_VALUE {
            None
        } else {
            Some(Self(raw))
        }
    }

    pub fn raw(&self) -> isize {
        self.0
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if self.0 != 0 && self.0 != INVALID_HANDLE_VALUE {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

pub fn to_wide_nul(s: &str) -> Vec<u16> {
    let mut wide: Vec<u16> = s.encode_utf16().collect();
    wide.push(0);
    wide
}

pub fn from_wide_slice(slice: &[u16]) -> String {
    let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
    String::from_utf16_lossy(&slice[..end])
}

#[link(name = "kernel32")]
extern "system" {
    pub fn CreateNamedPipeW(
        lp_name: *const u16,
        dw_open_mode: u32,
        dw_pipe_mode: u32,
        n_max_instances: u32,
        n_out_buffer_size: u32,
        n_in_buffer_size: u32,
        n_default_time_out: u32,
        lp_security_attributes: *mut c_void,
    ) -> isize;

    pub fn ConnectNamedPipe(h_named_pipe: isize, lp_overlapped: *mut c_void) -> i32;
    pub fn DisconnectNamedPipe(h_named_pipe: isize) -> i32;

    pub fn CreateFileW(
        lp_file_name: *const u16,
        dw_desired_access: u32,
        dw_share_mode: u32,
        lp_security_attributes: *mut c_void,
        dw_creation_disposition: u32,
        dw_flags_and_attributes: u32,
        h_template_file: isize,
    ) -> isize;

    pub fn ReadFile(
        h_file: isize,
        lp_buffer: *mut c_void,
        n_number_of_bytes_to_read: u32,
        lp_number_of_bytes_read: *mut u32,
        lp_overlapped: *mut c_void,
    ) -> i32;

    pub fn WriteFile(
        h_file: isize,
        lp_buffer: *const c_void,
        n_number_of_bytes_to_write: u32,
        lp_number_of_bytes_written: *mut u32,
        lp_overlapped: *mut c_void,
    ) -> i32;

    pub fn FlushFileBuffers(h_file: isize) -> i32;
    pub fn CancelIoEx(h_file: isize, lp_overlapped: *const c_void) -> i32;
    pub fn WaitForSingleObject(h_handle: isize, dw_milliseconds: u32) -> u32;
    pub fn CloseHandle(h_object: isize) -> i32;
    pub fn GetLastError() -> u32;
    pub fn LoadLibraryW(lp_lib_file_name: *const u16) -> isize;
    pub fn GetProcAddress(h_module: isize, lp_proc_name: *const u8) -> *const c_void;
    pub fn FreeLibrary(h_lib_module: isize) -> i32;
}

#[cfg(not(midistage_winmm_dll_only))]
#[link(name = "shell32")]
extern "system" {
    pub fn ShellExecuteExW(p_exec_info: *mut ShellExecuteInfoW) -> i32;
}

#[link(name = "winmm")]
extern "system" {
    pub fn DefDriverProc(
        dw_driver_id: usize,
        hdrvr: isize,
        u_msg: u32,
        l_param1: isize,
        l_param2: isize,
    ) -> isize;

    pub fn DriverCallback(
        dw_callback: usize,
        dw_flags: u32,
        h_device: isize,
        dw_msg: u32,
        dw_user: usize,
        dw_param1: usize,
        dw_param2: usize,
    ) -> i32;
}

#[link(name = "advapi32")]
extern "system" {
    pub fn RegOpenKeyExW(
        h_key: isize,
        lp_sub_key: *const u16,
        ul_options: u32,
        sam_desired: u32,
        phk_result: *mut isize,
    ) -> i32;

    pub fn RegCreateKeyExW(
        h_key: isize,
        lp_sub_key: *const u16,
        reserved: u32,
        lp_class: *const u16,
        dw_options: u32,
        sam_desired: u32,
        lp_security_attributes: *mut c_void,
        phk_result: *mut isize,
        lpdw_disposition: *mut u32,
    ) -> i32;

    pub fn RegQueryValueExW(
        h_key: isize,
        lp_value_name: *const u16,
        lp_reserved: *mut u32,
        lp_type: *mut u32,
        lp_data: *mut u8,
        lpcb_data: *mut u32,
    ) -> i32;

    pub fn RegSetValueExW(
        h_key: isize,
        lp_value_name: *const u16,
        reserved: u32,
        dw_type: u32,
        lp_data: *const u8,
        cb_data: u32,
    ) -> i32;

    pub fn RegDeleteValueW(h_key: isize, lp_value_name: *const u16) -> i32;
    pub fn RegCloseKey(h_key: isize) -> i32;
}
