//! Dark or light, as the operating system says it, without a window. Pushed: each system tells us
//! when it changes, nothing is polled.

/// Tell `on_mode` the system's mode (`true`: dark) once it is known, then each time it changes, for as
/// long as the app runs. Never called where the system has no such setting to ask. Call it on the
/// main thread: on macOS the changes arrive on its run loop.
pub fn watch(on_mode: impl Fn(bool) + Send + Sync + 'static) {
    os::watch(Box::new(on_mode));
}

type OnMode = Box<dyn Fn(bool) + Send + Sync>;

/// The desktop portal, which GNOME, KDE and the wlroots portals answer. Asked on a thread of its own:
/// right after login it can take seconds to start.
#[cfg(target_os = "linux")]
mod os {
    use zbus::zvariant::{OwnedValue, Value};

    const BUS: &str = "org.freedesktop.portal.Desktop";
    const PATH: &str = "/org/freedesktop/portal/desktop";
    const IFACE: &str = "org.freedesktop.portal.Settings";
    const KEY: (&str, &str) = ("org.freedesktop.appearance", "color-scheme");

    pub fn watch(on_mode: super::OnMode) {
        let spawned = std::thread::Builder::new().name("system-mode".into()).spawn(move || {
            if let Err(e) = run(on_mode) {
                log::warn!("The system's dark or light setting can't be watched: {e:#}");
            }
        });
        if let Err(e) = spawned {
            log::warn!("system mode: {e}");
        }
    }

    fn run(on_mode: super::OnMode) -> anyhow::Result<()> {
        let bus = crate::linux::session_bus()?;
        let rule = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .path(PATH)?
            .interface(IFACE)?
            .member("SettingChanged")?
            .arg(0, KEY.0)?
            .arg(1, KEY.1)?
            .build();
        // Listening starts before the first answer, so a change in between is not lost.
        let changes = zbus::blocking::MessageIterator::for_match_rule(rule, bus, Some(8))?;
        match ask(bus) {
            Ok(dark) => on_mode(dark),
            Err(e) => log::info!("The desktop portal does not say dark or light ({e:#})"),
        }
        for change in changes {
            if let Some(dark) = change.ok().and_then(|m| m.body().deserialize::<(String, String, OwnedValue)>().ok()).and_then(|(_, _, v)| dark(&v)) {
                on_mode(dark);
            }
        }
        Ok(())
    }

    fn ask(bus: &zbus::blocking::Connection) -> anyhow::Result<bool> {
        // `ReadOne` is version 2 of the portal; `Read` answers with one more wrapper around the value.
        let reply = bus
            .call_method(Some(BUS), PATH, Some(IFACE), "ReadOne", &KEY)
            .or_else(|_| bus.call_method(Some(BUS), PATH, Some(IFACE), "Read", &KEY))?;
        let value = reply.body().deserialize::<OwnedValue>()?;
        dark(&value).ok_or_else(|| anyhow::anyhow!("unexpected answer {value:?}"))
    }

    /// 0: no preference, 1: dark, 2: light.
    pub(super) fn dark(value: &Value) -> Option<bool> {
        match value {
            Value::Value(inner) => dark(inner),
            Value::U32(scheme) => Some(*scheme == 1),
            _ => None,
        }
    }
}

/// `AppsUseLightTheme` in the registry (Settings > Personalisation > Colours > "app mode").
#[cfg(target_os = "windows")]
mod os {
    use windows_sys::core::w;
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegNotifyChangeKeyValue, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_NOTIFY, KEY_QUERY_VALUE, REG_DWORD,
        REG_NOTIFY_CHANGE_LAST_SET,
    };
    use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject, INFINITE};

    pub fn watch(on_mode: super::OnMode) {
        let spawned = std::thread::Builder::new().name("system-mode".into()).spawn(move || run(on_mode));
        if let Err(e) = spawned {
            log::warn!("system mode: {e}");
        }
    }

    fn run(on_mode: super::OnMode) {
        let mut key: HKEY = std::ptr::null_mut();
        let path = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
        // SAFETY: plain registry calls on a key and an event this thread owns and closes.
        unsafe {
            if RegOpenKeyExW(HKEY_CURRENT_USER, path, 0, KEY_QUERY_VALUE | KEY_NOTIFY, &mut key) != 0 {
                on_mode(false); // a Windows without the setting is light
                return;
            }
            let changed = CreateEventW(std::ptr::null(), 0, 0, std::ptr::null());
            let mut last = None;
            loop {
                // The notice is asked for before the value is read, so a change in between is not lost.
                let armed = !changed.is_null() && RegNotifyChangeKeyValue(key, 0, REG_NOTIFY_CHANGE_LAST_SET, changed, 1) == 0;
                let dark = dark(key);
                if last.replace(dark) != Some(dark) {
                    on_mode(dark);
                }
                if !armed || WaitForSingleObject(changed, INFINITE) != WAIT_OBJECT_0 {
                    log::warn!("system mode: changes can't be watched");
                    break;
                }
            }
            if !changed.is_null() {
                CloseHandle(changed);
            }
            RegCloseKey(key);
        }
    }

    /// Light unless the value says otherwise (Windows does not write it until it was changed once).
    unsafe fn dark(key: HKEY) -> bool {
        let (mut value, mut kind, mut size) = (1u32, 0u32, 4u32);
        let read = RegQueryValueExW(key, w!("AppsUseLightTheme"), std::ptr::null(), &mut kind, (&mut value as *mut u32).cast(), &mut size);
        read == 0 && kind == REG_DWORD && value == 0
    }
}

/// The user default `AppleInterfaceStyle`, which macOS also sets while "Auto" shows dark.
#[cfg(target_os = "macos")]
mod os {
    use objc2_foundation::{NSString, NSUserDefaults};
    use std::ffi::c_void;
    use std::sync::OnceLock;

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFNotificationCenterGetDistributedCenter() -> *const c_void;
        fn CFNotificationCenterAddObserver(
            center: *const c_void,
            observer: *const c_void,
            callback: extern "C" fn(*const c_void, *const c_void, *const c_void, *const c_void, *const c_void),
            name: *const c_void,
            object: *const c_void,
            suspension: isize,
        );
    }
    /// Also while the app is in the background, where it nearly always is.
    const DELIVER_IMMEDIATELY: isize = 4;

    static ON_MODE: OnceLock<super::OnMode> = OnceLock::new();

    pub fn watch(on_mode: super::OnMode) {
        on_mode(dark());
        if ON_MODE.set(on_mode).is_err() {
            return;
        }
        let name = NSString::from_str("AppleInterfaceThemeChangedNotification");
        // SAFETY: an NSString is a CFString (toll-free bridged) and the center copies it; the callback is
        // a plain function that lives as long as the program.
        unsafe {
            let name = (&*name as *const NSString).cast();
            CFNotificationCenterAddObserver(CFNotificationCenterGetDistributedCenter(), std::ptr::null(), changed, name, std::ptr::null(), DELIVER_IMMEDIATELY);
        }
    }

    extern "C" fn changed(_: *const c_void, _: *const c_void, _: *const c_void, _: *const c_void, _: *const c_void) {
        if let Some(on_mode) = ON_MODE.get() {
            on_mode(dark());
        }
    }

    fn dark() -> bool {
        let defaults = NSUserDefaults::standardUserDefaults();
        defaults.stringForKey(&NSString::from_str("AppleInterfaceStyle")).is_some_and(|s| s.to_string().eq_ignore_ascii_case("dark"))
    }
}

#[cfg(test)]
mod tests {
    /// Windows and macOS always have an answer. (Linux needs a desktop portal, which a build server lacks.)
    #[cfg(not(target_os = "linux"))]
    #[test]
    fn the_system_says_its_mode() {
        let (tx, rx) = std::sync::mpsc::channel();
        super::watch(move |dark| {
            let _ = tx.send(dark);
        });
        let dark = rx.recv_timeout(std::time::Duration::from_secs(5)).expect("no answer");
        println!("the system is {}", if dark { "dark" } else { "light" });
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_portals_answer_is_read() {
        use zbus::zvariant::Value;
        let dark = super::os::dark;
        assert_eq!(dark(&Value::U32(1)), Some(true));
        assert_eq!(dark(&Value::U32(2)), Some(false));
        assert_eq!(dark(&Value::U32(0)), Some(false), "no preference is light, as every toolkit takes it");
        assert_eq!(dark(&Value::Value(Box::new(Value::U32(1)))), Some(true), "`Read` wraps it once more");
        assert_eq!(dark(&Value::Str("dark".into())), None);
    }
}
