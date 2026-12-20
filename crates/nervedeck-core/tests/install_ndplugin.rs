//! Installing a `.ndplugin` end to end into a throwaway config dir (its own process, so the env var is safe).
//! Skips when the sibling checkout's package has not been built (`nervedeck-plugins/scripts/package.sh`).

#[test]
fn a_ndplugin_installs_and_loads() {
    let pkg = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../nervedeck-plugins/sd-devices/dist/com.nervedeck.sd-devices.ndplugin");
    if !pkg.exists() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    std::env::set_var("XDG_CONFIG_HOME", tmp.path());
    std::env::set_var("HOME", tmp.path());
    let cat = nervedeck_core::plugin::install_plugin_bundle(&pkg, |_| {}).expect("install");
    assert_eq!(cat.manifest.id, "oa-com-nervedeck-sd-devices");
    assert!(cat.manifest.device.is_some());
    let installed = nervedeck_core::config::plugins_dir().unwrap().join(&cat.manifest.id);
    assert!(installed.join("manifest.json").exists());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let exe = installed.join(if cfg!(target_os = "macos") { "bin/sd-devices-mac" } else { "bin/sd-devices-linux" });
        assert!(exe.exists() && std::fs::metadata(&exe).unwrap().permissions().mode() & 0o111 != 0, "the program is runnable");
    }
    let loaded = nervedeck_core::plugin::load_catalog().unwrap();
    assert!(loaded.iter().any(|c| c.manifest.id == cat.manifest.id && !c.manifest.layouts().is_empty()));
}
