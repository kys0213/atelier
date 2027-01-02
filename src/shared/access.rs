use std::ffi::CString;
use std::io::{Error, ErrorKind, Result};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Exists,
    Read,
    /// Runs a file, or reaches what is in a folder.
    Execute,
}

/// Asks the system, so that access lists count too.
pub fn check_access(path: &Path, access: Access) -> Result<()> {
    let mode = match access {
        Access::Exists => libc::F_OK,
        Access::Read => libc::R_OK,
        Access::Execute => libc::X_OK,
    };
    let path = CString::new(path.as_os_str().as_bytes())?;
    // SAFETY: `path` is a NUL-terminated string that outlives the call.
    match unsafe { libc::access(path.as_ptr(), mode) } {
        0 => Ok(()),
        _ => Err(Error::last_os_error()),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// Writes to the file that the path leads to.
    Write,
    /// Makes files in the folder.
    AddFiles,
    /// Removes the path itself, so a symbolic link and not what it leads to.
    Remove,
}

/// Whether permissions stop `change`, for the user that files are really
/// written as. `Ok` also when that cannot be found out.
pub fn check_change(path: &Path, change: Change) -> Result<()> {
    let (path, mode, flags) = question(path, change);
    let path = CString::new(path.as_os_str().as_bytes())?;
    let flags = flags | effective_user_flag();
    // SAFETY: `path` is a NUL-terminated string that outlives the call.
    if unsafe { libc::faccessat(libc::AT_FDCWD, path.as_ptr(), mode, flags) } == 0 {
        return Ok(());
    }
    let error = Error::last_os_error();
    match error.raw_os_error() {
        Some(libc::EACCES | libc::EPERM | libc::EROFS) => Err(error),
        _ => Ok(()),
    }
}

/// On Linux, a flag needs the newer system call `faccessat2`, so there is none
/// when the real user is the effective one anyway.
fn effective_user_flag() -> libc::c_int {
    // SAFETY: the calls have no preconditions.
    let is_same_user =
        unsafe { libc::getuid() == libc::geteuid() && libc::getgid() == libc::getegid() };
    if is_same_user {
        0
    } else {
        libc::AT_EACCESS
    }
}

/// For a folder, `W_OK` of macOS also asks for the right to add folders, and
/// does not ask for the right to remove files. These are the modes of
/// `<sys/unistd.h>` that ask for one right each.
#[cfg(target_os = "macos")]
fn question(path: &Path, change: Change) -> (&Path, libc::c_int, libc::c_int) {
    const WRITE_OK: libc::c_int = 1 << 10;
    const DELETE_OK: libc::c_int = 1 << 12;
    match change {
        Change::Write | Change::AddFiles => (path, WRITE_OK, 0),
        Change::Remove => (path, DELETE_OK, libc::AT_SYMLINK_NOFOLLOW),
    }
}

#[cfg(not(target_os = "macos"))]
fn question(path: &Path, change: Change) -> (&Path, libc::c_int, libc::c_int) {
    let asked = match change {
        Change::Write | Change::AddFiles => path,
        Change::Remove => path.parent().unwrap_or(path),
    };
    (asked, libc::W_OK, 0)
}

pub fn is_denied(path: &Path, access: Access) -> bool {
    check_access(path, access).is_err_and(|e| e.kind() == ErrorKind::PermissionDenied)
}

pub fn user_id() -> u32 {
    // SAFETY: the call has no preconditions.
    unsafe { libc::getuid() }
}
