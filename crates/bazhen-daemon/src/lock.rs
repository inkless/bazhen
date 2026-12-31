//! The start-up locks, each an exclusive `flock` on a file, held for the daemon's whole life: one
//! beside the socket, then one in the data folder, as daemons on two sockets may share that. The
//! first tells whether a daemon is there. A daemon holds it while it starts, serves, drains and is
//! stuck, so start-up never takes over a socket whose daemon lives, whatever a probe of the socket
//! says. On macOS a stuck daemon's full backlog refuses a connect as a stale socket does, and two
//! starts can both probe before either binds; only the lock tells those apart.

use std::fs::{File, OpenOptions};
use std::io::Write as _;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::Path;
use std::time::{Duration, Instant};

use bazhen_client::read_regular;
use rustix::fs::{FlockOperation, flock};
use rustix::io::Errno;

use crate::probe::Answer;

/// How often a start waits on a lock another daemon holds.
const RETRY: Duration = Duration::from_millis(100);
/// More than a socket's path and a newline take.
const NAME_MAX: u64 = 1024;

/// The lock, held until it is dropped or the process ends, however it ends. The file is
/// close-on-exec, so no child, a holder that outlives the daemon included, keeps it held.
#[derive(Debug)]
pub(crate) struct Lock {
    file: File,
}

/// Why a start didn't get the lock, or got it over a socket something else still holds.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Claim {
    /// A daemon answers on the socket.
    #[error("a daemon answers")]
    Running,
    /// The lock is this start's, but something holds the socket without answering.
    #[error("no answer ({seen})")]
    Silent { seen: String },
    /// Another daemon held the lock throughout the wait, and never answered on the socket.
    #[error("held")]
    Held,
    #[error("{0}")]
    Io(#[from] std::io::Error),
}

/// The lock at `path`, or `None` while another open of it holds it, in this process or another.
pub(crate) fn try_lock(path: &Path) -> std::io::Result<Option<Lock>> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(path)?;
    lock_opened(file, path)
}

/// The lock on `file`, opened at `path`, or `None` while it is held, or once `path` names another
/// file: one removed between the open and the lock may have been made afresh and locked by
/// another start, which a lock on the old one wouldn't hold off.
fn lock_opened(file: File, path: &Path) -> std::io::Result<Option<Lock>> {
    match flock(&file, FlockOperation::NonBlockingLockExclusive) {
        Ok(()) if same_file(&file, path)? => Ok(Some(Lock { file })),
        Ok(()) | Err(Errno::WOULDBLOCK) => Ok(None),
        Err(err) => Err(err.into()),
    }
}

fn same_file(file: &File, path: &Path) -> std::io::Result<bool> {
    use std::os::unix::fs::MetadataExt as _;
    let held = file.metadata()?;
    match std::fs::metadata(path) {
        Ok(named) => Ok((named.dev(), named.ino()) == (held.dev(), held.ino())),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err),
    }
}

/// How a wait for a lock ended.
enum Waited {
    Locked(Lock),
    /// Another daemon holds it, and answers.
    Answered,
    /// Another daemon held it throughout, and never answered.
    Held,
}

/// Tries the lock at `path` again for up to `wait` while another daemon holds it and doesn't
/// answer, as `answers` says: it may be starting, or stopping, as it removes its socket before it
/// stops listening, and holds its locks to the end.
fn wait_for(
    path: &Path,
    wait: Duration,
    mut answers: impl FnMut() -> bool,
) -> std::io::Result<Waited> {
    let begun = Instant::now();
    loop {
        if let Some(lock) = try_lock(path)? {
            return Ok(Waited::Locked(lock));
        }
        if answers() {
            return Ok(Waited::Answered);
        }
        if begun.elapsed() >= wait {
            return Ok(Waited::Held);
        }
        std::thread::sleep(RETRY);
    }
}

/// The lock beside the socket, at `path`, taken only where nothing answers `probe`, and waited for
/// for up to `wait` while a daemon that doesn't answer holds it.
pub(crate) fn claim(
    path: &Path,
    wait: Duration,
    mut probe: impl FnMut() -> Answer,
) -> Result<Lock, Claim> {
    match wait_for(path, wait, || matches!(probe(), Answer::Daemon { .. }))? {
        // A daemon of a build without the lock, or one whose lock file someone removed.
        Waited::Locked(lock) => match probe() {
            Answer::Nothing => Ok(lock),
            Answer::Silent { seen } => Err(Claim::Silent { seen }),
            Answer::Daemon { .. } => Err(Claim::Running),
        },
        Waited::Answered => Err(Claim::Running),
        Waited::Held => Err(Claim::Held),
    }
}

/// Why a start didn't get the data folder's lock.
#[derive(Debug, thiserror::Error)]
pub(crate) enum InUse {
    /// The daemon on `socket` holds it, and answers there.
    #[error("the daemon on {socket} answers")]
    Running { socket: String },
    /// A daemon held it throughout the wait without answering, on `socket` where it said one.
    #[error("held")]
    Held { socket: Option<String> },
    #[error("{0}")]
    Io(#[from] std::io::Error),
}

/// The data folder's lock, at `path`, for the daemon on `socket`, which it then names in the file:
/// a start on another socket finds it there, and says it. While another daemon holds the lock
/// without answering, it is waited for for up to `wait`.
pub(crate) fn claim_folder(
    path: &Path,
    socket: &str,
    wait: Duration,
    mut probe: impl FnMut(&Path) -> Answer,
) -> Result<Lock, InUse> {
    let mut answering = None;
    let waited = wait_for(path, wait, || {
        answering = named_in(path).filter(|named| {
            matches!(probe(Path::new(named)), Answer::Daemon { .. })
                // Until its holder has named its own, the file names the socket of the one before,
                // where a daemon on another folder may answer by now.
                && named_in(path).as_ref() == Some(named)
        });
        answering.is_some()
    })?;
    match (waited, answering) {
        (Waited::Locked(lock), _) => {
            name(&lock.file, socket);
            Ok(lock)
        }
        (Waited::Answered, Some(socket)) => Err(InUse::Running { socket }),
        (Waited::Answered | Waited::Held, _) => Err(InUse::Held {
            socket: named_in(path),
        }),
    }
}

/// Writes `socket` as the whole of `file`, or nothing where it can't: the lock holds without it.
fn name(mut file: &File, socket: &str) {
    let named = file
        .set_len(0)
        .and_then(|()| file.write_all(format!("{socket}\n").as_bytes()));
    if let Err(err) = named {
        tracing::warn!("bazhen: can't name its socket in the data folder's lock: {err}");
        let _ = file.set_len(0);
    }
}

/// The socket the file at `path` names, if it holds the whole of one the CLI can be given.
fn named_in(path: &Path) -> Option<String> {
    let bytes = read_regular(path, NAME_MAX).ok()?;
    let socket = std::str::from_utf8(&bytes).ok()?.strip_suffix('\n')?;
    let whole = socket.starts_with('/') && !socket.chars().any(char::is_control);
    whole.then(|| socket.to_owned())
}

#[cfg(test)]
mod tests {
    use crate::testing::Made as _;
    use std::os::unix::fs::PermissionsExt as _;
    use std::process::{Child, Command, Stdio};

    use super::*;
    use crate::session::in_own_session;
    use crate::testing::TempDir;

    const QUICK: Duration = Duration::from_millis(300);

    fn daemon() -> Answer {
        Answer::Daemon { protocol_id: None }
    }

    #[test]
    fn a_second_open_is_held_off_even_in_this_process_until_the_first_lets_go() {
        let dir = TempDir::new("lock-twice");
        let path = dir.path().join("bazhen.sock.lock");
        let first = try_lock(&path).unwrap();
        let second = try_lock(&path).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        drop(first);
        let after = try_lock(&path).unwrap();
        assert!(second.is_none());
        assert!(after.is_some());
        assert_eq!(mode, 0o600);
    }

    #[test]
    fn takes_a_free_lock_only_where_nothing_answers_on_the_socket() {
        let dir = TempDir::new("lock-free");
        let path = dir.path().join("bazhen.sock.lock");
        let answers = [
            Answer::Nothing,
            Answer::Silent {
                seen: "timed out".to_owned(),
            },
            daemon(),
        ];
        let claimed = answers.map(|answer| match claim(&path, QUICK, || answer.clone()) {
            Ok(_) => "taken".to_owned(),
            Err(err) => err.to_string(),
        });
        assert_eq!(
            claimed,
            ["taken", "no answer (timed out)", "a daemon answers"]
        );
    }

    #[test]
    fn a_held_lock_whose_daemon_answers_is_a_daemon_running() {
        let dir = TempDir::new("lock-running");
        let path = dir.path().join("bazhen.sock.lock");
        let _held = try_lock(&path).unwrap().unwrap();
        let begun = Instant::now();
        let claimed = claim(&path, Duration::from_secs(5), daemon);
        assert!(matches!(claimed, Err(Claim::Running)), "{claimed:?}");
        assert!(begun.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn a_held_lock_whose_daemon_never_answers_is_given_up_on_after_the_wait() {
        let dir = TempDir::new("lock-held");
        let path = dir.path().join("bazhen.sock.lock");
        let _held = try_lock(&path).unwrap().unwrap();
        let begun = Instant::now();
        let claimed = claim(&path, QUICK, || Answer::Nothing);
        let took = begun.elapsed();
        assert!(matches!(claimed, Err(Claim::Held)), "{claimed:?}");
        assert!(took >= QUICK && took < QUICK * 3, "{took:?}");
    }

    #[test]
    fn a_lock_let_go_during_the_wait_is_taken() {
        let dir = TempDir::new("lock-released");
        let path = dir.path().join("bazhen.sock.lock");
        let held = try_lock(&path).unwrap().unwrap();
        let letting_go = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            drop(held);
        });
        let claimed = claim(&path, Duration::from_secs(5), || Answer::Nothing);
        letting_go.join().unwrap();
        assert!(claimed.is_ok(), "{claimed:?}");
    }

    /// A child the daemon starts, in a session of its own, waiting on its stdin until the test
    /// closes it.
    fn child(stdout: Stdio) -> Child {
        in_own_session(&mut Command::new("/bin/sh"))
            .args(["-c", "read line || true"])
            .stdin(Stdio::piped())
            .stdout(stdout)
            .spawn()
            .unwrap()
    }

    fn end(mut child: Child) {
        drop(child.stdin.take());
        assert!(child.wait().unwrap().success());
    }

    #[test]
    fn a_child_started_while_the_lock_is_held_doesnt_keep_it_once_the_daemon_lets_go() {
        let dir = TempDir::new("lock-child");
        let path = dir.path().join("bazhen.sock.lock");
        let lock = try_lock(&path).unwrap().unwrap();
        let spawned = child(Stdio::null());
        drop(lock);
        let after = try_lock(&path).unwrap();
        end(spawned);
        assert!(after.is_some(), "a child kept the lock");
    }

    #[test]
    fn a_child_handed_the_lock_file_keeps_it_held() {
        let dir = TempDir::new("lock-handed");
        let path = dir.path().join("bazhen.sock.lock");
        let file = File::create(&path).unwrap();
        flock(&file, FlockOperation::NonBlockingLockExclusive).unwrap();
        let spawned = child(Stdio::from(file.try_clone().unwrap()));
        drop(file);
        let while_it_runs = try_lock(&path).unwrap();
        end(spawned);
        let once_it_ended = try_lock(&path).unwrap();
        assert!(
            while_it_runs.is_none(),
            "the test can't see a lock a child keeps"
        );
        assert!(once_it_ended.is_some());
    }

    #[test]
    fn a_lock_on_a_file_since_replaced_at_its_path_is_no_lock() {
        let dir = TempDir::new("lock-replaced");
        let path = dir.path().join("bazhen.sock.lock");
        let opened = File::create(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        std::fs::write(&path, "").unwrap();
        let on_the_old = lock_opened(opened, &path).unwrap();
        let on_the_new = try_lock(&path).unwrap();
        assert!(on_the_old.is_none());
        assert!(
            on_the_new.is_some(),
            "the lock on the old file wasn't let go"
        );
    }

    /// A data folder's lock held by the daemon on `socket`.
    fn folder_held_by(path: &Path, socket: &str) -> Lock {
        claim_folder(path, socket, QUICK, |_| Answer::Nothing).unwrap()
    }

    #[test]
    fn a_folder_whose_daemon_answers_is_refused_at_once_naming_its_socket() {
        let dir = TempDir::new("folder-running");
        let path = dir.path().join("bazhen.lock");
        std::fs::write(&path, "/run/a/much/longer/one/before/bazhen.sock\n").unwrap();
        let _held = folder_held_by(&path, "/run/first.sock");
        let begun = Instant::now();
        let mut asked = Vec::new();
        let claimed = claim_folder(&path, "/run/second.sock", Duration::from_secs(5), |at| {
            asked.push(at.to_owned());
            daemon()
        });
        assert!(
            matches!(&claimed, Err(InUse::Running { socket }) if socket == "/run/first.sock"),
            "{claimed:?}"
        );
        assert_eq!(asked, [Path::new("/run/first.sock")]);
        assert!(begun.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn a_folder_whose_daemon_never_answers_is_given_up_on_after_the_wait_naming_its_socket() {
        let dir = TempDir::new("folder-held");
        let path = dir.path().join("bazhen.lock");
        let _held = folder_held_by(&path, "/run/first.sock");
        let begun = Instant::now();
        let claimed = claim_folder(&path, "/run/second.sock", QUICK, |_| Answer::Nothing);
        let took = begun.elapsed();
        assert!(
            matches!(&claimed, Err(InUse::Held { socket: Some(socket) }) if socket == "/run/first.sock"),
            "{claimed:?}"
        );
        assert!(took >= QUICK && took < QUICK * 3, "{took:?}");
    }

    #[test]
    fn a_folder_let_go_during_the_wait_is_taken_and_then_names_the_new_socket() {
        let dir = TempDir::new("folder-released");
        let path = dir.path().join("bazhen.lock");
        let held = folder_held_by(&path, "/run/first.sock");
        let letting_go = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            drop(held);
        });
        let claimed = claim_folder(&path, "/run/2.sock", Duration::from_secs(5), |_| {
            Answer::Nothing
        });
        letting_go.join().unwrap();
        assert!(claimed.is_ok(), "{claimed:?}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "/run/2.sock\n");
    }

    #[test]
    fn names_no_daemon_that_answers_where_the_folders_holder_was_yet_to_name_its_own() {
        let dir = TempDir::new("folder-renamed");
        let path = dir.path().join("bazhen.lock");
        let _held = folder_held_by(&path, "/run/before.sock");
        // The holder names its own socket while the one before, now another folder's, is asked.
        let claimed = claim_folder(&path, "/run/second.sock", QUICK, |at| {
            if at == Path::new("/run/before.sock") {
                std::fs::write(&path, "/run/holder.sock\n").unwrap();
                daemon()
            } else {
                Answer::Nothing
            }
        });
        assert!(
            matches!(&claimed, Err(InUse::Held { socket: Some(socket) }) if socket == "/run/holder.sock"),
            "{claimed:?}"
        );
    }

    #[test]
    fn asks_no_socket_a_folders_lock_names_only_in_part_or_as_no_shell_should_be_given() {
        let dir = TempDir::new("folder-unnamed");
        let path = dir.path().join("bazhen.lock");
        let _held = try_lock(&path).unwrap().unwrap();
        for named in ["", "/run/ba", "bazhen.sock\n", "/run/a\u{1b}[2J.sock\n"] {
            std::fs::write(&path, named).unwrap();
            let claimed = claim_folder(&path, "/run/second.sock", Duration::ZERO, |_| daemon());
            assert!(
                matches!(claimed, Err(InUse::Held { socket: None })),
                "{named:?}: {claimed:?}"
            );
        }
    }
}
