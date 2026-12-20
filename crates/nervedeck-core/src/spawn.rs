//! Start a process outside NerveDeck's MSIX package.
//!
//! A child of a packaged app inherits its package context, including file and
//! registry virtualization: Notepad would save `%APPDATA%\x.txt` into NerveDeck's
//! private copy. Third-party launches therefore break away. Plugin executables
//! do NOT use this: they need the package's redirected `%APPDATA%\NerveDeck`.

/// Quote one argument the way `CommandLineToArgvW` expects it back.
pub fn quote_for_cmdline(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains([' ', '\t', '"']) {
        return arg.to_string();
    }
    let mut out = String::from("\"");
    let mut backslashes = 0usize;
    for c in arg.chars() {
        if c == '\\' {
            backslashes += 1;
        } else if c == '"' {
            out.extend(std::iter::repeat('\\').take(backslashes * 2 + 1));
            out.push('"');
            backslashes = 0;
        } else {
            out.extend(std::iter::repeat('\\').take(backslashes));
            backslashes = 0;
            out.push(c);
        }
    }
    out.extend(std::iter::repeat('\\').take(backslashes * 2));
    out.push('"');
    out
}

/// `CreateProcessW` with `PROC_THREAD_ATTRIBUTE_DESKTOP_APP_POLICY` set to
/// `PROCESS_CREATION_DESKTOP_APP_BREAKAWAY_OVERRIDE`. If the attribute is
/// refused, falls back to a plain spawn so the launch still happens.
// shortcut: breakaway flag semantics are unconfirmed on real Windows; verify on a VM
// (Process Explorer shows no package identity on Notepad) and switch to the
// IShellWindows route in the plan if it doesn't break away.
#[cfg(target_os = "windows")]
pub fn spawn_detached(exe: &str, args: &[String], cwd: Option<&str>, creation_flags: u32) -> std::io::Result<()> {
    spawn_detached_env(exe, args, cwd, creation_flags, &[])
}

/// [`spawn_detached`] with extra environment variables on top of this process's own.
#[cfg(target_os = "windows")]
pub fn spawn_detached_env(
    exe: &str,
    args: &[String],
    cwd: Option<&str>,
    creation_flags: u32,
    env: &[(String, String)],
) -> std::io::Result<()> {
    use std::ffi::c_void;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        CreateProcessW, DeleteProcThreadAttributeList, InitializeProcThreadAttributeList,
        UpdateProcThreadAttribute, EXTENDED_STARTUPINFO_PRESENT, PROCESS_INFORMATION,
        STARTUPINFOEXW,
    };
    const DESKTOP_APP_POLICY: usize = 0x0002_0012; // PROC_THREAD_ATTRIBUTE_DESKTOP_APP_POLICY
    const BREAKAWAY_OVERRIDE: u32 = 0x04;

    let mut cmdline = quote_for_cmdline(exe);
    for a in args {
        cmdline.push(' ');
        cmdline.push_str(&quote_for_cmdline(a));
    }
    let mut wcmd: Vec<u16> = cmdline.encode_utf16().chain(Some(0)).collect();
    let wcwd: Option<Vec<u16>> = cwd
        .filter(|d| !d.is_empty())
        .map(|d| d.encode_utf16().chain(Some(0)).collect());

    unsafe {
        let mut size = 0usize;
        InitializeProcThreadAttributeList(std::ptr::null_mut(), 1, 0, &mut size);
        let mut buf = vec![0u8; size];
        let list = buf.as_mut_ptr() as *mut c_void;
        let mut policy = BREAKAWAY_OVERRIDE;
        let attr_ok = InitializeProcThreadAttributeList(list, 1, 0, &mut size) != 0
            && UpdateProcThreadAttribute(
                list,
                0,
                DESKTOP_APP_POLICY,
                &mut policy as *mut u32 as *mut c_void,
                std::mem::size_of::<u32>(),
                std::ptr::null_mut(),
                std::ptr::null(),
            ) != 0;
        if !attr_ok {
            return plain_spawn(exe, args, cwd, creation_flags, env);
        }
        // CREATE_UNICODE_ENVIRONMENT: the block is UTF-16. NULL inherits ours unchanged.
        let env_block = (!env.is_empty()).then(|| environment_block(env));
        let creation_flags = creation_flags | if env_block.is_some() { 0x0000_0400 } else { 0 };

        let mut si: STARTUPINFOEXW = std::mem::zeroed();
        si.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
        si.lpAttributeList = list;
        let mut pi: PROCESS_INFORMATION = std::mem::zeroed();
        let ok = CreateProcessW(
            std::ptr::null(),
            wcmd.as_mut_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            0,
            EXTENDED_STARTUPINFO_PRESENT | creation_flags,
            env_block.as_ref().map_or(std::ptr::null(), |b| b.as_ptr() as *const c_void),
            wcwd.as_ref().map_or(std::ptr::null(), |d| d.as_ptr()),
            &si.StartupInfo,
            &mut pi,
        );
        let err = std::io::Error::last_os_error();
        DeleteProcThreadAttributeList(list);
        if ok == 0 {
            log::warn!("breakaway spawn of {exe:?} failed ({err}); retrying without it");
            return plain_spawn(exe, args, cwd, creation_flags & !0x0000_0400, env);
        }
        CloseHandle(pi.hProcess);
        CloseHandle(pi.hThread);
    }
    Ok(())
}

/// This process's environment with `extra` set, as a sorted, double-NUL-terminated UTF-16 block.
#[cfg(target_os = "windows")]
fn environment_block(extra: &[(String, String)]) -> Vec<u16> {
    let mut vars: Vec<(String, String)> = std::env::vars().filter(|(k, _)| !extra.iter().any(|(e, _)| e.eq_ignore_ascii_case(k))).collect();
    vars.extend(extra.iter().cloned());
    vars.sort_by_key(|(k, _)| k.to_uppercase());
    let mut block: Vec<u16> = vec![];
    for (k, v) in vars {
        block.extend(format!("{k}={v}").encode_utf16());
        block.push(0);
    }
    block.push(0);
    block
}

#[cfg(target_os = "windows")]
fn plain_spawn(exe: &str, args: &[String], cwd: Option<&str>, flags: u32, env: &[(String, String)]) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    let mut cmd = std::process::Command::new(exe);
    cmd.args(args).creation_flags(flags).envs(env.iter().map(|(k, v)| (k, v)));
    if let Some(d) = cwd.filter(|d| !d.is_empty()) {
        cmd.current_dir(d);
    }
    cmd.spawn().map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::quote_for_cmdline as q;

    #[test]
    fn quoting() {
        assert_eq!(q("abc"), "abc");
        assert_eq!(q(""), "\"\"");
        assert_eq!(q("a b"), "\"a b\"");
        assert_eq!(q(r#"a"b"#), r#""a\"b""#);
        assert_eq!(q(r"C:\x y\"), r#""C:\x y\\""#);
    }
}
