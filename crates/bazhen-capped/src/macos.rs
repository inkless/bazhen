#![expect(
    unsafe_code,
    reason = "libproc's proc_listpids, which lists a process's children or a group's members, and \
              proc_pidinfo, which reads a process's resident memory and its name, are what ps \
              calls; rustix covers neither, and only unsafe can call them; libproc answers 0 for \
              an error, so this thread's errno, which only __error reaches, is written 0 before \
              each call, and a list it wrote is given its length by Vec::set_len"
)]

//! What a run reads of its processes on macOS, from libproc in this process: no `ps` to start, so
//! none that a loaded machine can hold past its limit.
//!
//! libproc reads a process's memory only for its own user, where `ps`, which is setuid root, read
//! any. A process of another user in a run, such as a `ps` the run starts, is therefore left out of
//! the run's memory, and the run says so but still passes: the cap misses that process's own
//! memory. Its children, listed for any user, are still weighed.

use std::io;
use std::mem::MaybeUninit;
use std::ptr;

/// `proc_listpids`'s `PROC_PGRP_ONLY` and `PROC_PPID_ONLY` (XNU `bsd/sys/proc_info.h`), which libc
/// doesn't define.
const PROC_PGRP_ONLY: u32 = 2;
const PROC_PPID_ONLY: u32 = 6;
/// How many times a list is asked for again when it filled the room it was given.
const LIST_TRIES: usize = 4;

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
    let pids = list::<libc::pid_t>(|buffer, size| {
        // SAFETY: `buffer` is null, for the size the answer needs, or writable for `size` bytes,
        // which the call writes no more than, and it returns how many it wrote.
        unsafe { libc::proc_listpids(kind, of, buffer, size) }
    })?;
    Ok(pids
        .into_iter()
        .filter_map(|pid| u32::try_from(pid).ok())
        .filter(|&pid| pid > 0)
        .collect())
}

/// A record `proc_pidinfo` writes whole: each field an integer or an array of them, so any bytes
/// it writes are a valid value.
trait Info: Copy {
    const FLAVOR: libc::c_int;
}

impl Info for libc::proc_taskinfo {
    const FLAVOR: libc::c_int = libc::PROC_PIDTASKINFO;
}

impl Info for libc::proc_bsdshortinfo {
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

/// The `T`s a libproc list `call` gives, asked first for the size it needs, then again with more
/// room while the answer fills what it was given, which may have cut it short.
fn list<T: Copy>(
    mut call: impl FnMut(*mut libc::c_void, libc::c_int) -> libc::c_int,
) -> io::Result<Vec<T>> {
    let item = std::mem::size_of::<T>();
    let mut room = answered(|| call(ptr::null_mut(), 0))? / item + 16;
    for _ in 0..LIST_TRIES {
        let mut listed = Vec::<T>::with_capacity(room);
        let size = room
            .checked_mul(item)
            .and_then(|size| libc::c_int::try_from(size).ok())
            .ok_or_else(|| io::Error::other(format!("a list of {room} entries")))?;
        let written = answered(|| call(listed.as_mut_ptr().cast(), size))?;
        if !written.is_multiple_of(item) {
            return Err(io::Error::other(format!(
                "a list of {written} bytes, not a whole number of {item}"
            )));
        }
        let count = written / item;
        if count < room {
            // SAFETY: the call wrote `written` bytes from the start of `listed`'s room, `count`
            // whole `T`s, each plain integers.
            unsafe { listed.set_len(count) };
            return Ok(listed);
        }
        room = room.saturating_mul(2);
    }
    Err(io::Error::other(
        "the list filled the room it was given each time it was asked",
    ))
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
