//! Where a home's holders bind their sockets: the `holders` directory of a private root, which is
//! the daemon's run directory, or, when a socket there would be too long to bind, the short root
//! `bazhen_client::paths::holders_dir` gives beside it. Each is made this user's alone before a
//! holder binds in it.

use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};

use bazhen_holder_proto::body::TerminalId;
use bazhen_host_guard::holder::{holder_socket, holders_dir};

/// The root a home's holders bind under, as `StartHolderOptions::root` takes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HolderRoot(PathBuf);

/// A directory that can't hold holders' sockets: one this user doesn't own, or a link that could
/// send them elsewhere. Refused, never repaired.
#[derive(Debug, thiserror::Error)]
#[error("refusing {} for holder sockets: {why}", .dir.display())]
pub struct UnsafeHolderDir {
    pub dir: PathBuf,
    pub why: String,
    #[source]
    pub source: Option<std::io::Error>,
}

impl HolderRoot {
    /// The root for the daemon whose run directory is `run`, for the user `uid`: `run` itself,
    /// or the short root when a terminal's socket under `run` would be too long to bind.
    pub fn of(run: &Path, uid: u32) -> Self {
        let holders = bazhen_client::paths::holders_dir(run, uid);
        Self(
            holders
                .parent()
                .map_or_else(|| run.to_path_buf(), Path::to_path_buf),
        )
    }

    /// `root` itself, unchanged, however long a socket under it would be: for a caller whose
    /// holders were started under that root as given, as the chaos tests' stand-in daemon's were.
    /// The daemon's own root comes from `of`.
    pub fn at(root: PathBuf) -> Self {
        Self(root)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// The one directory the holders bind in.
    pub fn holders_dir(&self) -> PathBuf {
        holders_dir(&self.0)
    }

    /// The socket of the holder for `terminal_id`.
    pub fn socket(&self, terminal_id: &TerminalId) -> PathBuf {
        holder_socket(&self.0, terminal_id.as_str())
    }

    /// Makes the root and its holders directory, mode 0700, or tightens them to that, so only
    /// `uid` can reach a holder's socket. The short root sits in `/tmp`, where anyone could have
    /// made it first: one `uid` doesn't own is refused.
    ///
    /// # Errors
    ///
    /// When either can't be made, belongs to another user, or is a symlink.
    pub fn make_private(&self, uid: u32) -> Result<(), UnsafeHolderDir> {
        private_dir(&self.0, uid)?;
        private_dir(&self.holders_dir(), uid)
    }
}

fn private_dir(dir: &Path, uid: u32) -> Result<(), UnsafeHolderDir> {
    let refuse = |why: &str, source: Option<std::io::Error>| UnsafeHolderDir {
        dir: dir.to_path_buf(),
        why: why.to_owned(),
        source,
    };
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .map_err(|e| refuse("it cannot be created", Some(e)))?;
    let meta = std::fs::symlink_metadata(dir).map_err(|e| refuse("it cannot be read", Some(e)))?;
    if meta.file_type().is_symlink() {
        return Err(refuse("it is a symlink", None));
    }
    if !meta.is_dir() {
        return Err(refuse("it isn't a directory", None));
    }
    if meta.uid() != uid {
        return Err(refuse(&format!("it is owned by uid {}", meta.uid()), None));
    }
    if meta.mode() & 0o777 != 0o700 {
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| refuse("it cannot be made private", Some(e)))?;
    }
    Ok(())
}

/// Why a terminal's lock wasn't taken: a holder holds it, or there is no lock file a holder could
/// hold. Neither proves that no holder serves the terminal: a holder whose lock file was removed,
/// or replaced by a file that isn't one, holds the file it opened until it next looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Untaken {
    Held,
    Missing,
}

/// What `remove_dead` did with a terminal's socket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DeadSocket {
    /// It was a socket, and is gone.
    Removed,
    /// Nothing was at its path.
    Absent,
    /// Something other than a socket is at its path, and is left.
    NotASocket,
    /// It is left, as no holder was proven not to serve it.
    Kept(Untaken),
}

/// Takes the lock of the terminal whose socket is `socket` (`<id>.lock` beside it), if no holder
/// holds it. A holder holds it for its whole life and binds the socket only while it does, so
/// while it is taken no holder serves the socket and none can bind it. The file at the name is
/// opened only if it is a regular file, and taken only if the file opened is that one.
fn take_lock(socket: &Path) -> std::io::Result<Result<std::fs::File, Untaken>> {
    use rustix::fs::{FlockOperation, flock};
    let name = socket.with_extension("lock");
    let named = match std::fs::symlink_metadata(&name) {
        Ok(named) if named.file_type().is_file() => named,
        Ok(_) => return Ok(Err(Untaken::Missing)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Err(Untaken::Missing)),
        Err(e) => return Err(e),
    };
    let file = match std::fs::File::open(&name) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Err(Untaken::Missing)),
        Err(e) => return Err(e),
    };
    let opened = file.metadata()?;
    if (opened.dev(), opened.ino()) != (named.dev(), named.ino()) {
        return Ok(Err(Untaken::Missing));
    }
    match flock(&file, FlockOperation::NonBlockingLockExclusive) {
        Ok(()) => Ok(Ok(file)),
        Err(rustix::io::Errno::WOULDBLOCK) => Ok(Err(Untaken::Held)),
        Err(e) => Err(e.into()),
    }
}

/// `then`, run while the lock of the terminal whose socket is `socket` is taken, if no holder
/// holds it; let go of as `then` returns. A holder that starts while it is taken waits it out
/// (`bazhen_holder::socket`'s `LOCK_WAIT`), so `then` does no more than a stat or an unlink.
pub(crate) fn while_lock_free<T>(
    socket: &Path,
    then: impl FnOnce() -> T,
) -> std::io::Result<Result<T, Untaken>> {
    let lock = match take_lock(socket)? {
        Ok(lock) => lock,
        Err(untaken) => return Ok(Err(untaken)),
    };
    let done = then();
    drop(lock);
    Ok(Ok(done))
}

/// Removes a dead holder's socket at `socket`, only while its terminal's lock is taken, so that
/// no holder serves it and none can bind it meanwhile. Nothing else is done while the lock is
/// held, a moment a holder starting then waits out. The lock file itself is never removed: two
/// later holders could each lock a different file of its name.
pub(crate) fn remove_dead(socket: &Path) -> std::io::Result<DeadSocket> {
    match while_lock_free(socket, || unlink_socket(socket))? {
        Ok(removed) => removed,
        Err(untaken) => Ok(DeadSocket::Kept(untaken)),
    }
}

/// Unlinks `socket` if it is a socket.
fn unlink_socket(socket: &Path) -> std::io::Result<DeadSocket> {
    use std::os::unix::fs::FileTypeExt as _;
    match std::fs::symlink_metadata(socket) {
        Ok(found) if found.file_type().is_socket() => match std::fs::remove_file(socket) {
            Ok(()) => Ok(DeadSocket::Removed),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(DeadSocket::Absent),
            Err(e) => Err(e),
        },
        Ok(_) => Ok(DeadSocket::NotASocket),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(DeadSocket::Absent),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;
    use crate::test_support::{TempDir, me};

    /// A file at `name`, locked as a holder locks its terminal's, until it drops.
    fn held(name: &Path) -> std::fs::File {
        let file = std::fs::File::create(name).unwrap();
        rustix::fs::flock(&file, rustix::fs::FlockOperation::NonBlockingLockExclusive).unwrap();
        file
    }

    /// A socket file nothing listens at, as a killed holder leaves.
    fn dead_socket(path: &Path) {
        drop(std::os::unix::net::UnixListener::bind(path).unwrap());
    }

    /// A terminal's lock is free once no holder holds it; held, or with no lock file a holder
    /// could hold, it isn't, and it is free to take again after a look.
    #[test]
    fn finds_a_lock_free_only_while_no_holder_holds_it() {
        let dir = TempDir::new();
        let at = |n: u32| dir.path().join(format!("t{n}.sock"));
        drop(std::fs::File::create(at(1).with_extension("lock")).unwrap());
        let _held = held(&at(2).with_extension("lock"));
        let free = |n: u32| while_lock_free(&at(n), || ()).unwrap();
        let found: Vec<_> = (1..=3).map(free).collect();
        assert_eq!(found, [Ok(()), Err(Untaken::Held), Err(Untaken::Missing)]);
        assert_eq!(free(1), Ok(()));
        drop(held(&at(1).with_extension("lock")));
    }

    /// A dead holder's socket is removed only while its lock is free; one whose lock a holder
    /// holds, or that has no lock file, or a symlink there, is kept. The lock file stays, and is
    /// free again after.
    #[test]
    fn removes_a_dead_socket_only_while_its_lock_is_free() {
        let dir = TempDir::new();
        let at = |n: u32| dir.path().join(format!("t{n}.sock"));
        for n in 1..=5 {
            dead_socket(&at(n));
        }
        drop(std::fs::File::create(at(1).with_extension("lock")).unwrap());
        let _held = held(&at(2).with_extension("lock"));
        symlink(at(1).with_extension("lock"), at(4).with_extension("lock")).unwrap();
        std::fs::create_dir(at(5).with_extension("lock")).unwrap();
        let removed: Vec<DeadSocket> = (1..=5).map(|n| remove_dead(&at(n)).unwrap()).collect();
        assert_eq!(
            removed,
            [
                DeadSocket::Removed,
                DeadSocket::Kept(Untaken::Held),
                DeadSocket::Kept(Untaken::Missing),
                DeadSocket::Kept(Untaken::Missing),
                DeadSocket::Kept(Untaken::Missing),
            ]
        );
        let left: Vec<bool> = (1..=5).map(|n| at(n).exists()).collect();
        assert_eq!(left, [false, true, true, true, true]);
        assert!(at(1).with_extension("lock").is_file());
        assert_eq!(remove_dead(&at(1)).unwrap(), DeadSocket::Absent);
        std::fs::write(at(1), b"").unwrap();
        assert_eq!(remove_dead(&at(1)).unwrap(), DeadSocket::NotASocket);
        assert!(at(1).is_file());
    }

    fn mode(path: &Path) -> u32 {
        std::fs::metadata(path).unwrap().mode() & 0o777
    }

    #[test]
    fn binds_in_the_run_directory_when_a_socket_there_is_short_enough() {
        let root = HolderRoot::of(Path::new("/run/user/1000/bazhen"), 1000);
        let terminal = TerminalId::new("term_0123").unwrap();
        assert_eq!(
            (root.path(), root.socket(&terminal)),
            (
                Path::new("/run/user/1000/bazhen"),
                PathBuf::from("/run/user/1000/bazhen/holders/term_0123.sock")
            )
        );
    }

    #[test]
    fn binds_under_the_short_root_when_the_run_directory_is_too_long() {
        let run = format!("/home/someone/{}/run", "deep/".repeat(12));
        let root = HolderRoot::of(Path::new(&run), 1000);
        let short = bazhen_client::paths::holders_dir(Path::new(&run), 1000);
        assert!(
            root.path()
                .to_string_lossy()
                .starts_with("/tmp/bazhen-holders-1000-"),
            "{root:?}"
        );
        assert_eq!(root.holders_dir(), short);
    }

    #[test]
    fn names_a_socket_under_a_root_taken_as_given_however_long_it_is() {
        let run = format!("/home/someone/{}/run", "deep/".repeat(12));
        let root = HolderRoot::at(PathBuf::from(&run));
        let terminal = TerminalId::new("term_0123").unwrap();
        assert_eq!(
            (root.path(), root.socket(&terminal)),
            (
                Path::new(&run),
                PathBuf::from(format!("{run}/holders/term_0123.sock"))
            )
        );
    }

    #[test]
    fn makes_the_root_and_its_holders_directory_this_user_s_alone() {
        let dir = TempDir::new();
        let root = HolderRoot(dir.path().join("run"));
        std::fs::create_dir(root.path()).unwrap();
        std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
        root.make_private(me()).unwrap();
        assert_eq!(
            (mode(root.path()), mode(&root.holders_dir())),
            (0o700, 0o700)
        );
    }

    #[test]
    fn refuses_a_root_that_is_a_link_or_another_user_s() {
        let dir = TempDir::new();
        let elsewhere = dir.path().join("elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        let link = HolderRoot(dir.path().join("link"));
        symlink(&elsewhere, link.path()).unwrap();
        let linked = link.make_private(me()).unwrap_err();
        let foreign = HolderRoot(elsewhere.clone())
            .make_private(me() + 1)
            .unwrap_err();
        assert_eq!(
            (linked.why.as_str(), foreign.why),
            ("it is a symlink", format!("it is owned by uid {}", me()))
        );
        assert!(!elsewhere.join("holders").exists());
    }
}
