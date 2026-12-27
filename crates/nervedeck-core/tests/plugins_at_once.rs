//! Plugins that are installed at the same moment (its own process, so the env var is safe).

use std::io::Write;
use std::path::PathBuf;

use nervedeck_core::{config, plugin};

/// A package with a plugin that has a file only it has.
fn package(dir: &std::path::Path, n: usize) -> PathBuf {
    let path = dir.join(format!("{n}.ndplugin"));
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    let manifest = serde_json::json!({
        "UUID": format!("com.example.p{n}"), "Name": format!("Plugin {n}"), "Version": "1.0.0", "CodePath": "run",
        "OS": [{ "Platform": "linux" }, { "Platform": "windows" }, { "Platform": "mac" }],
        "Actions": [{ "UUID": format!("com.example.p{n}.a"), "Name": "A", "States": [{ "Image": "a" }] }],
    });
    let mine = format!("mine-{n}");
    for (name, text) in [("manifest.json", manifest.to_string()), ("run", "#!/bin/sh".into()), (mine.as_str(), "x".repeat(200_000))] {
        zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
    path
}

#[test]
fn plugins_installed_and_removed_at_the_same_moment_dont_mix() {
    let tmp = tempfile::tempdir().unwrap();
    std::env::set_var(config::HOME_VAR, tmp.path().join("home"));
    let packages: Vec<_> = (0..6).map(|n| package(tmp.path(), n)).collect();
    std::thread::scope(|s| {
        for package in &packages {
            s.spawn(move || plugin::install_plugin_bundle(package, |_| {}).expect("installs"));
        }
    });
    let ids = |list: Vec<plugin::RegistryEntry>| {
        let mut ids: Vec<_> = list.into_iter().map(|entry| entry.id).collect();
        ids.sort();
        ids
    };
    assert_eq!(ids(plugin::load_registry().unwrap()), (0..6).map(|n| format!("oa-com-example-p{n}")).collect::<Vec<_>>());
    let plugins = config::plugins_dir().unwrap();
    for n in 0..6 {
        let files: Vec<_> = std::fs::read_dir(plugins.join(format!("oa-com-example-p{n}"))).unwrap().filter_map(|file| file.unwrap().file_name().into_string().ok()).filter(|name| name.starts_with("mine")).collect();
        assert_eq!(files, [format!("mine-{n}")], "only its own files");
    }

    std::thread::scope(|s| {
        for n in 0..5 {
            s.spawn(move || plugin::remove_plugin(&format!("oa-com-example-p{n}"), |_| {}).expect("goes"));
        }
    });
    assert_eq!(ids(plugin::load_registry().unwrap()), ["oa-com-example-p5"]);

    // One that can't be read leaves nothing behind.
    let bad = tmp.path().join("bad.ndplugin");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&bad).unwrap());
    zip.start_file("manifest.json", zip::write::SimpleFileOptions::default()).unwrap();
    zip.write_all(b"{}").unwrap();
    zip.finish().unwrap();
    assert!(plugin::install_plugin_bundle(&bad, |_| {}).is_err());
    let left: Vec<_> = std::fs::read_dir(&plugins).unwrap().map(|file| file.unwrap().file_name().into_string().unwrap()).collect();
    assert_eq!(left, ["oa-com-example-p5"]);
}
