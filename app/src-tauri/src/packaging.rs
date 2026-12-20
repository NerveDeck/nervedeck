//! MSIX package identity and the Windows "Startup apps" entry.
//! macOS is never packaged.

#[cfg(target_os = "windows")]
mod imp {
    use std::sync::OnceLock;
    use windows::ApplicationModel::Activation::ActivationKind;
    
    use windows::ApplicationModel::{AppInstance, StartupTask, StartupTaskState};
    use windows::core::HSTRING;
    use windows_sys::Win32::Storage::Packaging::Appx::GetCurrentPackageFullName;

    /// Must match `TaskId` in windows/msix/AppxManifest.xml.in.
    const TASK_ID: &str = "NerveDeckStartup";
    const APPMODEL_ERROR_NO_PACKAGE: u32 = 15700;

    pub fn is_packaged() -> bool {
        static PACKAGED: OnceLock<bool> = OnceLock::new();
        *PACKAGED.get_or_init(|| {
            let mut len = 0u32;
            unsafe { GetCurrentPackageFullName(&mut len, std::ptr::null_mut()) != APPMODEL_ERROR_NO_PACKAGE }
        })
    }

    fn task() -> Result<StartupTask, String> {
        if !is_packaged() {
            return Err("Start on login only works in the installed app.".into());
        }
        StartupTask::GetAsync(&HSTRING::from(TASK_ID))
            .and_then(|op| op.get())
            .map_err(|e| e.to_string())
    }

    pub fn startup_enabled() -> bool {
        task()
            .and_then(|t| t.State().map_err(|e| e.to_string()))
            .map(|s| s == StartupTaskState::Enabled || s == StartupTaskState::EnabledByPolicy)
            .unwrap_or(false)
    }

    pub fn set_startup(enabled: bool) -> Result<(), String> {
        let t = task()?;
        if !enabled {
            return t.Disable().map_err(|e| e.to_string());
        }
        let state = t.RequestEnableAsync().and_then(|op| op.get()).map_err(|e| e.to_string())?;
        match state {
            StartupTaskState::Enabled | StartupTaskState::EnabledByPolicy => Ok(()),
            // The user (or policy) turned it off in Settings; an app can't undo that.
            _ => {
                let _ = nervedeck_core::action::open_target("ms-settings:startupapps");
                Err("Turn NerveDeck on in Windows Settings \u{2192} Apps \u{2192} Startup.".into())
            }
        }
    }

    /// True when Windows launched us from the Startup apps entry (no argv marker exists).
    pub fn launched_by_startup_task() -> bool {
        is_packaged()
            && AppInstance::GetActivatedEventArgs()
                .and_then(|a| a.Kind())
                .map(|k| k == ActivationKind::StartupTask)
                .unwrap_or(false)
    }
}

#[cfg(target_os = "windows")]
pub use imp::*;

#[cfg(not(target_os = "windows"))]
pub fn is_packaged() -> bool {
    false
}
