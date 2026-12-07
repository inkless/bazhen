#![expect(
    unsafe_code,
    reason = "libproc's proc_listpids, which lists a process's children or a group's members, and \
              proc_pidinfo, which reads a process's resident memory and its name, are what ps \
              calls; rustix covers neither, and only unsafe can call them; libproc answers 0 for \
              an error, so this thread's errno, which only __error reaches, is written 0 before \
              each call"
)]

//! What a run reads of its processes on macOS, from libproc in this process: no `ps` to start, so
//! none that a loaded machine can hold past its limit.
//!
//! libproc reads a process's memory only for its own user, where `ps`, which is setuid root, read
//! any. A process that runs as another user, such as a `ps` the run starts, or one it starts that
//! keeps that user, is therefore left out of the run's memory, and the run names it. One that
//! lives through `FOREIGN_SAMPLES` of the watchdog's samples fails the run, so the cap misses only
//! the memory of a short-lived one, such as `ps`. Its children that run as this user are weighed.

use std::io;
use std::mem::MaybeUninit;
use std::ptr;

/// `proc_listpids`'s `PROC_PGRP_ONLY` and `PROC_PPID_ONLY` (XNU `bsd/sys/proc_info.h`), which libc
/// doesn't define.
const PROC_PGRP_ONLY: u32 = 2;
const PROC_PPID_ONLY: u32 = 6;

/// The processes whose parent is `pid`, zombies included.
pub(crate) fn children(pid: u32) -> io::Result<Vec<u32>> {
    listed(PROC_PPID_ONLY, pid)
}

/// The processes in group `pgid`, zombies included.
pub(crate) fn group(pgid: u32) -> io::Result<Vec<u32>> {
    listed(PROC_PGRP_ONLY, pgid)
}

/// `pid`'s resident memory in bytes, what `ps -o rss` gives in KiB. It leaves out compressed
/// memory, which a process's footprint counts. The error is the call's own: `ESRCH` for a pid with
/// no process or a zombie's, `EPERM` for another user's.
pub(crate) fn resident(pid: u32) -> io::Result<u64> {
    info::<libc::proc_taskinfo>(pid).map(|task| task.pti_resident_size)
}

/// The user `pid` runs as, its effective uid, which libproc gives for any user's process. The error
/// is the call's own: `ESRCH` for a pid with no process or a zombie's.
pub(crate) fn owner(pid: u32) -> io::Result<u32> {
    info::<libc::proc_bsdshortinfo>(pid).map(|short| short.pbsi_uid)
}

/// `pid`'s name, as the kernel cut it to 16 bytes. The error is the call's own: `ESRCH` for a pid
/// with no process or a zombie's.
pub(crate) fn name(pid: u32) -> io::Result<String> {
    let short = info::<libc::proc_bsdshortinfo>(pid)?;
    let bytes: Vec<u8> = short
        .pbsi_comm
        .iter()
        .map(|c| c.to_ne_bytes()[0])
        .take_while(|&b| b != 0)
        .collect();
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// The processes `proc_listpids` lists of `kind` for `of`.
fn listed(kind: u32, of: u32) -> io::Result<Vec<u32>> {
    let pids = crate::read::grown(|room| {
        let (buffer, size) = match room {
            Some(room) => (
                room.as_mut_ptr().cast(),
                libc::c_int::try_from(std::mem::size_of_val(room)).map_err(io::Error::other)?,
            ),
            None => (ptr::null_mut(), 0),
        };
        answered(|| {
            // SAFETY: `buffer` is null, for the size the answer needs, or writable for `size`
            // bytes, which the call writes no more than, and it returns how many it wrote.
            unsafe { libc::proc_listpids(kind, of, buffer, size) }
        })
    })?;
    Ok(pids
        .into_iter()
        .filter_map(|pid| u32::try_from(pid).ok())
        .filter(|&pid| pid > 0)
        .collect())
}

/// A record `proc_pidinfo` writes whole for its `FLAVOR`.
///
/// # Safety
///
/// Each field of the type is an integer or an array of them, so any bytes are a valid value, and
/// `FLAVOR` is the flavor whose record it is.
unsafe trait Info: Copy {
    const FLAVOR: libc::c_int;
}

// SAFETY: `proc_taskinfo` is integers alone, and `PROC_PIDTASKINFO`'s record.
unsafe impl Info for libc::proc_taskinfo {
    const FLAVOR: libc::c_int = libc::PROC_PIDTASKINFO;
}

// SAFETY: `proc_bsdshortinfo` is integers and arrays of them alone, and `PROC_PIDT_SHORTBSDINFO`'s
// record.
unsafe impl Info for libc::proc_bsdshortinfo {
    const FLAVOR: libc::c_int = libc::PROC_PIDT_SHORTBSDINFO;
}

/// `pid`'s record `T`, from `proc_pidinfo`.
fn info<T: Info>(pid: u32) -> io::Result<T> {
    let raw = libc::c_int::try_from(pid).map_err(io::Error::other)?;
    let mut record = MaybeUninit::<T>::uninit();
    let size = libc::c_int::try_from(std::mem::size_of::<T>()).map_err(io::Error::other)?;
    let written = answered(|| {
        // SAFETY: `record` is writable for `size` bytes, which the call writes no more than, and
        // it returns how many it wrote.
        unsafe { libc::proc_pidinfo(raw, T::FLAVOR, 0, record.as_mut_ptr().cast(), size) }
    })?;
    if usize::try_from(size).ok() != Some(written) {
        return Err(io::Error::other(format!(
            "process {pid}'s record came short: {written} of {size} bytes"
        )));
    }
    // SAFETY: the call wrote the whole record, and `T` is an `Info`, which any bytes make valid.
    Ok(unsafe { record.assume_init() })
}

/// The bytes a libproc `call` wrote, or its error. libproc answers 0 for an error, with `errno`
/// set, so `errno` is cleared first and 0 with none is an empty answer.
fn answered(call: impl FnOnce() -> libc::c_int) -> io::Result<usize> {
    // SAFETY: `__error` takes nothing and gives this thread's `errno`.
    let errno = unsafe { libc::__error() };
    // SAFETY: it points at this thread's `errno`, an int it may write for as long as it runs.
    unsafe { *errno = 0 };
    let written = call();
    let error = io::Error::last_os_error();
    match usize::try_from(written) {
        Ok(0) if error.raw_os_error().is_some_and(|errno| errno != 0) => Err(error),
        Ok(written) => Ok(written),
        Err(_) => Err(error),
    }
}
