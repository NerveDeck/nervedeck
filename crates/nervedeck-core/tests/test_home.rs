//! `NERVEDECK_HOME` keeps a test setup apart from the installed app (its own process, so the env var is safe).

use nervedeck_core::config;

#[test]
fn a_test_home_has_its_own_data_and_names() {
    {
        std::env::remove_var(config::HOME_VAR);
        assert!(!config::is_test_home());
        assert_eq!(config::instance_suffix(), "", "the installed app's names stay as they are");
        #[cfg(unix)]
        assert!(config::socket_dir().ends_with("nervedeck"));
    }

    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("a home");
    std::env::set_var(config::HOME_VAR, &home);
    assert_eq!(config::config_dir().unwrap(), home, "the folder itself, created on first use");
    assert!(home.is_dir());
    assert!(config::settings_path().unwrap().starts_with(&home));
    assert!(config::plugin_data_dir("x").unwrap().starts_with(&home));
    assert!(config::is_test_home() && !config::is_installed_app());

    let suffix = config::instance_suffix();
    assert!(suffix.starts_with("-t") && suffix.len() == 10, "{suffix}");
    std::env::set_var(config::HOME_VAR, home.join(""));
    assert_eq!(config::instance_suffix(), suffix, "a trailing slash is the same home");
    std::env::set_var(config::HOME_VAR, tmp.path().join("another"));
    assert_ne!(config::instance_suffix(), suffix);

    // Set but unusable: an error, never the user's own folder.
    for bad in ["", "relative/folder"] {
        std::env::set_var(config::HOME_VAR, bad);
        assert!(config::config_dir().is_err(), "{bad:?}");
        assert!(config::is_test_home() && !config::instance_suffix().is_empty(), "{bad:?}");
    }
    std::env::remove_var(config::HOME_VAR);
}
