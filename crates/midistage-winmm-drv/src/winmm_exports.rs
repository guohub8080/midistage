#![cfg(windows)]

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::protocol::{
    inbound_pipe_name, outbound_pipe_name, WinmmWirePacket, DEFAULT_PIPE_PREFIX,
};
use crate::registry_setup::read_configured_port_name;
use crate::win32_ffi::{
    to_wide_nul, CancelIoEx, CreateFileW, DefDriverProc, DriverCallback, FlushFileBuffers,
    MidiHdr, MidiInCapsA, MidiInCapsW, MidiOpenDesc, MidiOutCapsA, MidiOutCapsW, OwnedHandle,
    ReadFile, WriteFile, DCB_TYPEMASK, DRVCNF_OK, DRVM_DISABLE, DRVM_ENABLE, DRVM_EXIT, DRVM_INIT,
    DRVM_INIT_EX, DRV_CLOSE, DRV_CONFIGURE, DRV_DISABLE, DRV_ENABLE, DRV_EXITSESSION, DRV_FREE,
    DRV_INSTALL, DRV_LOAD, DRV_OPEN, DRV_POWER, DRV_QUERYCONFIGURE, DRV_REMOVE,
    FILE_ATTRIBUTE_NORMAL, GENERIC_READ, GENERIC_WRITE, MHDR_DONE, MHDR_INQUEUE, MIDM_ADDBUFFER,
    MIDM_CLOSE, MIDM_GETDEVCAPS, MIDM_GETNUMDEVS, MIDM_OPEN, MIDM_PREPARE, MIDM_RESET, MIDM_START,
    MIDM_STOP, MIDM_UNPREPARE, MIM_CLOSE, MIM_DATA, MIM_OPEN, MMSYSERR_BADDEVICEID,
    MMSYSERR_INVALHANDLE, MMSYSERR_INVALPARAM, MMSYSERR_NOERROR, MMSYSERR_NOTSUPPORTED,
    MM_PID_UNMAPPED, MM_UNMAPPED, MODM_CLOSE, MODM_DATA, MODM_GETDEVCAPS, MODM_GETNUMDEVS,
    MODM_LONGDATA, MODM_OPEN, MODM_PREPARE, MODM_RESET, MODM_UNPREPARE, MOD_MIDIPORT, MOM_CLOSE,
    MOM_DONE, MOM_OPEN, OPEN_EXISTING,
};

const DRIVER_VERSION: u32 = 0x0001_0000;

static PIPE_PREFIX_OVERRIDE: OnceLock<Mutex<Option<String>>> = OnceLock::new();

fn active_pipe_prefix() -> String {
    if let Ok(guard) = PIPE_PREFIX_OVERRIDE
        .get_or_init(|| Mutex::new(None))
        .lock()
    {
        if let Some(ref custom) = *guard {
            return custom.clone();
        }
    }
    DEFAULT_PIPE_PREFIX.to_owned()
}

/// Overrides the Named Pipe prefix used by the WinMM DLL entry points (for isolated testing).
pub fn set_driver_pipe_prefix_override(prefix: Option<&str>) {
    if let Ok(mut guard) = PIPE_PREFIX_OVERRIDE
        .get_or_init(|| Mutex::new(None))
        .lock()
    {
        *guard = prefix
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
    }
}

fn fill_wide_name_buf(dest: &mut [u16; 32], name: &str) {
    dest.fill(0);
    for (slot, unit) in dest.iter_mut().take(31).zip(name.encode_utf16()) {
        *slot = unit;
    }
}

fn fill_ascii_name_buf(dest: &mut [u8; 32], name: &str) {
    dest.fill(0);
    for (slot, byte) in dest.iter_mut().take(31).zip(name.as_bytes().iter().copied()) {
        *slot = if byte.is_ascii() { byte } else { b'?' };
    }
}

fn fire_callback(
    dw_callback: usize,
    open_flags: u32,
    h_midi: isize,
    msg: u32,
    dw_instance: usize,
    param1: usize,
    param2: usize,
) {
    let cb_flags = (open_flags >> 16) & 0xFFFF;
    if (cb_flags & DCB_TYPEMASK) == 0 || dw_callback == 0 {
        return;
    }
    unsafe {
        let _ = DriverCallback(
            dw_callback,
            cb_flags,
            h_midi,
            msg,
            dw_instance,
            param1,
            param2,
        );
    }
}

struct MidiOutClient {
    h_midi: isize,
    dw_callback: usize,
    dw_instance: usize,
    open_flags: u32,
    tx: Option<SyncSender<WinmmWirePacket>>,
    writer_thread: Option<JoinHandle<()>>,
}

struct MidiInClient {
    h_midi: isize,
    dw_callback: usize,
    dw_instance: usize,
    open_flags: u32,
    is_started: Arc<AtomicBool>,
    start_instant: Arc<Mutex<Instant>>,
    stop_flag: Arc<AtomicBool>,
    active_pipe: Arc<AtomicIsize>,
    reader_thread: Option<JoinHandle<()>>,
}

/// Standard Windows installable multimedia driver entry point (`mmiscapi.h`).
///
/// # Safety
/// Called by Windows `winmm.dll` following the standard WinMM installable driver C ABI.
#[no_mangle]
pub unsafe extern "system" fn DriverProc(
    dw_driver_id: usize,
    hdrvr: isize,
    u_msg: u32,
    l_param1: isize,
    l_param2: isize,
) -> isize {
    match u_msg {
        DRV_LOAD | DRV_ENABLE | DRV_OPEN | DRV_CLOSE | DRV_DISABLE | DRV_FREE
        | DRV_EXITSESSION | DRV_POWER => 1,
        DRV_INSTALL | DRV_REMOVE => DRVCNF_OK,
        DRV_QUERYCONFIGURE | DRV_CONFIGURE => 0,
        _ => DefDriverProc(dw_driver_id, hdrvr, u_msg, l_param1, l_param2),
    }
}

/// Standard WinMM MIDI Output driver entry point (`mmddk.h`).
///
/// External DAWs (Cubase, Ableton, FL Studio, Reaper) open our virtual port as a MIDI Output and
/// send MIDI messages via `MODM_DATA`; we forward them lock-free over a Named Pipe into `museason`.
///
/// # Safety
/// Called by Windows `winmm.dll` with valid WinMM message pointers according to `u_msg`.
#[no_mangle]
pub unsafe extern "system" fn modMessage(
    u_device_id: u32,
    u_msg: u32,
    dw_user: usize,
    dw_param1: usize,
    dw_param2: usize,
) -> u32 {
    match u_msg {
        MODM_GETNUMDEVS => 1,
        DRVM_INIT | DRVM_INIT_EX | DRVM_ENABLE | DRVM_DISABLE | DRVM_EXIT => MMSYSERR_NOERROR,
        MODM_GETDEVCAPS => {
            if u_device_id != 0 {
                return MMSYSERR_BADDEVICEID;
            }
            if dw_param1 == 0 || dw_param2 == 0 {
                return MMSYSERR_INVALPARAM;
            }
            let name = read_configured_port_name();
            let dst = dw_param1 as *mut u8;
            std::ptr::write_bytes(dst, 0, dw_param2);

            if dw_param2 >= std::mem::size_of::<MidiOutCapsW>() {
                let mut sz_pname = [0_u16; 32];
                fill_wide_name_buf(&mut sz_pname, &name);
                let caps = MidiOutCapsW {
                    w_mid: MM_UNMAPPED,
                    w_pid: MM_PID_UNMAPPED,
                    v_driver_version: DRIVER_VERSION,
                    sz_pname,
                    w_technology: MOD_MIDIPORT,
                    w_voices: 0,
                    w_notes: 0,
                    w_channel_mask: 0xFFFF,
                    dw_support: 0,
                };
                std::ptr::write_unaligned(dw_param1 as *mut MidiOutCapsW, caps);
                MMSYSERR_NOERROR
            } else if dw_param2 >= std::mem::size_of::<MidiOutCapsA>() {
                let mut sz_pname = [0_u8; 32];
                fill_ascii_name_buf(&mut sz_pname, &name);
                let caps = MidiOutCapsA {
                    w_mid: MM_UNMAPPED,
                    w_pid: MM_PID_UNMAPPED,
                    v_driver_version: DRIVER_VERSION,
                    sz_pname,
                    w_technology: MOD_MIDIPORT,
                    w_voices: 0,
                    w_notes: 0,
                    w_channel_mask: 0xFFFF,
                    dw_support: 0,
                };
                std::ptr::write_unaligned(dw_param1 as *mut MidiOutCapsA, caps);
                MMSYSERR_NOERROR
            } else {
                MMSYSERR_INVALPARAM
            }
        }
        MODM_OPEN => {
            if u_device_id != 0 {
                return MMSYSERR_BADDEVICEID;
            }
            if dw_user == 0 || dw_param1 == 0 {
                return MMSYSERR_INVALPARAM;
            }
            let desc = std::ptr::read_unaligned(dw_param1 as *const MidiOpenDesc);
            let open_flags = dw_param2 as u32;
            let pipe_path = inbound_pipe_name(&active_pipe_prefix());
            let (tx, rx) = mpsc::sync_channel::<WinmmWirePacket>(512);

            let writer_thread = std::thread::Builder::new()
                .name("midistage-drv-mod-tx".to_owned())
                .spawn(move || mod_pipe_writer_loop(&pipe_path, rx))
                .ok();

            let client = Box::new(MidiOutClient {
                h_midi: desc.h_midi,
                dw_callback: desc.dw_callback,
                dw_instance: desc.dw_instance,
                open_flags,
                tx: Some(tx),
                writer_thread,
            });
            let client_ptr = Box::into_raw(client) as usize;
            *(dw_user as *mut usize) = client_ptr;

            fire_callback(
                desc.dw_callback,
                open_flags,
                desc.h_midi,
                MOM_OPEN,
                desc.dw_instance,
                0,
                0,
            );
            MMSYSERR_NOERROR
        }
        MODM_CLOSE => {
            if dw_user == 0 {
                return MMSYSERR_INVALHANDLE;
            }
            let mut client = Box::from_raw(dw_user as *mut MidiOutClient);
            // Drop sender first so background pipe writer thread exits immediately.
            client.tx = None;
            if let Some(handle) = client.writer_thread.take() {
                let _ = handle.join();
            }
            fire_callback(
                client.dw_callback,
                client.open_flags,
                client.h_midi,
                MOM_CLOSE,
                client.dw_instance,
                0,
                0,
            );
            MMSYSERR_NOERROR
        }
        MODM_DATA => {
            if dw_user == 0 {
                return MMSYSERR_INVALHANDLE;
            }
            let client = &*(dw_user as *const MidiOutClient);
            if let (Some(ref tx), Some(pkt)) = (
                &client.tx,
                WinmmWirePacket::from_winmm_short_msg(dw_param1 as u32),
            ) {
                // Non-blocking try_send: NEVER stalls Cubase / DAW audio threads!
                let _ = tx.try_send(pkt);
            }
            MMSYSERR_NOERROR
        }
        MODM_LONGDATA => {
            if dw_user == 0 {
                return MMSYSERR_INVALHANDLE;
            }
            let client = &*(dw_user as *const MidiOutClient);
            if dw_param1 != 0 {
                let hdr_ptr = dw_param1 as *mut MidiHdr;
                let mut hdr = std::ptr::read_unaligned(hdr_ptr);
                hdr.dw_flags = (hdr.dw_flags & !MHDR_INQUEUE) | MHDR_DONE;
                std::ptr::write_unaligned(hdr_ptr, hdr);
                fire_callback(
                    client.dw_callback,
                    client.open_flags,
                    client.h_midi,
                    MOM_DONE,
                    client.dw_instance,
                    dw_param1,
                    0,
                );
            }
            MMSYSERR_NOERROR
        }
        MODM_RESET => MMSYSERR_NOERROR,
        MODM_PREPARE | MODM_UNPREPARE => MMSYSERR_NOTSUPPORTED,
        _ => MMSYSERR_NOTSUPPORTED,
    }
}

/// Standard WinMM MIDI Input driver entry point (`mmddk.h`).
///
/// External DAWs (Cubase, Ableton, FL Studio, Reaper) open our virtual port as a MIDI Input and
/// receive live MIDI emitted by `museason` / `midistage` via `DriverCallback(MIM_DATA, ...)`.
///
/// # Safety
/// Called by Windows `winmm.dll` with valid WinMM message pointers according to `u_msg`.
#[no_mangle]
pub unsafe extern "system" fn midMessage(
    u_device_id: u32,
    u_msg: u32,
    dw_user: usize,
    dw_param1: usize,
    dw_param2: usize,
) -> u32 {
    match u_msg {
        MIDM_GETNUMDEVS => 1,
        DRVM_INIT | DRVM_INIT_EX | DRVM_ENABLE | DRVM_DISABLE | DRVM_EXIT => MMSYSERR_NOERROR,
        MIDM_GETDEVCAPS => {
            if u_device_id != 0 {
                return MMSYSERR_BADDEVICEID;
            }
            if dw_param1 == 0 || dw_param2 == 0 {
                return MMSYSERR_INVALPARAM;
            }
            let name = read_configured_port_name();
            let dst = dw_param1 as *mut u8;
            std::ptr::write_bytes(dst, 0, dw_param2);

            if dw_param2 >= std::mem::size_of::<MidiInCapsW>() {
                let mut sz_pname = [0_u16; 32];
                fill_wide_name_buf(&mut sz_pname, &name);
                let caps = MidiInCapsW {
                    w_mid: MM_UNMAPPED,
                    w_pid: MM_PID_UNMAPPED,
                    v_driver_version: DRIVER_VERSION,
                    sz_pname,
                    dw_support: 0,
                };
                std::ptr::write_unaligned(dw_param1 as *mut MidiInCapsW, caps);
                MMSYSERR_NOERROR
            } else if dw_param2 >= std::mem::size_of::<MidiInCapsA>() {
                let mut sz_pname = [0_u8; 32];
                fill_ascii_name_buf(&mut sz_pname, &name);
                let caps = MidiInCapsA {
                    w_mid: MM_UNMAPPED,
                    w_pid: MM_PID_UNMAPPED,
                    v_driver_version: DRIVER_VERSION,
                    sz_pname,
                    dw_support: 0,
                };
                std::ptr::write_unaligned(dw_param1 as *mut MidiInCapsA, caps);
                MMSYSERR_NOERROR
            } else {
                MMSYSERR_INVALPARAM
            }
        }
        MIDM_OPEN => {
            if u_device_id != 0 {
                return MMSYSERR_BADDEVICEID;
            }
            if dw_user == 0 || dw_param1 == 0 {
                return MMSYSERR_INVALPARAM;
            }
            let desc = std::ptr::read_unaligned(dw_param1 as *const MidiOpenDesc);
            let open_flags = dw_param2 as u32;
            let pipe_path = outbound_pipe_name(&active_pipe_prefix());

            let is_started = Arc::new(AtomicBool::new(false));
            let start_instant = Arc::new(Mutex::new(Instant::now()));
            let stop_flag = Arc::new(AtomicBool::new(false));
            let active_pipe = Arc::new(AtomicIsize::new(0));

            let is_started_t = Arc::clone(&is_started);
            let start_instant_t = Arc::clone(&start_instant);
            let stop_flag_t = Arc::clone(&stop_flag);
            let active_pipe_t = Arc::clone(&active_pipe);

            let reader_thread = std::thread::Builder::new()
                .name("midistage-drv-mid-rx".to_owned())
                .spawn(move || {
                    mid_pipe_reader_loop(
                        &pipe_path,
                        desc.h_midi,
                        desc.dw_callback,
                        desc.dw_instance,
                        open_flags,
                        is_started_t,
                        start_instant_t,
                        stop_flag_t,
                        active_pipe_t,
                    );
                })
                .ok();

            let client = Box::new(MidiInClient {
                h_midi: desc.h_midi,
                dw_callback: desc.dw_callback,
                dw_instance: desc.dw_instance,
                open_flags,
                is_started,
                start_instant,
                stop_flag,
                active_pipe,
                reader_thread,
            });
            let client_ptr = Box::into_raw(client) as usize;
            *(dw_user as *mut usize) = client_ptr;

            fire_callback(
                desc.dw_callback,
                open_flags,
                desc.h_midi,
                MIM_OPEN,
                desc.dw_instance,
                0,
                0,
            );
            MMSYSERR_NOERROR
        }
        MIDM_CLOSE => {
            if dw_user == 0 {
                return MMSYSERR_INVALHANDLE;
            }
            let mut client = Box::from_raw(dw_user as *mut MidiInClient);
            client.is_started.store(false, Ordering::SeqCst);
            client.stop_flag.store(true, Ordering::SeqCst);
            let raw_pipe = client.active_pipe.load(Ordering::SeqCst);
            if raw_pipe != 0 {
                let _ = CancelIoEx(raw_pipe, std::ptr::null());
            }
            if let Some(handle) = client.reader_thread.take() {
                let _ = handle.join();
            }
            fire_callback(
                client.dw_callback,
                client.open_flags,
                client.h_midi,
                MIM_CLOSE,
                client.dw_instance,
                0,
                0,
            );
            MMSYSERR_NOERROR
        }
        MIDM_START => {
            if dw_user == 0 {
                return MMSYSERR_INVALHANDLE;
            }
            let client = &*(dw_user as *const MidiInClient);
            if let Ok(mut guard) = client.start_instant.lock() {
                *guard = Instant::now();
            }
            client.is_started.store(true, Ordering::SeqCst);
            MMSYSERR_NOERROR
        }
        MIDM_STOP | MIDM_RESET => {
            if dw_user == 0 {
                return MMSYSERR_INVALHANDLE;
            }
            let client = &*(dw_user as *const MidiInClient);
            client.is_started.store(false, Ordering::SeqCst);
            MMSYSERR_NOERROR
        }
        MIDM_ADDBUFFER => MMSYSERR_NOERROR,
        MIDM_PREPARE | MIDM_UNPREPARE => MMSYSERR_NOTSUPPORTED,
        _ => MMSYSERR_NOTSUPPORTED,
    }
}

fn mod_pipe_writer_loop(pipe_path: &str, rx: mpsc::Receiver<WinmmWirePacket>) {
    let pipe_w = to_wide_nul(pipe_path);
    let mut active_pipe: Option<OwnedHandle> = None;

    while let Ok(first_pkt) = rx.recv() {
        let mut batch = Vec::with_capacity(32);
        batch.extend_from_slice(&first_pkt.to_bytes());
        while let Ok(more) = rx.try_recv() {
            batch.extend_from_slice(&more.to_bytes());
            if batch.len() >= 256 {
                break;
            }
        }

        if active_pipe.is_none() {
            active_pipe = OwnedHandle::from_raw(unsafe {
                CreateFileW(
                    pipe_w.as_ptr(),
                    GENERIC_WRITE,
                    0,
                    std::ptr::null_mut(),
                    OPEN_EXISTING,
                    FILE_ATTRIBUTE_NORMAL,
                    0,
                )
            });
        }

        if let Some(ref handle) = active_pipe {
            let mut written: u32 = 0;
            let ok = unsafe {
                WriteFile(
                    handle.raw(),
                    batch.as_ptr() as *const c_void,
                    batch.len() as u32,
                    &mut written,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 || (written as usize) != batch.len() {
                active_pipe = None;
            } else {
                unsafe {
                    let _ = FlushFileBuffers(handle.raw());
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn mid_pipe_reader_loop(
    pipe_path: &str,
    h_midi: isize,
    dw_callback: usize,
    dw_instance: usize,
    open_flags: u32,
    is_started: Arc<AtomicBool>,
    start_instant: Arc<Mutex<Instant>>,
    stop_flag: Arc<AtomicBool>,
    active_pipe: Arc<AtomicIsize>,
) {
    let pipe_w = to_wide_nul(pipe_path);
    let mut buf = [0_u8; 256];

    while !stop_flag.load(Ordering::SeqCst) {
        let Some(handle) = OwnedHandle::from_raw(unsafe {
            CreateFileW(
                pipe_w.as_ptr(),
                GENERIC_READ,
                0,
                std::ptr::null_mut(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                0,
            )
        }) else {
            std::thread::sleep(Duration::from_millis(40));
            continue;
        };

        active_pipe.store(handle.raw(), Ordering::SeqCst);
        let mut leftover = [0_u8; WinmmWirePacket::SIZE];
        let mut leftover_len = 0_usize;

        while !stop_flag.load(Ordering::SeqCst) {
            let mut read_bytes: u32 = 0;
            let ok = unsafe {
                ReadFile(
                    handle.raw(),
                    buf.as_mut_ptr() as *mut c_void,
                    buf.len() as u32,
                    &mut read_bytes,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 || read_bytes == 0 {
                break;
            }
            for &byte in &buf[..read_bytes as usize] {
                leftover[leftover_len] = byte;
                leftover_len += 1;
                if leftover_len == WinmmWirePacket::SIZE {
                    leftover_len = 0;
                    if is_started.load(Ordering::Relaxed) {
                        if let Some(pkt) = WinmmWirePacket::from_bytes(leftover) {
                            let elapsed_ms = start_instant
                                .lock()
                                .map(|t| t.elapsed().as_millis() as usize)
                                .unwrap_or(0);
                            fire_callback(
                                dw_callback,
                                open_flags,
                                h_midi,
                                MIM_DATA,
                                dw_instance,
                                pkt.to_winmm_short_msg() as usize,
                                elapsed_ms,
                            );
                        }
                    }
                }
            }
        }

        active_pipe.store(0, Ordering::SeqCst);
    }
}

unsafe fn read_wide_cstr(ptr: *const u16) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let mut len = 0_usize;
    while len < 4096 && *ptr.add(len) != 0 {
        len += 1;
    }
    let slice = std::slice::from_raw_parts(ptr, len);
    String::from_utf16_lossy(slice)
}

fn write_setup_feedback(path_str: &str, content: &str) {
    if !path_str.is_empty() {
        let _ = std::fs::write(std::path::PathBuf::from(path_str), content);
    }
}

/// Elevated `rundll32.exe` entry point invoked by `install_embedded_driver` (single UAC prompt,
/// zero external setup `.exe` needed).
/// Payload format: `<hex_src_dll_path>|<hex_port_name>|<hex_result_file_path>`.
///
/// # Safety
/// Called by Windows `rundll32.exe` following the standard `EntryPointW` ABI.
#[no_mangle]
pub unsafe extern "system" fn MidiStageInstallW(
    _hwnd: isize,
    _hinst: isize,
    lpsz_cmd_line: *const u16,
    _n_cmd_show: i32,
) {
    let raw = read_wide_cstr(lpsz_cmd_line);
    let mut parts = raw.trim().split('|');
    let src_hex = parts.next().unwrap_or("");
    let name_hex = parts.next().unwrap_or("");
    let result_hex = parts.next().unwrap_or("");

    let result_path = crate::registry_setup::hex_decode(result_hex)
        .ok()
        .and_then(|b| String::from_utf8(b).ok())
        .unwrap_or_default();

    let res = (|| -> Result<(), String> {
        let src_bytes = crate::registry_setup::hex_decode(src_hex)?;
        let src_path_str =
            String::from_utf8(src_bytes).map_err(|_| "invalid UTF-8 source DLL path".to_owned())?;
        let name_bytes = crate::registry_setup::hex_decode(name_hex)?;
        let port_name =
            String::from_utf8(name_bytes).map_err(|_| "invalid UTF-8 port name".to_owned())?;
        let src_path = std::path::PathBuf::from(src_path_str);
        let _ = crate::registry_setup::copy_and_install_driver_from_file(&src_path, &port_name)?;
        Ok(())
    })();

    match res {
        Ok(()) => write_setup_feedback(&result_path, "OK"),
        Err(err) => write_setup_feedback(&result_path, &format!("ERR:{err}")),
    }
}

/// Elevated `rundll32.exe` entry point invoked by `uninstall_embedded_driver`.
/// Payload format: `<hex_result_file_path>`.
///
/// # Safety
/// Called by Windows `rundll32.exe` following the standard `EntryPointW` ABI.
#[no_mangle]
pub unsafe extern "system" fn MidiStageUninstallW(
    _hwnd: isize,
    _hinst: isize,
    lpsz_cmd_line: *const u16,
    _n_cmd_show: i32,
) {
    let raw = read_wide_cstr(lpsz_cmd_line);
    let result_path = crate::registry_setup::hex_decode(raw.trim())
        .ok()
        .and_then(|b| String::from_utf8(b).ok())
        .unwrap_or_default();

    match crate::registry_setup::uninstall_driver_and_cleanup() {
        Ok(_) => write_setup_feedback(&result_path, "OK"),
        Err(err) => write_setup_feedback(&result_path, &format!("ERR:{err}")),
    }
}

#[cfg(all(test, not(midistage_winmm_dll_only)))]
mod tests {
    use super::*;
    use crate::bridge::WinmmVirtualBridge;
    use crate::registry_setup::set_in_process_port_name_override;
    use crate::win32_ffi::from_wide_slice;

    const CALLBACK_FUNCTION: usize = 0x0003_0000;

    struct CallbackCapture {
        events: Mutex<Vec<(u32, usize)>>,
    }

    unsafe extern "system" fn test_midi_in_callback(
        _h_midi: isize,
        u_msg: u32,
        dw_instance: usize,
        dw_param1: usize,
        _dw_param2: usize,
    ) {
        if dw_instance == 0 {
            return;
        }
        let cap = &*(dw_instance as *const CallbackCapture);
        if let Ok(mut guard) = cap.events.lock() {
            guard.push((u_msg, dw_param1));
        }
    }

    #[test]
    fn full_windows_bidirectional_winmm_driver_round_trip_with_custom_name() {
        let pipe_prefix = format!("midistage-test-{}", std::process::id());
        set_driver_pipe_prefix_override(Some(&pipe_prefix));
        set_in_process_port_name_override(Some("museason")).expect("set custom display name");

        // 1. Verify DriverProc lifecycle and custom device display name in BOTH caps structs.
        unsafe {
            assert_eq!(DriverProc(0, 0, DRV_LOAD, 0, 0), 1);
            assert_eq!(DriverProc(0, 0, DRV_OPEN, 0, 0), 1);
            assert_eq!(modMessage(0, MODM_GETNUMDEVS, 0, 0, 0), 1);
            assert_eq!(midMessage(0, MIDM_GETNUMDEVS, 0, 0, 0), 1);

            let mut out_caps: MidiOutCapsW = std::mem::zeroed();
            assert_eq!(
                modMessage(
                    0,
                    MODM_GETDEVCAPS,
                    0,
                    std::ptr::addr_of_mut!(out_caps) as usize,
                    std::mem::size_of::<MidiOutCapsW>(),
                ),
                MMSYSERR_NOERROR
            );
            let out_name = out_caps.sz_pname;
            assert_eq!(from_wide_slice(&out_name), "museason");

            let mut in_caps: MidiInCapsW = std::mem::zeroed();
            assert_eq!(
                midMessage(
                    0,
                    MIDM_GETDEVCAPS,
                    0,
                    std::ptr::addr_of_mut!(in_caps) as usize,
                    std::mem::size_of::<MidiInCapsW>(),
                ),
                MMSYSERR_NOERROR
            );
            let in_name = in_caps.sz_pname;
            assert_eq!(from_wide_slice(&in_name), "museason");
        }

        // 2. Start host-side bidirectional Named Pipe bridge (simulating running `museason`).
        let bridge = WinmmVirtualBridge::start(Some(&pipe_prefix)).expect("start bridge");
        let received_by_host: Arc<Mutex<Vec<(u8, u8, u8)>>> = Arc::new(Mutex::new(Vec::new()));
        let recv_clone = Arc::clone(&received_by_host);
        bridge.set_inbound_callback(Some(Arc::new(move |s, d1, d2| {
            if let Ok(mut guard) = recv_clone.lock() {
                guard.push((s, d1, d2));
            }
        })));

        // Allow accept loops a brief moment to create the initial server pipe instances.
        std::thread::sleep(Duration::from_millis(30));

        // 3. Simulate external DAW sending MIDI into `museason` via modMessage (MODM_OPEN + MODM_DATA).
        let mut mod_user: usize = 0;
        let mod_desc = MidiOpenDesc {
            h_midi: 0x1111,
            dw_callback: 0,
            dw_instance: 0,
            dn_dev_node: 0,
            c_ids: 0,
            rg_ids: [crate::win32_ffi::MidiOpenStrmId {
                dw_stream_id: 0,
                u_device_id: 0,
            }],
        };
        unsafe {
            assert_eq!(
                modMessage(
                    0,
                    MODM_OPEN,
                    std::ptr::addr_of_mut!(mod_user) as usize,
                    std::ptr::addr_of!(mod_desc) as usize,
                    0,
                ),
                MMSYSERR_NOERROR
            );
            assert_ne!(mod_user, 0);
            // Send Note On C4 vel 100 (0x00643C90) from DAW -> museason
            assert_eq!(
                modMessage(0, MODM_DATA, mod_user, 0x0064_3C90, 0),
                MMSYSERR_NOERROR
            );
        }

        for _ in 0..40 {
            if received_by_host
                .lock()
                .map(|g| !g.is_empty())
                .unwrap_or(false)
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(
            *received_by_host.lock().expect("host midi in lock"),
            vec![(0x90, 60, 100)]
        );

        // 4. Simulate external DAW listening to `museason` via midMessage + real winmm DriverCallback!
        let capture = Box::new(CallbackCapture {
            events: Mutex::new(Vec::new()),
        });
        let capture_ptr = Box::as_ref(&capture) as *const CallbackCapture as usize;
        let mut mid_user: usize = 0;
        let mid_desc = MidiOpenDesc {
            h_midi: 0x2222,
            dw_callback: test_midi_in_callback as *const () as usize,
            dw_instance: capture_ptr,
            dn_dev_node: 0,
            c_ids: 0,
            rg_ids: [crate::win32_ffi::MidiOpenStrmId {
                dw_stream_id: 0,
                u_device_id: 0,
            }],
        };
        unsafe {
            assert_eq!(
                midMessage(
                    0,
                    MIDM_OPEN,
                    std::ptr::addr_of_mut!(mid_user) as usize,
                    std::ptr::addr_of!(mid_desc) as usize,
                    CALLBACK_FUNCTION,
                ),
                MMSYSERR_NOERROR
            );
            assert_eq!(midMessage(0, MIDM_START, mid_user, 0, 0), MMSYSERR_NOERROR);
        }

        // Wait until the DLL reader connects to the host outbound pipe.
        for _ in 0..40 {
            if bridge.connected_output_client_count() > 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(bridge.connected_output_client_count() >= 1);

        // Host (`museason`) sends Note On G4 ch2 vel 112 -> external DAW receives MIM_DATA!
        bridge.send_midi(0x92, 67, 112);

        for _ in 0..40 {
            let has_data = capture
                .events
                .lock()
                .map(|g| g.iter().any(|&(m, _)| m == MIM_DATA))
                .unwrap_or(false);
            if has_data {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }

        let events = capture.events.lock().expect("capture lock").clone();
        assert!(events.contains(&(MIM_OPEN, 0)));
        assert!(events.contains(&(MIM_DATA, 0x0070_4392)));

        // 5. Clean teardown without hangs or leaks.
        unsafe {
            assert_eq!(midMessage(0, MIDM_STOP, mid_user, 0, 0), MMSYSERR_NOERROR);
            assert_eq!(midMessage(0, MIDM_CLOSE, mid_user, 0, 0), MMSYSERR_NOERROR);
            assert_eq!(modMessage(0, MODM_CLOSE, mod_user, 0, 0), MMSYSERR_NOERROR);
        }
        drop(bridge);
        set_in_process_port_name_override(None).expect("clear override");
        set_driver_pipe_prefix_override(None);
    }

    #[test]
    fn embedded_winmm_dll_loads_in_windows_and_exports_all_winmm_and_setup_symbols() {
        use crate::registry_setup::{hex_decode, hex_encode, write_dll_bytes_resilient};
        use crate::win32_ffi::{FreeLibrary, GetProcAddress, LoadLibraryW};

        // 1. Hex payload round-trip for Chinese / space-containing display names.
        let sample = "我的虚拟钢琴 museason";
        let decoded = String::from_utf8(hex_decode(&hex_encode(sample.as_bytes())).expect("hex"))
            .expect("utf8");
        assert_eq!(decoded, sample);

        // 2. Verify EMBEDDED_WINMM_DLL was compiled by build.rs and starts with PE "MZ" header.
        let dll_bytes = crate::EMBEDDED_WINMM_DLL;
        assert!(
            dll_bytes.len() > 16 * 1024,
            "embedded DLL unexpectedly small: {} bytes",
            dll_bytes.len()
        );
        assert_eq!(&dll_bytes[0..2], b"MZ");

        // 3. Extract to a test temp dir, load via real Win32 LoadLibraryW, and inspect all 5 exports!
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let temp_dir = std::env::temp_dir().join(format!(
            "midistage-embedded-dll-test-{}-{unique}",
            std::process::id()
        ));
        let dll_path = temp_dir.join("midistage_winmm.dll");
        write_dll_bytes_resilient(&dll_path, dll_bytes).expect("extract embedded DLL");
        // Second write with identical bytes should be an idempotent no-op.
        write_dll_bytes_resilient(&dll_path, dll_bytes).expect("idempotent re-extract");

        let path_w = to_wide_nul(&dll_path.to_string_lossy());
        let hmod = unsafe { LoadLibraryW(path_w.as_ptr()) };
        assert_ne!(hmod, 0, "LoadLibraryW failed on embedded midistage_winmm.dll");

        let required_exports = [
            c"DriverProc",
            c"modMessage",
            c"midMessage",
            c"MidiStageInstallW",
            c"MidiStageUninstallW",
        ];
        for sym in required_exports {
            let proc = unsafe { GetProcAddress(hmod, sym.as_ptr() as *const u8) };
            assert!(
                !proc.is_null(),
                "missing export {:?} in embedded midistage_winmm.dll",
                sym
            );
        }

        // 4. Invoke modMessage(MODM_GETNUMDEVS) directly on the loaded embedded DLL!
        type ModMsgFn = unsafe extern "system" fn(u32, u32, usize, usize, usize) -> u32;
        let mod_proc = unsafe { GetProcAddress(hmod, c"modMessage".as_ptr() as *const u8) };
        let mod_fn: ModMsgFn = unsafe { std::mem::transmute(mod_proc) };
        let num_devs = unsafe { mod_fn(0, MODM_GETNUMDEVS, 0, 0, 0) };
        assert_eq!(num_devs, 1);

        let mut caps: MidiOutCapsW = unsafe { std::mem::zeroed() };
        let rc = unsafe {
            mod_fn(
                0,
                MODM_GETDEVCAPS,
                0,
                std::ptr::addr_of_mut!(caps) as usize,
                std::mem::size_of::<MidiOutCapsW>(),
            )
        };
        assert_eq!(rc, MMSYSERR_NOERROR);
        let raw_name = caps.sz_pname;
        assert!(!from_wide_slice(&raw_name).is_empty());

        unsafe {
            assert_ne!(FreeLibrary(hmod), 0);
        }
        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}
