//! The environment a process runs with, as Linux shows it.

use std::collections::BTreeMap;
use std::io;
use std::thread;
use std::time::{Duration, Instant};

use crate::Error;

/// How long after one reading the next is made.
const APART: Duration = Duration::from_millis(20);

/// The environment the process `pid` runs with, read within `within`. One in the middle of an exec
/// briefly shows none, which no terminal's process has once it runs, since each is given a TERM.
/// The kernel hands a long one over in pieces, so an exec between two of them cuts the reading
/// short: one is taken only where it ends as an environment does, in a NUL, and the reading before
/// it was the same.
///
/// # Errors
///
/// Where none can be read, as of a process that has ended, or none is taken in that time.
pub fn of(pid: u64, within: Duration) -> Result<BTreeMap<String, String>, Error> {
    let raw = settled(within, || std::fs::read(format!("/proc/{pid}/environ")))
        .map_err(Error::io(format!("reading the environment of {pid}")))?;
    let entries = raw.split(|b| *b == 0).filter_map(|entry| {
        let entry = String::from_utf8_lossy(entry);
        let (k, v) = entry.split_once('=')?;
        Some((k.to_owned(), v.to_owned()))
    });
    Ok(entries.collect())
}

/// The first of what `read` gives that is whole and as the one before it. A process belongs to root
/// for a moment of its exec, when only root may read its environment: a reading refused then is made
/// again.
fn settled(within: Duration, mut read: impl FnMut() -> io::Result<Vec<u8>>) -> io::Result<Vec<u8>> {
    let started = Instant::now();
    let mut before = None;
    loop {
        let raw = match read() {
            Ok(raw) => Some(raw),
            Err(err)
                if err.kind() == io::ErrorKind::PermissionDenied && started.elapsed() <= within =>
            {
                None
            }
            Err(err) => return Err(err),
        };
        if raw.as_ref().is_some_and(|raw| raw.ends_with(b"\0")) && raw == before {
            return Ok(raw.unwrap_or_default());
        }
        if started.elapsed() > within {
            let long = |raw: &Option<Vec<u8>>| raw.as_ref().map(Vec::len);
            return Err(io::Error::other(format!(
                "no whole environment twice alike: {:?} bytes, then {:?}",
                long(&before),
                long(&raw)
            )));
        }
        before = raw;
        thread::sleep(APART);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What [`settled`] makes of `readings`, the last of which is read over and over, within
    /// `within`, and how many it read.
    fn settled_on(
        within: Duration,
        readings: &[Result<&[u8], io::ErrorKind>],
    ) -> (Result<Vec<u8>, io::ErrorKind>, usize) {
        let mut read = 0;
        let settled = settled(within, || {
            let reading = readings[read.min(readings.len() - 1)];
            read += 1;
            reading.map(<[u8]>::to_vec).map_err(io::Error::from)
        });
        (settled.map_err(|err| err.kind()), read)
    }

    const REFUSED: Result<&[u8], io::ErrorKind> = Err(io::ErrorKind::PermissionDenied);
    const WHOLE: &[u8] = b"TERM=xterm\0";

    #[test]
    fn reads_an_environment_again_that_was_refused_in_the_middle_of_an_exec() {
        let long = Duration::from_secs(10);
        let readings = [Ok(WHOLE), REFUSED, Ok(WHOLE), Ok(WHOLE)];
        assert_eq!(settled_on(long, &readings), (Ok(WHOLE.to_vec()), 4));
    }

    #[test]
    fn gives_up_on_an_environment_that_stays_refused_and_at_once_on_one_that_is_gone() {
        // Far more than two readings take, so a pause of a busy computer can't end it after one.
        let (stays, read) = settled_on(Duration::from_secs(1), &[REFUSED]);
        assert_eq!(
            (stays, read > 1),
            (Err(io::ErrorKind::PermissionDenied), true)
        );
        let gone = settled_on(Duration::from_secs(10), &[Err(io::ErrorKind::NotFound)]);
        assert_eq!(gone, (Err(io::ErrorKind::NotFound), 1));
    }
}
