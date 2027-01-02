use std::path::{Path, PathBuf};
use std::{env, fs};

/// What is in `assets/` only for work on this repository. `/plugin-types` of
/// Claude Code writes the `tsconfig.json`.
const NOT_SHIPPED: [&str; 3] = ["README.md", "tests", "tsconfig.json"];

fn main() {
    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("assets");
    println!("cargo:rerun-if-changed=assets");

    let mut files = Vec::new();
    for entry in shipped_entries(&root) {
        collect(&entry, &mut files);
    }
    let mut items: Vec<(&str, &str)> = files
        .iter()
        .map(|file| {
            let path = file.strip_prefix(&root).unwrap();
            (path.to_str().unwrap(), file.to_str().unwrap())
        })
        .collect();
    items.sort();

    let items: String = items
        .iter()
        .map(|(path, file)| {
            format!("    Asset {{ path: {path:?}, content: include_str!({file:?}) }},\n")
        })
        .collect();
    let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("assets.rs");
    fs::write(out, format!("&[\n{items}]\n")).unwrap();
}

fn shipped_entries(root: &Path) -> Vec<PathBuf> {
    entries(root)
        .into_iter()
        .filter(|entry| !NOT_SHIPPED.iter().any(|name| entry.ends_with(name)))
        .collect()
}

fn collect(path: &Path, files: &mut Vec<PathBuf>) {
    if path.is_dir() {
        for entry in entries(path) {
            collect(&entry, files);
        }
    } else {
        files.push(path.to_path_buf());
    }
}

/// `/plugin-types` also writes `.claude-plugin/types`. macOS and editors leave
/// hidden files.
fn entries(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            let name = path.file_name().unwrap().to_str().unwrap();
            let is_generated = path.ends_with(".claude-plugin/types");
            name == ".claude-plugin" || !(name.starts_with('.') || is_generated)
        })
        .collect()
}
