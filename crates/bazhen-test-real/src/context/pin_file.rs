//! Opens pins relative to the selected tree without following any link below its root.

#![expect(unsafe_code, reason = "stable std has no descriptor relative open")]

use std::ffi::{CString, OsStr};
use std::fs::{File, OpenOptions};
use std::io::{self, ErrorKind};
use std::os::fd::{AsRawFd as _, FromRawFd as _};
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Component, Path};

pub(super) fn open(root: &Path, path: &Path) -> io::Result<File> {
    let bad_path = || io::Error::new(ErrorKind::InvalidInput, "expected a relative pin path");
    let mut parts = path.components();
    let Some(Component::Normal(name)) = parts.next_back() else {
        return Err(bad_path());
    };
    let mut dir = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(root)?;
    // Open each component through its parent descriptor so a replacement symlink cannot
    // redirect a later lookup, and pass only a single name to each open.
    for part in parts {
        let Component::Normal(part) = part else {
            return Err(bad_path());
        };
        dir = open_child(&dir, part, libc::O_DIRECTORY)?;
    }
    // A FIFO must not block the open before we can check the descriptor's type.
    open_child(&dir, name, libc::O_NONBLOCK)
}

fn open_child(dir: &File, name: &OsStr, flags: libc::c_int) -> io::Result<File> {
    let name = CString::new(name.as_bytes())?;
    let flags = flags | libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
    // SAFETY: dir owns a live descriptor, name is NUL terminated, and flags do not create a file.
    let fd = unsafe { libc::openat(dir.as_raw_fd(), name.as_ptr(), flags) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: openat returned a fresh descriptor, whose ownership passes to File.
    Ok(unsafe { File::from_raw_fd(fd) })
}
