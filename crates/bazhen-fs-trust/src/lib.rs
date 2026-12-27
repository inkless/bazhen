//! Whether a file or directory is this user's alone to change: theirs, no symlink, and writable
//! by no one their trust doesn't reach. Whoever else can change what a daemon runs or serves
//! chooses what it runs or serves, so it asks this before it trusts a path. Both checks read and
//! never repair: a mode or an owner is the user's to change, not the daemon's.

use std::fmt;
use std::fs::{self, File, Metadata};
use std::io;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

/// Who besides the owner may write what is trusted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Writers {
    /// The owner alone.
    Owner,
    /// The owner and its group, for a place its group can already change by other means, as a
    /// checkout whose source the group may edit.
    Group,
    /// The owner, and the group `gid` where an entry is that group's: the user's private group,
    /// which [`Writers::of_user`] finds.
    Private(u32),
}

impl Writers {
    /// The writers a user's own files are trusted to: the owner, and its private group where the
    /// user has one. That is `gid` when the user's entry in `/etc/passwd` gives it as the user's
    /// group and `/etc/group` names it after the user, as a system that makes each user a group
    /// of their own does. Anywhere else, as macOS's `staff` every user shares, or a group the
    /// files don't list, it is the owner alone.
    pub fn of_user(uid: u32, gid: u32) -> Self {
        let read = |path| fs::read_to_string(path).unwrap_or_default();
        Self::in_databases(&read("/etc/passwd"), &read("/etc/group"), uid, gid)
    }

    fn in_databases(passwd: &str, group: &str, uid: u32, gid: u32) -> Self {
        let fields = |line: &str| line.split(':').map(str::to_owned).collect::<Vec<_>>();
        let id = |field: Option<&String>| field.and_then(|f| f.parse::<u32>().ok());
        let user = passwd
            .lines()
            .map(fields)
            .find(|f| id(f.get(2)) == Some(uid))
            .filter(|f| id(f.get(3)) == Some(gid))
            .and_then(|f| f.first().cloned());
        let named = group
            .lines()
            .map(fields)
            .find(|f| id(f.get(2)) == Some(gid))
            .and_then(|f| f.first().cloned());
        match (user, named) {
            (Some(user), Some(named)) if !user.is_empty() && user == named => Self::Private(gid),
            _ => Self::Owner,
        }
    }

    /// The mode bits that let someone outside these writers write an entry of group `gid`.
    const fn outside(self, gid: u32) -> u32 {
        match self {
            Self::Private(own) if own == gid => 0o002,
            Self::Owner | Self::Private(_) => 0o022,
            Self::Group => 0o002,
        }
    }
}

/// What makes an entry untrusted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Untrusted {
    /// It is a symlink, which another path could take the place of.
    Symlink,
    /// It belongs to this uid, not the user's.
    Owner(u32),
    /// Someone outside the writers trusted may write it.
    Writable,
}

impl fmt::Display for Untrusted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Symlink => f.write_str("it is a symlink"),
            Self::Owner(uid) => write!(f, "it belongs to uid {uid}"),
            Self::Writable => f.write_str("other users may write it"),
        }
    }
}

/// Why the entry `meta` describes, read without following a symlink, isn't `uid`'s alone to
/// change past `writers`, or `None` when it is.
pub fn untrusted(meta: &Metadata, uid: u32, writers: Writers) -> Option<Untrusted> {
    if meta.file_type().is_symlink() {
        Some(Untrusted::Symlink)
    } else if meta.uid() != uid {
        Some(Untrusted::Owner(meta.uid()))
    } else if meta.mode() & writers.outside(meta.gid()) != 0 {
        Some(Untrusted::Writable)
    } else {
        None
    }
}

/// A path that isn't trusted, and why.
#[derive(Debug, thiserror::Error)]
pub enum Refused {
    #[error("{} can't be read: {source}", path.display())]
    Unreadable {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("{} isn't a plain path inside {}", path.display(), root.display())]
    Outside { path: PathBuf, root: PathBuf },
    #[error("{}: {why}", path.display())]
    Untrusted { path: PathBuf, why: Untrusted },
}

impl Refused {
    /// The entry refused.
    pub fn path(&self) -> &Path {
        match self {
            Self::Unreadable { path, .. }
            | Self::Outside { path, .. }
            | Self::Untrusted { path, .. } => path,
        }
    }
}

/// Why `root`, or an entry from it down to `path`, isn't `uid`'s alone to change past
/// `writers`, naming the first from the top that isn't, or `None` when none is. Each is read as
/// it is, so a symlink anywhere on the way is refused, never followed out. What is above `root`
/// isn't read: it is where `root` was found, which the caller already trusts.
pub fn ancestry_refusal(path: &Path, root: &Path, uid: u32, writers: Writers) -> Option<Refused> {
    let outside = || Refused::Outside {
        path: path.to_path_buf(),
        root: root.to_path_buf(),
    };
    let Ok(below) = path.strip_prefix(root) else {
        return Some(outside());
    };
    let mut at = root.to_path_buf();
    let mut entries = vec![at.clone()];
    for part in below.components() {
        let Component::Normal(name) = part else {
            return Some(outside());
        };
        at.push(name);
        entries.push(at.clone());
    }
    entries
        .into_iter()
        .find_map(|path| match fs::symlink_metadata(&path) {
            Err(source) => Some(Refused::Unreadable { path, source }),
            Ok(meta) => untrusted(&meta, uid, writers).map(|why| Refused::Untrusted { path, why }),
        })
}

/// The file at `below`, plain names under the folder `root`, opened to read without blocking or
/// taking a terminal, where no entry on the way, the file included, is a symlink: a folder swapped
/// for one after its path was checked leads nowhere, never out of `root` nor through a link. It
/// isn't checked for trust here; check it by its handle. On Linux the kernel walks from a handle
/// on `root`, beneath it and on its mount alone (`openat2`). A kernel older than 5.6 has no
/// `openat2` and refuses every file, failing closed. On macOS `O_NOFOLLOW_ANY` refuses a symlink
/// anywhere in the path, so `root` is taken by its canonical path.
///
/// # Errors
///
/// `InvalidInput` for a `below` that is empty or holds anything but plain names; otherwise the
/// open's own error, as `ELOOP` for a link on the way, `ENOENT` for nothing there, `EXDEV` for a
/// mount crossed, or `ENOSYS` for a kernel without `openat2`.
pub fn open_beneath(root: &Path, below: &Path) -> io::Result<File> {
    plain(below)?;
    opened(root, below)
}

/// The folder at `below`, plain names under the folder `root`, each part made if it isn't there and
/// opened as `open_beneath` opens: no part is a symlink, also one swapped for a link meanwhile, and
/// nothing is made outside `root`.
///
/// # Errors
///
/// `InvalidInput` for a `below` that is empty or holds anything but plain names, `ELOOP` for a part
/// that is a link, `ENOTDIR` for one that is a file; otherwise the error of making or opening it.
pub fn folder_beneath(root: &Path, below: &Path) -> io::Result<File> {
    use rustix::io::Errno;
    plain(below)?;
    let (mut at, mut path) = (File::open(root)?, PathBuf::new());
    for part in below {
        match rustix::fs::mkdirat(&at, part, rustix::fs::Mode::from_raw_mode(0o777)) {
            Ok(()) | Err(Errno::EXIST) => {}
            Err(err) => return Err(err.into()),
        }
        path.push(part);
        at = opened(root, &path)?;
        if !at.metadata()?.is_dir() {
            return Err(Errno::NOTDIR.into());
        }
    }
    Ok(at)
}

/// A new file to write at `below`, plain names under the folder `root`, with the permissions `mode`
/// less the umask's: reached as `open_beneath` reaches one, so nothing is made through a link.
///
/// # Errors
///
/// As `open_beneath`'s, and `AlreadyExists` for anything there, a link too.
pub fn create_beneath(root: &Path, below: &Path, mode: u32) -> io::Result<File> {
    plain(below)?;
    created(root, below, mode)
}

/// Puts `bytes` in the file at `below`, plain names under the folder `root`, in place of what is
/// there, with `modified` as its time: whole or not at all. Its folder is made as `folder_beneath`
/// makes one, and a link in the file's place is replaced, never followed. The file is its owner's
/// alone.
///
/// # Errors
///
/// As `folder_beneath`'s, and `InvalidInput` for a file in no folder below `root`; otherwise the
/// write's own error, with what was there left as it was.
pub fn put_beneath(
    root: &Path,
    below: &Path,
    bytes: &[u8],
    modified: SystemTime,
) -> io::Result<()> {
    use std::io::Write as _;

    use rustix::fs::{AtFlags, renameat, unlinkat};
    plain(below)?;
    let (Some(beside), Some(name)) = (below.parent(), below.file_name()) else {
        return Err(io::ErrorKind::InvalidInput.into());
    };
    let folder = folder_beneath(root, beside)?;
    let mut partial = std::ffi::OsString::from(".");
    partial.push(name);
    partial.push(".tmp");
    // One left by a write that was cut short, which nothing else makes.
    let _ = unlinkat(&folder, &partial, AtFlags::empty());
    let mut file = created(root, &beside.join(&partial), 0o600)?;
    let written = file
        .write_all(bytes)
        .and_then(|()| file.set_modified(modified))
        .and_then(|()| file.sync_all())
        .and_then(|()| Ok(renameat(&folder, &partial, &folder, name)?));
    if written.is_err() {
        let _ = unlinkat(&folder, &partial, AtFlags::empty());
    }
    written
}

/// Renames the folder at `from` to `to`, each plain names under the folder `root` and in a folder
/// that is there, reached as `open_beneath` reaches one: no link is followed, and nothing at `to` is
/// replaced.
///
/// # Errors
///
/// As `open_beneath`'s, `ENOTDIR` for a file at `from`, `AlreadyExists` for anything at `to`, a link
/// too, and `InvalidInput` for a path in no folder below `root`; otherwise the rename's own error, as
/// for a disk that can't rename without replacing. Nothing is renamed then.
pub fn rename_beneath(root: &Path, from: &Path, to: &Path) -> io::Result<()> {
    use rustix::fs::{RenameFlags, renameat_with};
    plain(from)?;
    plain(to)?;
    let (Some(from_in), Some(from_name), Some(to_in), Some(to_name)) =
        (from.parent(), from.file_name(), to.parent(), to.file_name())
    else {
        return Err(io::ErrorKind::InvalidInput.into());
    };
    if !opened(root, from)?.metadata()?.is_dir() {
        return Err(rustix::io::Errno::NOTDIR.into());
    }
    let (from_in, to_in) = (open_beneath(root, from_in)?, open_beneath(root, to_in)?);
    renameat_with(&from_in, from_name, &to_in, to_name, RenameFlags::NOREPLACE)?;
    Ok(())
}

/// Refuses a `below` that is empty or holds anything but plain names.
fn plain(below: &Path) -> io::Result<()> {
    let mut parts = below.components().peekable();
    if parts.peek().is_none() || !parts.all(|part| matches!(part, Component::Normal(_))) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(())
}

/// Whether this system can open by `open_beneath` at all, or why not: a Linux kernel without
/// `openat2` (before 5.6) or one that forbids it, as a seccomp filter may, or a macOS before 11,
/// whose kernel has no `O_NOFOLLOW_ANY` and may ignore the flag. Ask it once, at start, and serve
/// nothing by `open_beneath` where it fails.
///
/// # Errors
///
/// `openat2`'s own error on Linux; `Unsupported` on a macOS before 11.
pub fn beneath_supported() -> io::Result<()> {
    supported()
}

/// Whether the Darwin kernel of `release` (`uname -r`, as `20.6.0`) is macOS 11's or later, so
/// it knows `O_NOFOLLOW_ANY`. An unreadable release is taken for an older one.
#[must_use]
pub fn darwin_knows_nofollow_any(release: &str) -> bool {
    release
        .split('.')
        .next()
        .and_then(|major| major.parse::<u32>().ok())
        .is_some_and(|major| major >= 20)
}

#[cfg(target_os = "linux")]
fn supported() -> io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt as _;

    use rustix::fs::{Mode, OFlags, ResolveFlags};
    // From a handle on `/`, not the working directory, which may be gone or unreadable.
    let top = File::options()
        .read(true)
        .custom_flags(OFlags::DIRECTORY.bits().cast_signed())
        .open("/")?;
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
    rustix::fs::openat2(&top, ".", flags, Mode::empty(), ResolveFlags::BENEATH)?;
    Ok(())
}

#[cfg(target_os = "macos")]
fn supported() -> io::Result<()> {
    let release = rustix::system::uname();
    if darwin_knows_nofollow_any(&release.release().to_string_lossy()) {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "macOS before 11 has no O_NOFOLLOW_ANY",
        ))
    }
}

#[cfg(target_os = "linux")]
fn opened(root: &Path, below: &Path) -> io::Result<File> {
    use rustix::fs::{Mode, OFlags};
    let flags = OFlags::RDONLY | OFlags::NONBLOCK | OFlags::NOCTTY;
    beneath(root, below, flags, Mode::empty())
}

/// A new file at `below` with the permissions `mode`, less the umask's, reached as `opened` reaches one.
#[cfg(target_os = "linux")]
fn created(root: &Path, below: &Path, mode: u32) -> io::Result<File> {
    use rustix::fs::{Mode, OFlags};
    let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL;
    beneath(root, below, flags, Mode::from_raw_mode(mode))
}

#[cfg(target_os = "linux")]
fn beneath(
    root: &Path,
    below: &Path,
    flags: rustix::fs::OFlags,
    mode: rustix::fs::Mode,
) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt as _;

    use rustix::fs::{OFlags, ResolveFlags};
    let dir = File::options()
        .read(true)
        .custom_flags(OFlags::DIRECTORY.bits().cast_signed())
        .open(root)?;
    let flags = flags | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let resolve = ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_XDEV;
    Ok(File::from(rustix::fs::openat2(
        &dir, below, flags, mode, resolve,
    )?))
}

#[cfg(target_os = "macos")]
fn opened(root: &Path, below: &Path) -> io::Result<File> {
    use rustix::fs::OFlags;
    beneath(
        root,
        below,
        File::options().read(true),
        OFlags::NONBLOCK | OFlags::NOCTTY,
    )
}

/// A new file at `below` with the permissions `mode`, less the umask's, reached as `opened` reaches one.
#[cfg(target_os = "macos")]
fn created(root: &Path, below: &Path, mode: u32) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt as _;
    let mut options = File::options();
    options.write(true).create_new(true).mode(mode);
    beneath(root, below, &mut options, rustix::fs::OFlags::empty())
}

#[cfg(target_os = "macos")]
fn beneath(
    root: &Path,
    below: &Path,
    options: &mut fs::OpenOptions,
    flags: rustix::fs::OFlags,
) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt as _;
    // An older kernel may ignore the flag and follow a link: refused, whatever start decided.
    static SUPPORTED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if !*SUPPORTED.get_or_init(|| supported().is_ok()) {
        return Err(io::ErrorKind::Unsupported.into());
    }
    // O_NOFOLLOW_ANY refuses a link at the file too; beside O_NOFOLLOW, macOS answers EINVAL.
    let flags = flags | rustix::fs::OFlags::NOFOLLOW_ANY;
    options
        .custom_flags(flags.bits().cast_signed())
        .open(fs::canonicalize(root)?.join(below))
}

#[cfg(test)]
mod tests {
    use std::fs::Permissions;
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;

    /// A directory of its own under the temp dir, removed once the test is done.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!("bz-fs-trust-{}-{n}", std::process::id()));
            fs::create_dir(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// This process's uid: the owner of what it makes.
    fn me() -> u32 {
        fs::metadata(&TempDir::new().0).unwrap().uid()
    }

    fn mode(path: &Path, mode: u32) {
        fs::set_permissions(path, Permissions::from_mode(mode)).unwrap();
    }

    /// `root/a/b/c`, each directory with `modes` in turn, `root`'s first.
    fn chain(dir: &TempDir, modes: [u32; 4]) -> (PathBuf, PathBuf) {
        let root = dir.0.join("root");
        let path = root.join("a/b/c");
        fs::create_dir_all(&path).unwrap();
        for (entry, m) in [&root, &root.join("a"), &root.join("a/b"), &path]
            .into_iter()
            .zip(modes)
        {
            mode(entry, m);
        }
        (root, path)
    }

    fn refused(refusal: Option<Refused>) -> Option<(PathBuf, String)> {
        refusal.map(|r| (r.path().to_path_buf(), r.to_string()))
    }

    #[test]
    fn trusts_a_chain_no_one_else_may_write_and_one_only_its_group_may_where_the_group_is_trusted()
    {
        let dir = TempDir::new();
        let (root, path) = chain(&dir, [0o755, 0o750, 0o700, 0o755]);
        let other = TempDir::new();
        let (shared_root, shared) = chain(&other, [0o775, 0o775, 0o770, 0o775]);
        assert_eq!(
            [
                refused(ancestry_refusal(&path, &root, me(), Writers::Owner)),
                refused(ancestry_refusal(
                    &shared,
                    &shared_root,
                    me(),
                    Writers::Group
                )),
            ],
            [None, None]
        );
    }

    #[test]
    fn refuses_the_first_directory_on_the_way_down_that_someone_outside_the_writers_may_write() {
        let dir = TempDir::new();
        let (root, path) = chain(&dir, [0o755, 0o775, 0o757, 0o755]);
        assert_eq!(
            [Writers::Owner, Writers::Group].map(|w| refused(ancestry_refusal(
                &path,
                &root,
                me(),
                w
            ))),
            [
                Some((
                    root.join("a"),
                    format!("{}: other users may write it", root.join("a").display())
                )),
                Some((
                    root.join("a/b"),
                    format!("{}: other users may write it", root.join("a/b").display())
                )),
            ]
        );
    }

    #[test]
    fn refuses_a_chain_another_uid_owns_starting_at_its_root() {
        let dir = TempDir::new();
        let (root, path) = chain(&dir, [0o755; 4]);
        let other = me() + 1;
        assert_eq!(
            refused(ancestry_refusal(&path, &root, other, Writers::Group)),
            Some((
                root.clone(),
                format!("{}: it belongs to uid {}", root.display(), me())
            ))
        );
    }

    #[test]
    fn refuses_a_symlink_on_the_way_rather_than_following_it_out() {
        let dir = TempDir::new();
        let (root, _) = chain(&dir, [0o755; 4]);
        let elsewhere = TempDir::new();
        mode(&elsewhere.0, 0o755);
        std::os::unix::fs::symlink(&elsewhere.0, root.join("a/out")).unwrap();
        let path = root.join("a/out");
        assert_eq!(
            refused(ancestry_refusal(&path, &root, me(), Writers::Group)),
            Some((path.clone(), format!("{}: it is a symlink", path.display())))
        );
    }

    #[test]
    fn refuses_a_path_outside_its_root_or_one_that_climbs_and_one_that_isnt_there() {
        let dir = TempDir::new();
        let (root, path) = chain(&dir, [0o755; 4]);
        let found = [
            ancestry_refusal(&dir.0, &root, me(), Writers::Group),
            ancestry_refusal(&root.join("a/../a/b"), &root, me(), Writers::Group),
            ancestry_refusal(&path.join("gone"), &root, me(), Writers::Group),
        ];
        assert!(
            matches!(
                found,
                [
                    Some(Refused::Outside { .. }),
                    Some(Refused::Outside { .. }),
                    Some(Refused::Unreadable { .. }),
                ]
            ),
            "{found:?}"
        );
    }

    #[test]
    fn calls_a_file_untrusted_for_a_group_write_only_where_the_group_isnt_trusted() {
        let dir = TempDir::new();
        let file = dir.0.join("f");
        fs::write(&file, "x").unwrap();
        mode(&file, 0o664);
        let meta = fs::symlink_metadata(&file).unwrap();
        assert_eq!(
            [
                untrusted(&meta, me(), Writers::Owner),
                untrusted(&meta, me(), Writers::Group),
            ],
            [Some(Untrusted::Writable), None]
        );
    }

    #[test]
    fn trusts_a_group_write_under_a_private_group_only_where_the_entry_is_that_group_s() {
        let dir = TempDir::new();
        let file = dir.0.join("f");
        fs::write(&file, "x").unwrap();
        mode(&file, 0o664);
        let meta = fs::symlink_metadata(&file).unwrap();
        let theirs = meta.gid();
        assert_eq!(
            [
                untrusted(&meta, me(), Writers::Private(theirs)),
                untrusted(&meta, me(), Writers::Private(theirs.wrapping_add(1))),
            ],
            [None, Some(Untrusted::Writable)]
        );
        mode(&file, 0o666);
        let meta = fs::symlink_metadata(&file).unwrap();
        assert_eq!(
            untrusted(&meta, me(), Writers::Private(theirs)),
            Some(Untrusted::Writable)
        );
    }

    const PASSWD: &str = "root:x:0:0:root:/root:/bin/bash\n\
                          ann:x:1000:1000:Ann,,,:/home/ann:/bin/fish\n\
                          bob:x:1001:20::/Users/bob:/bin/zsh\n";

    #[test]
    fn finds_a_user_s_private_group_where_it_is_named_after_them_whoever_else_is_in_it() {
        let group = "root:x:0:\nann:x:1000:sync\nstaff:x:20:bob,ann\n";
        assert_eq!(
            Writers::in_databases(PASSWD, group, 1000, 1000),
            Writers::Private(1000)
        );
    }

    #[test]
    fn trusts_the_owner_alone_where_the_user_s_group_is_shared_or_not_theirs_or_not_listed() {
        let group = "root:x:0:\nann:x:1000:\nstaff:x:20:bob,ann\nbob:x:1001:\n";
        assert_eq!(
            [
                // Bob's group is everyone's `staff`, though a group named after him exists.
                Writers::in_databases(PASSWD, group, 1001, 20),
                // The process runs under another group than Ann's own, as after `newgrp`.
                Writers::in_databases(PASSWD, group, 1000, 20),
                // No entry for the user, as where only NSS knows them.
                Writers::in_databases(PASSWD, group, 1002, 1002),
                // Ann's group isn't listed.
                Writers::in_databases(PASSWD, "staff:x:20:\n", 1000, 1000),
                // A group of Ann's gid named otherwise.
                Writers::in_databases(PASSWD, "dev:x:1000:\n", 1000, 1000),
            ],
            [Writers::Owner; 5]
        );
    }

    /// `root` with `notes/plan.md` in it, beside a folder outside it holding a secret, and in it a
    /// link to each of a folder inside, a folder outside and a file inside; its folders the user's
    /// alone to write.
    fn linked_tree(dir: &TempDir) -> PathBuf {
        let root = dir.0.join("root");
        fs::create_dir_all(root.join("notes")).unwrap();
        fs::create_dir_all(dir.0.join("outside")).unwrap();
        fs::write(root.join("notes/plan.md"), "PLAN").unwrap();
        fs::write(dir.0.join("outside/plan.md"), "SECRET").unwrap();
        std::os::unix::fs::symlink(root.join("notes"), root.join("linked")).unwrap();
        std::os::unix::fs::symlink(dir.0.join("outside"), root.join("out")).unwrap();
        std::os::unix::fs::symlink(root.join("notes/plan.md"), root.join("plan.md")).unwrap();
        for folder in [&root, &root.join("notes")] {
            mode(folder, 0o755);
        }
        root
    }

    fn read_beneath(root: &Path, below: &str) -> Option<String> {
        let mut text = String::new();
        io::Read::read_to_string(&mut open_beneath(root, Path::new(below)).ok()?, &mut text)
            .ok()?;
        Some(text)
    }

    #[test]
    fn opens_a_file_below_the_root_through_its_folders_but_none_through_a_link_or_out_of_it() {
        let dir = TempDir::new();
        let root = linked_tree(&dir);
        assert_eq!(
            [
                "notes/plan.md",
                "linked/plan.md",
                "out/plan.md",
                "plan.md",
                "../outside/plan.md",
                "notes/../notes/plan.md",
                "/notes/plan.md",
                "",
            ]
            .map(|below| read_beneath(&root, below)),
            [
                Some("PLAN".to_owned()),
                None,
                None,
                None,
                None,
                None,
                None,
                None
            ]
        );
    }

    #[test]
    fn knows_o_nofollow_any_from_macos_11_s_darwin_20_on_and_takes_an_unreadable_release_for_older()
    {
        assert_eq!(
            [
                "20.0.0", "24.6.0", "100.1", "19.6.0", "10.8.0", "", "x.1", "-20.0"
            ]
            .map(darwin_knows_nofollow_any),
            [true, true, true, false, false, false, false, false]
        );
    }

    #[test]
    fn can_open_beneath_a_folder_on_the_system_the_tests_run_on() {
        assert_eq!(beneath_supported().map_err(|err| err.to_string()), Ok(()));
    }

    #[test]
    fn opens_nothing_through_a_folder_swapped_for_a_link_after_its_path_was_checked() {
        let dir = TempDir::new();
        let root = linked_tree(&dir);
        let checked = ancestry_refusal(&root.join("notes"), &root, me(), Writers::Owner).is_none();
        fs::rename(root.join("notes"), root.join("moved")).unwrap();
        std::os::unix::fs::symlink(dir.0.join("outside"), root.join("notes")).unwrap();
        assert_eq!(
            (
                checked,
                read_beneath(&root, "notes/plan.md"),
                read_beneath(&root, "moved/plan.md"),
            ),
            (true, None, Some("PLAN".to_owned()))
        );
    }

    #[test]
    fn opens_a_file_its_children_dont_inherit_and_a_fifo_without_waiting_on_a_writer() {
        let dir = TempDir::new();
        let root = linked_tree(&dir);
        let made = std::process::Command::new("mkfifo")
            .arg(root.join("pipe"))
            .status()
            .unwrap();
        assert!(made.success(), "mkfifo: {made}");
        let file = open_beneath(&root, Path::new("notes/plan.md")).unwrap();
        let fifo = open_beneath(&root, Path::new("pipe")).unwrap();
        assert_eq!(
            [&file, &fifo].map(|f| rustix::io::fcntl_getfd(f)
                .unwrap()
                .contains(rustix::io::FdFlags::CLOEXEC)),
            [true, true]
        );
    }

    #[test]
    fn makes_a_file_only_where_nothing_is_and_no_link_is_on_the_way() {
        let (dir, away) = (TempDir::new(), TempDir::new());
        fs::create_dir(dir.0.join("in")).unwrap();
        fs::write(dir.0.join("in/there"), "theirs").unwrap();
        std::os::unix::fs::symlink(&away.0, dir.0.join("link")).unwrap();
        std::os::unix::fs::symlink(away.0.join("file"), dir.0.join("in/link")).unwrap();
        let made = |below: &str| create_beneath(&dir.0, Path::new(below), 0o700);
        let bits = made("in/new").unwrap().metadata().unwrap().mode();
        let kinds = ["in/there", "in/link", "../out", ""].map(|at| made(at).unwrap_err().kind());
        assert_eq!(bits & 0o777, 0o700);
        assert_eq!(
            kinds,
            [
                io::ErrorKind::AlreadyExists,
                io::ErrorKind::AlreadyExists,
                io::ErrorKind::InvalidInput,
                io::ErrorKind::InvalidInput
            ]
        );
        assert!(made("link/file").is_err());
        assert_eq!(fs::read(dir.0.join("in/there")).unwrap(), b"theirs");
        assert_eq!(fs::read_dir(&away.0).unwrap().count(), 0);
    }

    #[test]
    fn makes_each_missing_part_of_a_folder_and_opens_it() {
        let dir = TempDir::new();
        fs::create_dir(dir.0.join("a")).unwrap();
        for _ in 0..2 {
            let made = folder_beneath(&dir.0, Path::new("a/b/c")).unwrap();
            let there = fs::metadata(dir.0.join("a/b/c")).unwrap();
            assert_eq!(made.metadata().unwrap().ino(), there.ino());
        }
    }

    #[test]
    fn renames_a_folder_with_all_in_it_only_where_nothing_is_and_no_link_is_on_the_way() {
        let (dir, away) = (TempDir::new(), TempDir::new());
        for folder in ["from/mine", "to/there"] {
            fs::create_dir_all(dir.0.join(folder)).unwrap();
        }
        fs::write(dir.0.join("from/mine/plan.md"), "PLAN").unwrap();
        fs::write(dir.0.join("from/file"), "x").unwrap();
        fs::create_dir(away.0.join("theirs")).unwrap();
        std::os::unix::fs::symlink(&away.0, dir.0.join("link")).unwrap();
        std::os::unix::fs::symlink(away.0.join("gone"), dir.0.join("to/dangling")).unwrap();
        std::os::unix::fs::symlink(away.0.join("theirs"), dir.0.join("from/led")).unwrap();
        let rename = |from: &str, to: &str| rename_beneath(&dir.0, Path::new(from), Path::new(to));
        let kinds = [
            ("from/mine", "to/there"),
            ("from/mine", "to/dangling"),
            ("from/file", "to/new"),
            ("from/mine", "to/../out"),
            ("../in", "to/new"),
            ("from/none", "to/new"),
        ]
        .map(|(from, to)| rename(from, to).unwrap_err().kind());
        assert_eq!(
            kinds,
            [
                io::ErrorKind::AlreadyExists,
                io::ErrorKind::AlreadyExists,
                io::ErrorKind::NotADirectory,
                io::ErrorKind::InvalidInput,
                io::ErrorKind::InvalidInput,
                io::ErrorKind::NotFound,
            ]
        );
        for (from, to) in [
            ("from/mine", "link/new"),
            ("link/theirs", "to/new"),
            ("from/led", "to/new"),
        ] {
            assert!(rename(from, to).is_err(), "{from} to {to}");
        }
        assert_eq!(fs::read_dir(&away.0).unwrap().count(), 1);
        rename("from/mine", "to/new").unwrap();
        assert_eq!(fs::read(dir.0.join("to/new/plan.md")).unwrap(), b"PLAN");
        assert!(!dir.0.join("from/mine").exists());
    }

    #[test]
    fn makes_nothing_through_a_link_at_any_part_and_tells_one_from_a_file() {
        let (dir, beyond) = (TempDir::new(), TempDir::new());
        fs::create_dir(dir.0.join("a")).unwrap();
        fs::create_dir(beyond.0.join("there")).unwrap();
        for link in ["first", "a/middle", "a/last"] {
            std::os::unix::fs::symlink(&beyond.0, dir.0.join(link)).unwrap();
        }
        fs::write(dir.0.join("a/file"), "").unwrap();
        let refused = |below: &str| folder_beneath(&dir.0, Path::new(below)).unwrap_err();
        let link = rustix::io::Errno::LOOP.raw_os_error();
        for below in ["first/b", "a/middle/there/b", "a/middle/b", "a/last"] {
            assert_eq!(refused(below).raw_os_error(), Some(link), "{below}");
        }
        assert_eq!(refused("a/file/b").kind(), io::ErrorKind::NotADirectory);
        for below in ["", "../b", "/b", "a/../../b"] {
            assert_eq!(
                refused(below).kind(),
                io::ErrorKind::InvalidInput,
                "{below}"
            );
        }
        assert_eq!(fs::read_dir(&beyond.0).unwrap().count(), 1);
    }

    #[test]
    fn puts_a_file_in_place_of_a_link_leaving_what_it_led_to_with_the_time_given() {
        let (dir, beyond) = (TempDir::new(), TempDir::new());
        let theirs = beyond.0.join("theirs");
        fs::write(&theirs, "theirs").unwrap();
        let folder = dir.0.join("in");
        fs::create_dir(&folder).unwrap();
        for name in ["a", ".a.tmp"] {
            std::os::unix::fs::symlink(&theirs, folder.join(name)).unwrap();
        }
        let time = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
        put_beneath(&dir.0, Path::new("in/a"), b"ours", time).unwrap();
        let put = fs::symlink_metadata(folder.join("a")).unwrap();
        assert!(put.is_file());
        assert_eq!((put.modified().unwrap(), put.mode() & 0o777), (time, 0o600));
        let read = |path: &Path| fs::read_to_string(path).unwrap();
        assert_eq!([read(&folder.join("a")), read(&theirs)], ["ours", "theirs"]);
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        for name in ["", "a", "in/..", "/in/a"] {
            let refused = put_beneath(&dir.0, Path::new(name), b"", time).unwrap_err();
            assert_eq!(refused.kind(), io::ErrorKind::InvalidInput, "{name}");
        }
    }
}
