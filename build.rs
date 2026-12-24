use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn watch_tree(dir: &Path) {
    let Ok(read_dir) = fs::read_dir(dir) else {
        return;
    };
    println!("cargo:rerun-if-changed={}", dir.display());
    for entry in read_dir.flatten() {
        let path = entry.path();
        if path.is_dir() {
            watch_tree(&path);
        } else {
            println!("cargo:rerun-if-changed={}", path.display());
        }
    }
}

fn collect_entries(dir: &Path, out: &mut String) {
    let Ok(read_dir) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = read_dir.flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            let mod_file = path.join("mod.rs");
            if mod_file.exists() {
                let name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or_default();
                if name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    out.push_str(&format!(
                        "#[path = r\"{}\"]\npub mod {};\n",
                        mod_file.display(),
                        name
                    ));
                }
            }
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            let name = path
                .file_stem()
                .and_then(|n| n.to_str())
                .unwrap_or_default();
            if name == "mod" || name.starts_with('.') {
                continue;
            }
            let mod_name = sanitize(name);
            out.push_str(&format!(
                "#[path = r\"{}\"]\n#[allow(non_snake_case)]\npub mod {};\n",
                path.display(),
                mod_name
            ));
        }
    }
}

fn sanitize(name: &str) -> String {
    let mut out: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if out.is_empty() || out.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        out.insert(0, '_');
    }
    if out == "self" || out == "super" || out == "crate" {
        out.push('_');
    }
    out
}

fn main() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("out dir"));
    for dir in ["commands", "events", "modules", "systems", "web"] {
        let source = manifest.join("src").join(dir);
        watch_tree(&source);
        let mut generated = String::new();
        collect_entries(&source, &mut generated);
        fs::write(out_dir.join(format!("{dir}_mod.rs")), generated).expect("write generated mod");
    }
    println!("cargo:rerun-if-changed=build.rs");
}
