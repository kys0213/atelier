use crate::assets::source::PluginSource;
use crate::assets::ASSETS;
use crate::code_style::core::rule_fs::{DirEntries, RuleTreeFs};
use std::collections::BTreeSet;

pub fn has_source_dir(source: &PluginSource, fs: &dyn RuleTreeFs, rel: &str) -> bool {
    match source {
        PluginSource::Folder(_) => fs.is_dir(&source.locate(rel)),
        PluginSource::BuiltIn => built_in_entries(rel) != DirEntries::default(),
    }
}

/// Empty when there is no such folder.
pub fn list_source_dir(
    source: &PluginSource,
    fs: &dyn RuleTreeFs,
    rel: &str,
) -> Result<DirEntries, String> {
    match source {
        PluginSource::Folder(_) if has_source_dir(source, fs, rel) => {
            fs.list_dir(&source.locate(rel))
        }
        PluginSource::Folder(_) => Ok(DirEntries::default()),
        PluginSource::BuiltIn => Ok(built_in_entries(rel)),
    }
}

fn built_in_entries(rel: &str) -> DirEntries {
    let mut files = BTreeSet::new();
    let mut dirs = BTreeSet::new();
    let below = ASSETS
        .iter()
        .filter_map(|asset| asset.path.strip_prefix(rel)?.strip_prefix('/'));
    for path in below {
        match path.split_once('/') {
            Some((dir, _)) => dirs.insert(dir.to_string()),
            None => files.insert(path.to_string()),
        };
    }
    DirEntries {
        files: files.into_iter().collect(),
        dirs: dirs.into_iter().collect(),
        others: Vec::new(),
    }
}
