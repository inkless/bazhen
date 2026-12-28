//! The programs the starter runs, started one at a time.
//!
//! On macOS std opens a pipe or a pair of sockets first, and says only then that no child gets it.
//! A child started in between keeps a copy for as long as it runs. If that is opencode's screen, an
//! answer of the hook client never ends, and every later report waits for it. So nothing in this
//! crate starts a child or makes a pair but through here.

use std::io;
use std::os::unix::net::UnixStream;
use std::process::{Child, Command};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Held while a child is started, its pipes made with it, and while a pair is made.
static ONE: Mutex<()> = Mutex::new(());

fn alone() -> MutexGuard<'static, ()> {
    ONE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Starts `command`, whose own input, output and errors no other child gets.
pub(crate) fn start(command: &mut Command) -> io::Result<Child> {
    let _alone = alone();
    command.spawn()
}

/// Two sockets, each the other's end, that no child gets unless it is given one.
pub(crate) fn pair() -> io::Result<(UnixStream, UnixStream)> {
    let _alone = alone();
    UnixStream::pair()
}

#[cfg(test)]
mod tests {
    use std::fmt::Debug;
    use std::sync::mpsc::{RecvTimeoutError, channel};
    use std::thread;
    use std::time::Duration;

    use super::*;

    /// Runs `with` beside a child that is being started, and has it wait until that has started.
    fn waits_its_turn<T: Send + Debug + 'static>(with: fn() -> io::Result<T>) {
        let (done, is_done) = channel();
        let other = alone();
        let running = thread::spawn(move || done.send(with().is_ok()));
        let early = is_done.recv_timeout(Duration::from_millis(300));
        assert_eq!(early, Err(RecvTimeoutError::Timeout));
        drop(other);
        assert_eq!(is_done.recv_timeout(Duration::from_secs(5)), Ok(true));
        running.join().unwrap().unwrap();
    }

    #[test]
    fn starts_a_child_only_once_no_other_is_being_started() {
        waits_its_turn(|| start(&mut Command::new("true"))?.wait());
    }

    #[test]
    fn makes_a_pair_only_while_no_child_is_being_started() {
        waits_its_turn(pair);
    }

    /// Only macOS has the time between the two in which a child gets what isn't its own.
    #[test]
    #[cfg(target_os = "macos")]
    fn gives_no_child_that_goes_on_the_end_another_answers_on() {
        use std::io::Read as _;
        use std::os::fd::OwnedFd;
        use std::process::Stdio;
        use std::sync::Barrier;

        for round in 0..500 {
            let both = Barrier::new(2);
            let (answer, mut going_on) = thread::scope(|threads| {
                let going_on = threads.spawn(|| {
                    both.wait();
                    start(
                        Command::new("cat")
                            .stdin(Stdio::piped())
                            .stdout(Stdio::null()),
                    )
                    .unwrap()
                });
                both.wait();
                let (mut ours, theirs) = pair().unwrap();
                // Before the command can end: macOS takes no limit once the other end is closed.
                ours.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                // The command holds the answer's other end, and goes with this line.
                let mut answers =
                    start(Command::new("true").stdout(OwnedFd::from(theirs))).unwrap();
                let going_on = going_on.join().unwrap();
                let answer = ours.read_to_end(&mut Vec::new());
                answers.wait().unwrap();
                (answer.map_err(|error| error.kind()), going_on)
            });
            // It ends as its input does.
            drop(going_on.stdin.take());
            going_on.wait().unwrap();
            assert_eq!(answer, Ok(0), "round {round}");
        }
    }
}
