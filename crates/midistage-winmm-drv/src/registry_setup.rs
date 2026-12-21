use std::path::Path;
use std::sync::{Mutex, OnceLock};

use crate::protocol::{sanitize_winmm_port_name, WinmmDriverStatus, DEFAULT_PORT_NAME};

#[cfg(windows)]
const DRIVERS32_SUBKEY: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Drivers32";
#[cfg(windows)]
const CONFIG_SUBKEY: &str = r"SOFTWARE\MidiStage\WinmmVirtualDriver";
#[cfg(windows)]
const PORT_NAME_VALUE: &str = "PortName";
#[cfg(windows)]
const DRIVER_FILENAME_MARKER: &str = "midistage_winmm";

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
            is_registered: true,
            registry_slot: Some(slot),
            dll_path: Some(clean_path),
            port_name: clean_name,
        })
    }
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
