//! A few slots for work that slows with how many do it at once, shared by every process that names
//! the same directory: each slot is a file there, held by a lock on it. The lock is on the open
//! file, so the system lets it go when its holder closes the file or exits however it ends.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use crate::Error;

/// How long a taker waits between looks at slots that were all held.
const POLL: Duration = Duration::from_millis(50);

/// One slot of a directory's, held until it is dropped.
#[derive(Debug)]
pub struct Slot {
    _held: File,
}

/// One of `slots` slots in `dir`, waiting for one to be let go while all are held, for at most
/// `within`.
///
/// # Errors
///
/// When `dir` or a slot's file can't be made or locked, or no slot was free within `within`.
pub fn take(dir: &Path, slots: usize, within: Duration) -> Result<Slot, Error> {
    fs::create_dir_all(dir).map_err(Error::at(dir))?;
    let deadline = Instant::now() + within;
    loop {
        for slot in 0..slots {
            let path = dir.join(format!("slot-{slot}"));
            let file = OpenOptions::new()
                .create(true)
                .truncate(false)
                .write(true)
                .open(&path)
                .map_err(Error::at(&path))?;
            match file.try_lock() {
                Ok(()) => return Ok(Slot { _held: file }),
                Err(TryLockError::WouldBlock) => {}
                Err(TryLockError::Error(e)) => return Err(Error::at(&path)(e)),
            }
        }
        if Instant::now() >= deadline {
            return Err(Error::Failed(format!(
                "no slot of {slots} in {} free within {within:?}",
                dir.display()
            )));
        }
        thread::sleep(POLL);
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    /// A directory of the test's own, removed as it is dropped.
    struct Dir(PathBuf);

    impl Dir {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            Self(std::env::temp_dir().join(format!("bz-slots-{}-{n}", std::process::id())))
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            drop(fs::remove_dir_all(&self.0));
        }
    }

    // Each take opens its slot's file afresh, and a lock is on the open file, so two takes here
    // contend as two processes' would.
    #[test]
    fn admits_as_many_as_there_are_slots_and_the_next_once_one_is_let_go() {
        let dir = Dir::new();
        let held: Vec<_> = (0..3)
            .map(|_| take(&dir.0, 3, Duration::ZERO))
            .collect::<Result<_, _>>()
            .unwrap();
        let refused = take(&dir.0, 3, Duration::from_millis(120)).map(drop);
        assert_eq!(
            refused.map_err(|e| e.to_string()),
            Err(format!(
                "no slot of 3 in {} free within 120ms",
                dir.0.display()
            ))
        );
        drop(held);
        assert!(take(&dir.0, 3, Duration::ZERO).is_ok());
    }

    #[test]
    fn waits_for_a_slot_let_go_while_it_waits() {
        let dir = Dir::new();
        let only = take(&dir.0, 1, Duration::ZERO).unwrap();
        let freed = thread::spawn(move || {
            thread::sleep(Duration::from_millis(200));
            drop(only);
        });
        let started = Instant::now();
        let next = take(&dir.0, 1, Duration::from_secs(10));
        freed.join().unwrap();
        assert!(next.is_ok(), "{next:?}");
        assert!(started.elapsed() >= Duration::from_millis(200));
    }
}
