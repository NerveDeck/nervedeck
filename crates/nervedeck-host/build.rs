/// Embed every Lucide SVG (from the `lucide-static` npm package, pinned to the
/// same version as `lucide-react`) as a sorted `LUCIDE: &[(name, svg)]` table, with the icons
/// Lucide 1.0 removed (`icons/lucide-removed`), so keys that use them keep their icon.
fn embed_lucide() {
    let read = |dir: &str| -> Vec<(String, String)> {
        println!("cargo:rerun-if-changed={dir}");
        std::fs::read_dir(dir)
            .unwrap_or_else(|e| panic!("{dir}: {e} (run npm install in app/)"))
            .filter_map(|e| {
                let path = e.ok()?.path();
                let name = path.file_stem()?.to_str()?.to_owned();
                if path.extension()? != "svg" {
                    return None;
                }
                let text = std::fs::read_to_string(&path).ok()?;
                let svg = &text[text.find("<svg")?..];
                Some((name, svg.split_whitespace().collect::<Vec<_>>().join(" ")))
            })
            .collect()
    };
    let mut icons = read("../../app/node_modules/lucide-static/icons");
    for (name, svg) in read("icons/lucide-removed") {
        if !icons.iter().any(|(n, _)| *n == name) {
            icons.push((name, svg));
        }
    }
    icons.sort();
    let mut out = String::from(
        "pub static LUCIDE: &[(&str, &str)] = &[
",
    );
    for (name, svg) in icons {
        out.push_str(&format!(
            "    ({name:?}, {svg:?}),
"
        ));
    }
    out.push_str(
        "];
",
    );
    let dest = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("lucide_icons.rs");
    std::fs::write(dest, out).unwrap();
}

fn main() {
    embed_lucide();
}
