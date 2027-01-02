use crate::shared::backup::{back_up, write_as_private_as};
use crate::shared::replace::replace_file;
use crate::shared::store::check_unique_keys;
use serde_json::{Map, Value};
use std::path::PathBuf;

#[derive(Debug, PartialEq)]
pub enum EnvEdit {
    /// The whole new file content, not a patch.
    Add(String),
    Present(Value),
    Unusable(String),
}

pub fn ensure_env_key(existing: Option<&str>, key: &str, value: &str) -> EnvEdit {
    let existing = existing.map(str::trim).filter(|s| !s.is_empty());
    let mut settings = match existing {
        None => Map::new(),
        Some(text) => match serde_json::from_str::<Value>(text) {
            Ok(Value::Object(map)) => map,
            Ok(_) => return EnvEdit::Unusable("settings is not a JSON object".to_string()),
            Err(e) => return EnvEdit::Unusable(format!("settings is not valid JSON: {e}")),
        },
    };

    let env = settings
        .entry("env")
        .or_insert_with(|| Value::Object(Map::new()));
    let Some(env) = env.as_object_mut() else {
        return EnvEdit::Unusable("`env` is not a JSON object".to_string());
    };
    if let Some(current) = env.get(key) {
        return EnvEdit::Present(current.clone());
    }
    if let Some(Err(e)) = existing.map(|text| check_unique_keys(text.as_bytes())) {
        return EnvEdit::Unusable(format!("saving settings would lose a value: {e}"));
    }
    env.insert(key.to_string(), Value::String(value.to_string()));

    let mut content =
        serde_json::to_string_pretty(&Value::Object(settings)).unwrap_or_else(|_| "{}".into());
    content.push('\n');
    EnvEdit::Add(content)
}

pub trait SettingsFile {
    /// `Ok(None)` when the file does not exist.
    fn read(&self) -> Result<Option<String>, String>;
    /// Returns the backup path when a previous file existed.
    fn replace(&self, content: &str) -> Result<Option<String>, String>;
}

pub struct FsSettingsFile {
    path: PathBuf,
}

impl FsSettingsFile {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }
}

impl SettingsFile for FsSettingsFile {
    fn read(&self) -> Result<Option<String>, String> {
        match std::fs::read_to_string(&self.path) {
            Ok(s) => Ok(Some(s)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    fn replace(&self, content: &str) -> Result<Option<String>, String> {
        let before = self.read()?;
        let backup = match &before {
            None => None,
            Some(before) => {
                let target = std::fs::canonicalize(&self.path).map_err(|e| e.to_string())?;
                let stamp = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or_default();
                let backup = back_up(&target, &stamp.to_string(), |backup| {
                    write_as_private_as(&target, backup, before.as_bytes())
                        .map_err(|e| e.to_string())
                })?;
                Some(backup.to_string_lossy().into_owned())
            }
        };
        replace_file(&self.path, before.as_deref(), content).map_err(|e| e.to_string())?;
        Ok(backup)
    }
}
