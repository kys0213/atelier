use crate::assets;
use crate::drift::core::artifact::ArtifactFs;
use crate::drift::core::types::ArtifactContent;

/// Where the originals that installed copies are judged against come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginSource {
    /// A plugin root on disk.
    Folder(String),
    BuiltIn,
}

impl PluginSource {
    pub fn from_flag(plugin_root: Option<String>) -> Self {
        plugin_root.map_or(PluginSource::BuiltIn, PluginSource::Folder)
    }

    /// How messages name the original at `rel`.
    pub fn locate(&self, rel: &str) -> String {
        match self {
            PluginSource::Folder(root) => format!("{root}/{rel}"),
            PluginSource::BuiltIn => format!("{rel} (built into atelier)"),
        }
    }

    pub fn has_file(&self, fs: &(impl ArtifactFs + ?Sized), rel: &str) -> bool {
        match self {
            PluginSource::Folder(_) => fs.exists(&self.locate(rel)),
            PluginSource::BuiltIn => assets::content(rel).is_some(),
        }
    }

    pub fn read(&self, fs: &(impl ArtifactFs + ?Sized), rel: &str) -> Result<String, String> {
        let path = self.locate(rel);
        match self {
            PluginSource::Folder(_) => match fs.read(&path)? {
                ArtifactContent::Utf8(content) => Ok(content),
                ArtifactContent::NonUtf8 => {
                    Err(format!("plugin source file is not valid UTF-8: {path}"))
                }
            },
            PluginSource::BuiltIn => assets::content(rel)
                .map(str::to_string)
                .ok_or_else(|| format!("plugin source file not found: {path}")),
        }
    }
}
