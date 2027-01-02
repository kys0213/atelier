//! Keeping the content of a file in a new file beside it.

use crate::shared::text::escape_unprintable;
use std::fs::{self, OpenOptions, Permissions};
use std::io::{self, ErrorKind, Write as _};
use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};

const NAMES: usize = 100;

/// Calls `write_new` with names beside `file` until it has made a file. It
/// answers `false` when something already has the name.
pub fn back_up(
    file: &Path,
    stamp: &str,
    write_new: impl Fn(&Path) -> Result<bool, String>,
) -> Result<PathBuf, String> {
    let named = |end: &str| {
        let mut name = file.as_os_str().to_os_string();
        name.push(format!(".bak-{stamp}{end}"));
        PathBuf::from(name)
    };
    let first = named("");
    let others = (2..=NAMES).map(|n| named(&format!("-{n}")));
    for backup in std::iter::once(first.clone()).chain(others) {
        if write_new(&backup).map_err(|e| escape_unprintable(&e))? {
            return Ok(backup);
        }
    }
    let first = escape_unprintable(&first.to_string_lossy());
    Err(format!(
        "no free name for a backup: {first} to {first}-{NAMES} are taken — \
         move them away, then re-run"
    ))
}

/// Writes `content` to a new file whose permission bits are never wider than
/// those of `original`, or answers `false` when anything, even a broken
/// symbolic link, is already at `backup`. Access lists are not copied, and the
/// folder can still add its own.
pub fn write_as_private_as(original: &Path, backup: &Path, content: &[u8]) -> io::Result<bool> {
    let original = fs::metadata(original)?;
    let opened = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(backup);
    let mut file = match opened {
        Err(e) if e.kind() == ErrorKind::AlreadyExists => return Ok(false),
        opened => opened?,
    };
    file.write_all(content)?;
    let shared_bits = if file.metadata()?.gid() == original.gid() {
        0o777
    } else {
        0o700
    };
    // Some file systems, such as FAT on Linux, refuse to change permissions.
    let _ = file.set_permissions(Permissions::from_mode(original.mode() & shared_bits));
    Ok(true)
}
