//! The plugin folder that Claude Code loads.

use crate::assets::{self, ASSETS};
use crate::plugins::core::item::{Item, Items};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Files that are not a part of the old plugin.
const INSTALL_REL: &str = "install/claude-code/";

const PUSH_CHECK: &str = r#""$HOME"/.local/bin/atelier session push-check --project-dir "${CLAUDE_PROJECT_DIR:-.}" || exit 0"#;

/// The content by its path below the folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginFiles(BTreeMap<String, String>);

impl PluginFiles {
    pub fn new(items: &Items) -> Self {
        let mut files = BTreeMap::new();
        let mut add = |path: &str, content: &str| {
            files.insert(path.to_string(), content.to_string());
        };
        for asset in ASSETS {
            let own = asset.path.strip_prefix(INSTALL_REL);
            let path = own.unwrap_or(asset.path);
            let is_chosen = path.starts_with("skills/")
                || (path.starts_with("output-styles/") && items.contains(&Item::Style));
            if is_chosen {
                add(path, asset.content);
            }
        }
        add(".claude-plugin/plugin.json", &manifest(items));
        if let Some(hooks) = hooks(items) {
            add("hooks/hooks.json", &hooks);
        }
        if items.contains(&Item::ModelCheck) {
            let script = "scripts/run-atelier.sh";
            add("hooks/register.ts", built_in("hooks/register.ts"));
            add(script, built_in(&format!("{INSTALL_REL}{script}")));
        }
        PluginFiles(files)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        let files = self.0.iter();
        files.map(|(path, content)| (path.as_str(), content.as_str()))
    }

    /// The name of the folder that holds these files. It starts with the
    /// version, and ends with a part of the digest.
    pub fn folder_name(&self) -> String {
        let version = env!("CARGO_PKG_VERSION");
        format!("{version}-{}", short_digest(&self.0))
    }
}

fn built_in(path: &str) -> &'static str {
    assets::content(path).unwrap_or_else(|| panic!("{path} is not built in"))
}

fn manifest(items: &Items) -> String {
    let mut manifest = json!({
        "$schema": "https://anthropic.com/claude-code/plugin.schema.json",
        "name": "atelier",
        "version": env!("CARGO_PKG_VERSION"),
        "description": "개발 워크플로우 스킬. `atelier plugins` 가 놓은 폴더라서 직접 고치면 갱신되지 않습니다",
        "author": { "name": "kys0213" },
        "skills": ["./skills"],
    });
    if items.contains(&Item::Style) {
        manifest["outputStyles"] = json!(["./output-styles"]);
    }
    format!("{manifest:#}\n")
}

fn hooks(items: &Items) -> Option<String> {
    let mut document = json!({ "hooks": {} });
    if items.contains(&Item::PushCheck) {
        let hook = json!({ "type": "command", "command": PUSH_CHECK });
        document["hooks"]["Stop"] = json!([{ "matcher": "*", "hooks": [hook] }]);
    }
    if items.contains(&Item::ModelCheck) {
        document["modules"] = json!(["./register.ts"]);
    }
    let is_used = items.contains(&Item::PushCheck) || items.contains(&Item::ModelCheck);
    is_used.then(|| format!("{document:#}\n"))
}

fn short_digest(files: &BTreeMap<String, String>) -> String {
    let mut digest = Sha256::new();
    for (path, content) in files {
        for part in [path, content] {
            digest.update((part.len() as u64).to_be_bytes());
            digest.update(part);
        }
    }
    format!("{:x}", digest.finalize())[..8].to_string()
}

/// A folder that is there, by its name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlacedFolder {
    pub name: String,
    /// Whether it still holds what atelier wrote, as its name tells.
    pub is_intact: bool,
}

impl PlacedFolder {
    /// An error tells why the files cannot be read.
    pub fn read(path: &Path) -> Result<Self, String> {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let mut files = BTreeMap::new();
        let is_text = collect(path, "", &mut files)?;
        Ok(PlacedFolder {
            is_intact: is_text && name.ends_with(&format!("-{}", short_digest(&files))),
            name: name.into_owned(),
        })
    }

    pub fn version(&self) -> &str {
        self.name.rsplit_once('-').map_or(&self.name, |(v, _)| v)
    }
}

/// `false` when something there cannot be from atelier.
fn collect(folder: &Path, rel: &str, files: &mut BTreeMap<String, String>) -> Result<bool, String> {
    let failed = |path: &Path, error: std::io::Error| format!("{}: {error}", path.display());
    let mut is_text = true;
    for entry in fs::read_dir(folder).map_err(|e| failed(folder, e))? {
        let entry = entry.map_err(|e| failed(folder, e))?;
        let (path, name) = (entry.path(), entry.file_name());
        let kind = entry.file_type().map_err(|e| failed(&path, e))?;
        // Finder leaves one in every folder it shows.
        if name == ".DS_Store" {
            continue;
        }
        let rel = format!("{rel}{}", name.to_string_lossy());
        if kind.is_dir() {
            is_text &= collect(&path, &format!("{rel}/"), files)?;
            continue;
        }
        let content = match kind.is_file() {
            true => String::from_utf8(fs::read(&path).map_err(|e| failed(&path, e))?).ok(),
            false => None,
        };
        is_text &= content.is_some();
        files.insert(rel, content.unwrap_or_default());
    }
    Ok(is_text)
}

/// The names of the folders atelier placed for other contents, except `kept`.
pub fn other_folders(own: &Path, kept: &[&str]) -> Vec<PathBuf> {
    let entries = fs::read_dir(own).into_iter().flatten().flatten();
    let folders = entries.filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()));
    let mut others: Vec<PathBuf> = folders
        .filter(|entry| !kept.iter().any(|kept| entry.file_name() == *kept))
        .map(|entry| entry.path())
        .collect();
    others.sort();
    others
}
