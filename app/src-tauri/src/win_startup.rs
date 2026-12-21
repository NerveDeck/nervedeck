//! Windows "start on login": a value in `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` that
//! starts this exe with `--autostart`, so the app opens hidden in the tray (see `lib.rs`).
//! Settings → Apps → Startup lists it like any other app and the user can switch it off there.

use std::os::windows::ffi::OsStrExt;
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE,
    KEY_SET_VALUE, REG_SZ,
};

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE: &str = "NerveDeck";

fn wide(s: &str) -> Vec<u16> {
    std::ffi::OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

/// Opens the Run key with `access`; the handle is closed by the caller.
fn open(access: u32) -> Result<HKEY, String> {
    let mut key: HKEY = std::ptr::null_mut();
    let rc = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, wide(RUN_KEY).as_ptr(), 0, access, &mut key) };
    if rc == ERROR_SUCCESS { Ok(key) } else { Err(format!("Couldn't open the Windows startup list (error {rc}).")) }
}

/// The command Windows runs at login: this exe, quoted, with the marker `lib.rs` looks for.
fn command() -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    Ok(format!("\"{}\" --autostart", exe.display()))
}

/// Whether the Run entry exists.
pub fn startup_enabled() -> bool {
    let Ok(key) = open(KEY_QUERY_VALUE) else { return false };
    let name = wide(VALUE);
    let mut bytes = 0u32;
    let rc = unsafe { RegQueryValueExW(key, name.as_ptr(), std::ptr::null(), std::ptr::null_mut(), std::ptr::null_mut(), &mut bytes) };
    let exists = rc == ERROR_SUCCESS && bytes > 2;
    unsafe { RegCloseKey(key) };
    exists
}

pub fn set_startup(enabled: bool) -> Result<(), String> {
    let key = open(KEY_SET_VALUE)?;
    let name = wide(VALUE);
    let rc = if enabled {
        let data = wide(&command().inspect_err(|_| unsafe {
            RegCloseKey(key);
        })?);
        unsafe { RegSetValueExW(key, name.as_ptr(), 0, REG_SZ, data.as_ptr().cast(), (data.len() * 2) as u32) }
    } else {
        let rc = unsafe { RegDeleteValueW(key, name.as_ptr()) };
        // Already absent is the state asked for.
        if rc == windows_sys::Win32::Foundation::ERROR_FILE_NOT_FOUND { ERROR_SUCCESS } else { rc }
    };
    unsafe { RegCloseKey(key) };
    if rc == ERROR_SUCCESS { Ok(()) } else { Err(format!("Couldn't change the Windows startup entry (error {rc}).")) }
}
