use std::env;
#[cfg(windows)]
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use crate::protocol::{
    sanitize_winmm_port_name, WinmmDriverStatus, DEFAULT_DLL_FILENAME, DEFAULT_PORT_NAME,
};

#[cfg(windows)]
const DRIVERS32_SUBKEY: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Drivers32";
#[cfg(windows)]
const CONFIG_SUBKEY: &str = r"SOFTWARE\MidiStage\WinmmVirtualDriver";
#[cfg(windows)]
const PORT_NAME_VALUE: &str = "PortName";
#[cfg(windows)]
const DRIVER_FILENAME_MARKER: &str = "midistage_winmm";
const INSTALL_DIR_NAME: &str = "MidiStage";
#[cfg(windows)]
const OLD_DLL_FILENAME: &str = "midistage_winmm.old.dll";
#[cfg(all(windows, not(midistage_winmm_dll_only)))]
const STAGED_DLL_FILENAME: &str = "midistage_winmm_setup.dll";
#[cfg(all(windows, not(midistage_winmm_dll_only)))]
const SETUP_RESULT_FILENAME: &str = "setup_result.txt";

/// Returns the default machine-wide installation path for the extracted pure-Rust WinMM DLL
/// (`%ProgramData%\MidiStage\midistage_winmm.dll` on Windows).
pub fn default_installed_dll_path() -> PathBuf {
    if let Some(pd) = env::var_os("ProgramData") {
        if !pd.is_empty() {
            return PathBuf::from(pd)
                .join(INSTALL_DIR_NAME)
                .join(DEFAULT_DLL_FILENAME);
        }
    }
    if let Some(sd) = env::var_os("SystemDrive") {
        if !sd.is_empty() {
            return PathBuf::from(sd)
                .join("ProgramData")
                .join(INSTALL_DIR_NAME)
                .join(DEFAULT_DLL_FILENAME);
        }
    }
    PathBuf::from(INSTALL_DIR_NAME).join(DEFAULT_DLL_FILENAME)
}

#[cfg(windows)]
pub(crate) fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0F) as usize] as char);
    }
    out
}

#[cfg(windows)]
pub(crate) fn hex_decode(hex: &str) -> Result<Vec<u8>, String> {
    let trimmed = hex.trim();
    if trimmed.len() % 2 != 0 {
        return Err("invalid hex string length".to_owned());
    }
    let mut out = Vec::with_capacity(trimmed.len() / 2);
    let bytes = trimmed.as_bytes();
    let mut i = 0_usize;
    while i < bytes.len() {
        let hi = decode_hex_nibble(bytes[i])?;
        let lo = decode_hex_nibble(bytes[i + 1])?;
        out.push((hi << 4) | lo);
        i += 2;
    }
    Ok(out)
}

#[cfg(windows)]
fn decode_hex_nibble(b: u8) -> Result<u8, String> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        _ => Err(format!("invalid hex digit byte 0x{b:02x}")),
    }
}

/// Writes DLL bytes to `dest`, skipping unchanged files and gracefully rotating locked files so
/// upgrading while an external DAW is open still succeeds cleanly.
#[cfg(windows)]
pub(crate) fn write_dll_bytes_resilient(dest: &Path, bytes: &[u8]) -> Result<(), String> {
    if bytes.is_empty() {
        return Err("embedded WinMM driver DLL bytes are empty".to_owned());
    }
    if let Some(parent) = dest.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|err| {
                format!(
                    "failed to create driver directory `{}`: {err}",
                    parent.display()
                )
            })?;
        }
    }
    if dest.is_file() {
        if let Ok(existing) = fs::read(dest) {
            if existing == bytes {
                return Ok(());
            }
        }
    }
    match fs::write(dest, bytes) {
        Ok(()) => Ok(()),
        Err(first_err) => {
            if dest.is_file() {
                let backup = dest.with_file_name(OLD_DLL_FILENAME);
                let _ = fs::remove_file(&backup);
                if fs::rename(dest, &backup).is_ok() {
                    return fs::write(dest, bytes).map_err(|err| {
                        format!(
                            "failed to write WinMM driver DLL to `{}` after rotating old file: {err}",
                            dest.display()
                        )
                    });
                }
            }
            Err(format!(
                "failed to write WinMM driver DLL to `{}`: {first_err}",
                dest.display()
            ))
        }
    }
}

/// Copies `src_dll` into `%ProgramData%\MidiStage\midistage_winmm.dll` and registers it in
/// `HKLM\...\Drivers32` (called either directly when already elevated or from `MidiStageInstallW`).
#[cfg(windows)]
pub(crate) fn copy_and_install_driver_from_file(
    src_dll: &Path,
    port_name: &str,
) -> Result<WinmmDriverStatus, String> {
    let bytes = fs::read(src_dll).map_err(|err| {
        format!(
            "failed to read staged WinMM driver DLL `{}`: {err}",
            src_dll.display()
        )
    })?;
    let dest = default_installed_dll_path();
    write_dll_bytes_resilient(&dest, &bytes)?;
    install_driver(&dest, port_name)
}

/// Removes `Drivers32` registration and performs best-effort cleanup of the installed DLL file.
#[cfg(windows)]
pub(crate) fn uninstall_driver_and_cleanup() -> Result<WinmmDriverStatus, String> {
    let _ = uninstall_driver()?;
    let dest = default_installed_dll_path();
    let _ = fs::remove_file(&dest);
    let _ = fs::remove_file(dest.with_file_name(OLD_DLL_FILENAME));
    Ok(query_driver_status())
}

static PORT_NAME_OVERRIDE: OnceLock<Mutex<Option<String>>> = OnceLock::new();

fn override_slot() -> &'static Mutex<Option<String>> {
    PORT_NAME_OVERRIDE.get_or_init(|| Mutex::new(None))
}

/// In-process display name override (useful for isolated unit tests and immediate in-process preview).
pub fn set_in_process_port_name_override(name: Option<&str>) -> Result<(), String> {
    let resolved = match name {
        Some(n) => Some(sanitize_winmm_port_name(Some(n))?),
        None => None,
    };
    if let Ok(mut guard) = override_slot().lock() {
        *guard = resolved;
    }
    Ok(())
}

/// Reads the configured virtual MIDI port display name (e.g. `"museason"`).
/// Resolution order on Windows:
/// 1. In-process override (if set)
/// 2. `HKCU\SOFTWARE\MidiStage\WinmmVirtualDriver\PortName` (per-user, no admin required)
/// 3. `HKLM\SOFTWARE\MidiStage\WinmmVirtualDriver\PortName` (machine-wide installer default)
/// 4. `"MidiStage"`
pub fn read_configured_port_name() -> String {
    if let Ok(guard) = override_slot().lock() {
        if let Some(ref name) = *guard {
            return name.clone();
        }
    }

    #[cfg(windows)]
    {
        if let Some(name) = read_reg_string(
            crate::win32_ffi::HKEY_CURRENT_USER,
            CONFIG_SUBKEY,
            PORT_NAME_VALUE,
        ) {
            if let Ok(clean) = sanitize_winmm_port_name(Some(&name)) {
                return clean;
            }
        }
        if let Some(name) = read_reg_string(
            crate::win32_ffi::HKEY_LOCAL_MACHINE,
            CONFIG_SUBKEY,
            PORT_NAME_VALUE,
        ) {
            if let Ok(clean) = sanitize_winmm_port_name(Some(&name)) {
                return clean;
            }
        }
    }

    DEFAULT_PORT_NAME.to_owned()
}

/// Sets the per-user virtual MIDI port display name in `HKCU` (no administrator elevation required).
pub fn set_configured_port_name(name: &str) -> Result<String, String> {
    let clean = sanitize_winmm_port_name(Some(name))?;
    #[cfg(windows)]
    {
        write_reg_string(
            crate::win32_ffi::HKEY_CURRENT_USER,
            CONFIG_SUBKEY,
            PORT_NAME_VALUE,
            &clean,
        )?;
    }
    Ok(clean)
}

/// Inspects Windows `HKLM\...\Drivers32` (`midi1`..`midi9`) to report whether `midistage_winmm.dll`
/// is currently registered as a user-mode WinMM driver for external DAWs (Cubase, Ableton, etc.).
pub fn query_driver_status() -> WinmmDriverStatus {
    let port_name = read_configured_port_name();
    let has_embedded_dll = !crate::EMBEDDED_WINMM_DLL.is_empty();

    #[cfg(windows)]
    {
        for idx in 1..=9 {
            let slot = format!("midi{idx}");
            if let Some(val) = read_reg_string(
                crate::win32_ffi::HKEY_LOCAL_MACHINE,
                DRIVERS32_SUBKEY,
                &slot,
            ) {
                if val.to_ascii_lowercase().contains(DRIVER_FILENAME_MARKER) {
                    return WinmmDriverStatus {
                        is_supported_os: true,
                        has_embedded_dll,
                        is_registered: true,
                        registry_slot: Some(slot),
                        dll_path: Some(val),
                        port_name,
                    };
                }
            }
        }
        WinmmDriverStatus {
            is_supported_os: true,
            has_embedded_dll,
            is_registered: false,
            registry_slot: None,
            dll_path: None,
            port_name,
        }
    }

    #[cfg(not(windows))]
    {
        WinmmDriverStatus {
            is_supported_os: false,
            has_embedded_dll,
            is_registered: false,
            registry_slot: None,
            dll_path: None,
            port_name,
        }
    }
}

/// Registers `dll_path` (`midistage_winmm.dll`) in `HKLM\...\Drivers32\midiN` and stores the
/// machine-wide + per-user display name (requires administrator elevation, typically run once by
/// the app's NSIS/MSI installer or `midistage-winmm-setup install`).
pub fn install_driver(dll_path: &Path, port_name: &str) -> Result<WinmmDriverStatus, String> {
    let clean_name = sanitize_winmm_port_name(Some(port_name))?;

    #[cfg(not(windows))]
    {
        let _ = (dll_path, clean_name);
        Err("Windows WinMM user-mode driver installation is only supported on Windows".to_owned())
    }

    #[cfg(windows)]
    {
        if !dll_path.is_file() {
            return Err(format!(
                "WinMM driver DLL does not exist at `{}`",
                dll_path.display()
            ));
        }
        let canonical = dll_path
            .canonicalize()
            .unwrap_or_else(|_| dll_path.to_path_buf());
        let raw_path = canonical.to_string_lossy().into_owned();
        // Strip Windows extended-length prefix `\\?\` so WinMM `LoadLibrary` handles it cleanly.
        let clean_path = raw_path
            .strip_prefix(r"\\?\")
            .unwrap_or(&raw_path)
            .to_owned();

        // Reuse existing `midistage_winmm` slot if present, otherwise claim first free `midi1..midi9`.
        let mut target_slot: Option<String> = None;
        let mut first_free_slot: Option<String> = None;
        for idx in 1..=9 {
            let slot = format!("midi{idx}");
            match read_reg_string(
                crate::win32_ffi::HKEY_LOCAL_MACHINE,
                DRIVERS32_SUBKEY,
                &slot,
            ) {
                Some(existing) => {
                    if existing.to_ascii_lowercase().contains(DRIVER_FILENAME_MARKER) {
                        target_slot = Some(slot);
                        break;
                    }
                }
                None => {
                    if first_free_slot.is_none() {
                        first_free_slot = Some(slot);
                    }
                }
            }
        }

        let slot = target_slot.or(first_free_slot).ok_or_else(|| {
            "all 9 WinMM Drivers32 slots (midi1..midi9) are occupied; free one before installing"
                .to_owned()
        })?;

        write_reg_string(
            crate::win32_ffi::HKEY_LOCAL_MACHINE,
            DRIVERS32_SUBKEY,
            &slot,
            &clean_path,
        )?;
        write_reg_string(
            crate::win32_ffi::HKEY_LOCAL_MACHINE,
            CONFIG_SUBKEY,
            PORT_NAME_VALUE,
            &clean_name,
        )?;
        let _ = write_reg_string(
            crate::win32_ffi::HKEY_CURRENT_USER,
            CONFIG_SUBKEY,
            PORT_NAME_VALUE,
            &clean_name,
        );

        Ok(WinmmDriverStatus {
            is_supported_os: true,
            has_embedded_dll: !crate::EMBEDDED_WINMM_DLL.is_empty(),
            is_registered: true,
            registry_slot: Some(slot),
            dll_path: Some(clean_path),
            port_name: clean_name,
        })
    }
}

/// Extracts the embedded pure-Rust `midistage_winmm.dll` directly from the host Rust binary and
/// registers it in `HKLM\...\Drivers32` with the chosen display name (e.g. `"museason"`).
/// - If the host process is already elevated, installs directly in-process with zero UAC prompt.
/// - Otherwise triggers a single native Windows UAC elevation prompt via `ShellExecuteExW("runas")`
///   calling the DLL's own `MidiStageInstallW` export — zero external `.exe` or `.dll` files to ship.
#[cfg(not(midistage_winmm_dll_only))]
pub fn install_embedded_driver(port_name: Option<&str>) -> Result<WinmmDriverStatus, String> {
    let clean_name = sanitize_winmm_port_name(port_name)?;

    #[cfg(not(windows))]
    {
        let _ = clean_name;
        Err("Windows WinMM user-mode driver installation is only supported on Windows".to_owned())
    }

    #[cfg(windows)]
    {
        if crate::EMBEDDED_WINMM_DLL.is_empty() {
            return Err("embedded WinMM driver DLL is unavailable in this build".to_owned());
        }

        // Fast path: already running with administrator privileges (installer or elevated shell).
        let dest = default_installed_dll_path();
        if write_dll_bytes_resilient(&dest, crate::EMBEDDED_WINMM_DLL).is_ok() {
            if let Ok(status) = install_driver(&dest, &clean_name) {
                return Ok(status);
            }
        }

        // Standard user path: extract embedded DLL to user-writable staging folder and invoke a
        // single native UAC-elevated `rundll32.exe` call into our own `MidiStageInstallW` export.
        let staging_dir = user_staging_dir();
        let staged_dll = staging_dir.join(STAGED_DLL_FILENAME);
        let result_file = staging_dir.join(SETUP_RESULT_FILENAME);
        let _ = fs::remove_file(&result_file);
        write_dll_bytes_resilient(&staged_dll, crate::EMBEDDED_WINMM_DLL)?;

        let payload = format!(
            "{}|{}|{}",
            hex_encode(staged_dll.to_string_lossy().as_bytes()),
            hex_encode(clean_name.as_bytes()),
            hex_encode(result_file.to_string_lossy().as_bytes()),
        );

        let run_res = run_elevated_rundll32(&staged_dll, "MidiStageInstallW", &payload);
        let feedback = fs::read_to_string(&result_file).ok();
        let _ = fs::remove_file(&result_file);
        let _ = fs::remove_file(&staged_dll);

        run_res?;

        if let Some(ref msg) = feedback {
            if let Some(err_body) = msg.strip_prefix("ERR:") {
                return Err(err_body.trim().to_owned());
            }
        }

        let status = query_driver_status();
        if status.is_registered {
            Ok(status)
        } else {
            Err(format!(
                "WinMM driver registration did not take effect ({})",
                feedback
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("unknown elevated helper error")
            ))
        }
    }
}

/// Unregisters `midistage_winmm.dll` from `HKLM\...\Drivers32` and cleans up the installed DLL.
/// Automatically triggers a single native Windows UAC prompt if not already elevated (skipped if
/// the driver is not currently registered).
#[cfg(not(midistage_winmm_dll_only))]
pub fn uninstall_embedded_driver() -> Result<WinmmDriverStatus, String> {
    #[cfg(not(windows))]
    {
        Err("Windows WinMM user-mode driver uninstall is only supported on Windows".to_owned())
    }

    #[cfg(windows)]
    {
        let current = query_driver_status();
        if !current.is_registered {
            let dest = default_installed_dll_path();
            let _ = fs::remove_file(&dest);
            let _ = fs::remove_file(dest.with_file_name(OLD_DLL_FILENAME));
            return Ok(current);
        }

        // Fast path: already elevated.
        if let Ok(status) = uninstall_driver_and_cleanup() {
            return Ok(status);
        }

        if crate::EMBEDDED_WINMM_DLL.is_empty() {
            return Err("embedded WinMM driver DLL is unavailable in this build".to_owned());
        }

        let staging_dir = user_staging_dir();
        let staged_dll = staging_dir.join(STAGED_DLL_FILENAME);
        let result_file = staging_dir.join(SETUP_RESULT_FILENAME);
        let _ = fs::remove_file(&result_file);
        write_dll_bytes_resilient(&staged_dll, crate::EMBEDDED_WINMM_DLL)?;

        let payload = hex_encode(result_file.to_string_lossy().as_bytes());
        let run_res = run_elevated_rundll32(&staged_dll, "MidiStageUninstallW", &payload);
        let feedback = fs::read_to_string(&result_file).ok();
        let _ = fs::remove_file(&result_file);
        let _ = fs::remove_file(&staged_dll);

        run_res?;

        if let Some(ref msg) = feedback {
            if let Some(err_body) = msg.strip_prefix("ERR:") {
                return Err(err_body.trim().to_owned());
            }
        }

        let status = query_driver_status();
        if !status.is_registered {
            Ok(status)
        } else {
            Err("WinMM driver remained registered after uninstall".to_owned())
        }
    }
}

#[cfg(all(windows, not(midistage_winmm_dll_only)))]
fn user_staging_dir() -> PathBuf {
    if let Some(local) = env::var_os("LOCALAPPDATA") {
        if !local.is_empty() {
            return PathBuf::from(local).join(INSTALL_DIR_NAME);
        }
    }
    env::temp_dir().join(INSTALL_DIR_NAME)
}

#[cfg(all(windows, not(midistage_winmm_dll_only)))]
fn rundll32_path() -> PathBuf {
    if let Some(sys_root) = env::var_os("SystemRoot") {
        if !sys_root.is_empty() {
            return PathBuf::from(sys_root)
                .join("System32")
                .join("rundll32.exe");
        }
    }
    PathBuf::from("rundll32.exe")
}

#[cfg(all(windows, not(midistage_winmm_dll_only)))]
fn run_elevated_rundll32(dll_path: &Path, export_name: &str, payload: &str) -> Result<(), String> {
    use crate::win32_ffi::{
        to_wide_nul, CloseHandle, GetLastError, ShellExecuteExW, ShellExecuteInfoW,
        WaitForSingleObject, ERROR_CANCELLED, SEE_MASK_NOCLOSEPROCESS, SW_HIDE, WAIT_OBJECT_0,
    };

    let verb_w = to_wide_nul("runas");
    let exe_w = to_wide_nul(&rundll32_path().to_string_lossy());
    let params = format!("\"{}\",{export_name} {payload}", dll_path.display());
    let params_w = to_wide_nul(&params);

    let mut sei = ShellExecuteInfoW {
        cb_size: std::mem::size_of::<ShellExecuteInfoW>() as u32,
        f_mask: SEE_MASK_NOCLOSEPROCESS,
        hwnd: 0,
        lp_verb: verb_w.as_ptr(),
        lp_file: exe_w.as_ptr(),
        lp_parameters: params_w.as_ptr(),
        lp_directory: std::ptr::null(),
        n_show: SW_HIDE,
        h_inst_app: 0,
        lp_id_list: std::ptr::null_mut(),
        lp_class: std::ptr::null(),
        hkey_class: 0,
        dw_hot_key: 0,
        h_icon_or_monitor: 0,
        h_process: 0,
    };

    let ok = unsafe { ShellExecuteExW(&mut sei) };
    if ok == 0 {
        let code = unsafe { GetLastError() };
        if code == ERROR_CANCELLED {
            return Err("uac_cancelled: administrator permission was cancelled by user".to_owned());
        }
        return Err(format!(
            "ShellExecuteExW(runas) failed with Win32 error {code}"
        ));
    }

    if sei.h_process != 0 {
        let wait_rc = unsafe { WaitForSingleObject(sei.h_process, 60_000) };
        unsafe {
            let _ = CloseHandle(sei.h_process);
        }
        if wait_rc != WAIT_OBJECT_0 {
            return Err(format!(
                "elevated WinMM driver setup helper did not finish in time (wait code {wait_rc})"
            ));
        }
    }

    Ok(())
}

/// Removes any `midistage_winmm` registration from `HKLM\...\Drivers32\midi1..midi9` (requires admin).
pub fn uninstall_driver() -> Result<bool, String> {
    #[cfg(not(windows))]
    {
        Err("Windows WinMM user-mode driver uninstall is only supported on Windows".to_owned())
    }

    #[cfg(windows)]
    {
        let mut removed_any = false;
        for idx in 1..=9 {
            let slot = format!("midi{idx}");
            if let Some(existing) = read_reg_string(
                crate::win32_ffi::HKEY_LOCAL_MACHINE,
                DRIVERS32_SUBKEY,
                &slot,
            ) {
                if existing.to_ascii_lowercase().contains(DRIVER_FILENAME_MARKER) {
                    delete_reg_value(
                        crate::win32_ffi::HKEY_LOCAL_MACHINE,
                        DRIVERS32_SUBKEY,
                        &slot,
                    )?;
                    removed_any = true;
                }
            }
        }
        Ok(removed_any)
    }
}

#[cfg(windows)]
fn read_reg_string(root: isize, subkey: &str, value_name: &str) -> Option<String> {
    use crate::win32_ffi::{
        from_wide_slice, to_wide_nul, RegCloseKey, RegOpenKeyExW, RegQueryValueExW, ERROR_SUCCESS,
        KEY_READ, KEY_WOW64_64KEY, REG_SZ,
    };

    let subkey_w = to_wide_nul(subkey);
    let val_w = to_wide_nul(value_name);
    let mut hkey: isize = 0;

    let rc = unsafe {
        RegOpenKeyExW(
            root,
            subkey_w.as_ptr(),
            0,
            KEY_READ | KEY_WOW64_64KEY,
            &mut hkey,
        )
    };
    if rc != ERROR_SUCCESS as i32 || hkey == 0 {
        return None;
    }

    let mut reg_type: u32 = 0;
    let mut byte_len: u32 = 0;
    let probe_rc = unsafe {
        RegQueryValueExW(
            hkey,
            val_w.as_ptr(),
            std::ptr::null_mut(),
            &mut reg_type,
            std::ptr::null_mut(),
            &mut byte_len,
        )
    };
    if probe_rc != ERROR_SUCCESS as i32 || reg_type != REG_SZ || byte_len < 2 {
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        return None;
    }

    let u16_len = (byte_len as usize).div_ceil(2);
    let mut buf = vec![0_u16; u16_len];
    let mut actual_bytes = (buf.len() * 2) as u32;
    let read_rc = unsafe {
        RegQueryValueExW(
            hkey,
            val_w.as_ptr(),
            std::ptr::null_mut(),
            &mut reg_type,
            buf.as_mut_ptr() as *mut u8,
            &mut actual_bytes,
        )
    };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    if read_rc != ERROR_SUCCESS as i32 {
        return None;
    }
    Some(from_wide_slice(&buf))
}

#[cfg(windows)]
fn write_reg_string(root: isize, subkey: &str, value_name: &str, value: &str) -> Result<(), String> {
    use crate::win32_ffi::{
        to_wide_nul, RegCloseKey, RegCreateKeyExW, RegSetValueExW, ERROR_SUCCESS, KEY_WOW64_64KEY,
        KEY_WRITE, REG_SZ,
    };

    let subkey_w = to_wide_nul(subkey);
    let val_w = to_wide_nul(value_name);
    let data_w = to_wide_nul(value);
    let mut hkey: isize = 0;

    let open_rc = unsafe {
        RegCreateKeyExW(
            root,
            subkey_w.as_ptr(),
            0,
            std::ptr::null(),
            0,
            KEY_WRITE | KEY_WOW64_64KEY,
            std::ptr::null_mut(),
            &mut hkey,
            std::ptr::null_mut(),
        )
    };
    if open_rc != ERROR_SUCCESS as i32 || hkey == 0 {
        return Err(format!(
            "failed to open/create registry key `{subkey}` (Win32 error {open_rc}; administrator elevation may be required)"
        ));
    }

    let byte_len = (data_w.len() * 2) as u32;
    let set_rc = unsafe {
        RegSetValueExW(
            hkey,
            val_w.as_ptr(),
            0,
            REG_SZ,
            data_w.as_ptr() as *const u8,
            byte_len,
        )
    };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    if set_rc != ERROR_SUCCESS as i32 {
        return Err(format!(
            "failed to write registry value `{value_name}` in `{subkey}` (Win32 error {set_rc})"
        ));
    }
    Ok(())
}

#[cfg(windows)]
fn delete_reg_value(root: isize, subkey: &str, value_name: &str) -> Result<(), String> {
    use crate::win32_ffi::{
        to_wide_nul, RegCloseKey, RegDeleteValueW, RegOpenKeyExW, ERROR_SUCCESS, KEY_WOW64_64KEY,
        KEY_WRITE,
    };

    let subkey_w = to_wide_nul(subkey);
    let val_w = to_wide_nul(value_name);
    let mut hkey: isize = 0;

    let open_rc = unsafe {
        RegOpenKeyExW(
            root,
            subkey_w.as_ptr(),
            0,
            KEY_WRITE | KEY_WOW64_64KEY,
            &mut hkey,
        )
    };
    if open_rc != ERROR_SUCCESS as i32 || hkey == 0 {
        return Err(format!(
            "failed to open registry key `{subkey}` for delete (Win32 error {open_rc}; administrator elevation may be required)"
        ));
    }

    let del_rc = unsafe { RegDeleteValueW(hkey, val_w.as_ptr()) };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    if del_rc != ERROR_SUCCESS as i32 {
        return Err(format!(
            "failed to delete registry value `{value_name}` in `{subkey}` (Win32 error {del_rc})"
        ));
    }
    Ok(())
}
