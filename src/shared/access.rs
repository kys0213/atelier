use std::ffi::CString;
use std::io::{Error, ErrorKind, Result};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Exists,
    Read,
    /// Writes to a file, or adds and removes what is in a folder.
    Write,
    /// Runs a file, or reaches what is in a folder.
    Execute,
}

/// Asks the system, so that access lists count too.
pub fn check_access(path: &Path, access: Access) -> Result<()> {
    let mode = match access {
        Access::Exists => libc::F_OK,
        Access::Read => libc::R_OK,
        Access::Write => libc::W_OK,
        Access::Execute => libc::X_OK,
    };
    let path = CString::new(path.as_os_str().as_bytes())?;
    // SAFETY: `path` is a NUL-terminated string that outlives the call.
    match unsafe { libc::access(path.as_ptr(), mode) } {
        0 => Ok(()),
        _ => Err(Error::last_os_error()),
    }
}

pub fn is_denied(path: &Path, access: Access) -> bool {
    check_access(path, access).is_err_and(|e| e.kind() == ErrorKind::PermissionDenied)
}

pub fn user_id() -> u32 {
    // SAFETY: the call has no preconditions.
    unsafe { libc::getuid() }
}
