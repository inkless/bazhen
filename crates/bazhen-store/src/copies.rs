//! The copies of the database made before migrations change it: complete, private, beside it, and
//! the last few kept, so a build from before the migrations has a database it can open.

mod carried;

use std::collections::BTreeSet;
use std::fs::{File, OpenOptions, Permissions};
use std::io::{ErrorKind, Read as _};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, ErrorCode, OpenFlags, ffi};
use rustix::fs::{CWD, RenameFlags, renameat_with};
use rustix::io::Errno;

use crate::{MIGRATIONS, OpenError, Segment};

pub use carried::{CARRIED, Carry, NotCarried, Opened, Since, carry, since, try_carry};

/// How many copies an upgrade leaves.
const KEPT: usize = 3;

/// How long a database that is read for a moment is waited for before a copy takes its place.
const IN_USE_WAIT: Duration = Duration::from_secs(1);

/// `YYYYMMDDTHHMMSSmmmZ`, its digits as `0`: when a copy was made, in UTC, so names sort by it.
const STAMP: &str = "00000000T000000000Z";

/// Where one database's copies are.
struct Copies<'a> {
    folder: &'a Path,
    stem: &'a str,
}

impl<'a> Copies<'a> {
    fn of(database: &'a Path) -> Result<Self, String> {
        let folder = database.parent().filter(|p| !p.as_os_str().is_empty());
        let stem = database.file_stem().and_then(|stem| stem.to_str());
        match stem {
            Some(stem) => Ok(Self {
                folder: folder.unwrap_or_else(|| Path::new(".")),
                stem,
            }),
            None => Err("its name isn't UTF-8".to_owned()),
        }
    }

    /// The name doesn't begin with the database's, so moving `bazhen.db*` aside leaves the copies.
    fn at(&self, stamp: &str) -> PathBuf {
        self.folder
            .join(format!("{}-before-upgrade-{stamp}.db", self.stem))
    }

    /// Where a newer build's database goes as a copy takes its place. Nothing here removes it.
    fn set_aside(&self) -> PathBuf {
        let stamp = stamp();
        self.folder
            .join(format!("{}-set-aside-{stamp}.db", self.stem))
    }

    fn partial(&self) -> PathBuf {
        self.folder
            .join(format!("{}-before-upgrade.partial", self.stem))
    }

    /// The complete copies, newest first: each a regular file of this user's, named as [`make`]
    /// names one.
    fn made(&self) -> std::io::Result<Vec<PathBuf>> {
        let mut found = Vec::new();
        for entry in std::fs::read_dir(self.folder)? {
            let entry = entry?;
            let named = entry.file_name().to_str().is_some_and(|name| {
                name.strip_prefix(self.stem)
                    .and_then(|rest| rest.strip_prefix("-before-upgrade-"))
                    .and_then(|rest| rest.strip_suffix(".db"))
                    .is_some_and(is_stamp)
            });
            if named && ours(&entry.path())? {
                found.push(entry.path());
            }
        }
        found.sort_unstable();
        found.reverse();
        Ok(found)
    }
}

/// The time now, as [`STAMP`] has it.
fn stamp() -> String {
    crate::now().replace(['-', ':', '.'], "")
}

fn is_stamp(text: &str) -> bool {
    text.len() == STAMP.len()
        && text.bytes().zip(STAMP.bytes()).all(|(got, want)| {
            if want == b'0' {
                got.is_ascii_digit()
            } else {
                got == want
            }
        })
}

/// Whether `path` itself, no link followed, is a regular file of this user's.
fn ours(path: &Path) -> std::io::Result<bool> {
    let meta = std::fs::symlink_metadata(path)?;
    Ok(meta.is_file() && meta.uid() == rustix::process::getuid().as_raw())
}

/// Copies the database `db` has open at `path`: one consistent snapshot,
/// what its write-ahead log holds included, flushed to disk before it has a copy's name. It takes
/// the place of older copies of the same host's database that had run the same migrations, so
/// starts that fail over and over leave one. Another host's stays: a person going back may have
/// started a build on an empty folder first, and its database must not cost them their own.
///
/// # Errors
///
/// [`OpenError::NotCopied`]; no partial copy is left then, unless it can't be removed.
pub(crate) fn make(db: &Connection, path: &Path) -> Result<PathBuf, OpenError> {
    let failed = |reason: String| OpenError::NotCopied {
        path: path.to_owned(),
        reason,
    };
    let copies = Copies::of(path).map_err(failed)?;
    let older = copies.made().map_err(|err| failed(err.to_string()))?;
    let copy = copies.at(&stamp());
    let bytes = std::fs::metadata(path).map_or(0, |meta| meta.len());
    tracing::info!(
        "bazhen: copying the database ({bytes} bytes) to {} before upgrading it",
        copy.display()
    );
    let partial = copies.partial();
    write(db, &partial, &copy, copies.folder)
        .map_err(|reason| failed(format!("{}: {reason}", copy.display())))?;
    // Read from the copy, not the database, which another process may have changed since.
    let holds = held_by(&copy)
        .map_err(|err| failed(format!("{} can't be read back: {err}", copy.display())))?;
    tracing::info!("bazhen: copied the database");
    for old in older {
        if held_by(&old).is_ok_and(|held| held == holds) {
            remove(&old);
        }
    }
    Ok(copy)
}

/// Removes the partial copy a start killed midway left of the database at `path`: it can be as
/// big, and holds what the database does. Its journal goes too. Anything else at its name is left, and [`make`] refuses.
pub(crate) fn clear_partial(path: &Path) {
    let Ok(copies) = Copies::of(path) else {
        return;
    };
    let partial = copies.partial();
    // SQLite's journal of it, which it would otherwise play back into the next partial copy.
    let journal = partial.with_extension("partial-journal");
    for left in [partial, journal] {
        if ours(&left).unwrap_or(false) {
            remove(&left);
        }
    }
}

fn write(db: &Connection, partial: &Path, copy: &Path, folder: &Path) -> Result<(), String> {
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(partial)
        .map_err(|err| format!("{}: {err}", partial.display()))?;
    let written = fill(db, &file, partial).and_then(|()| {
        if std::fs::symlink_metadata(copy).is_ok() {
            return Err(std::io::Error::from(ErrorKind::AlreadyExists).to_string());
        }
        std::fs::rename(partial, copy).map_err(|err| err.to_string())
    });
    if written.is_err() {
        // The reason it wasn't written says more than why its remains couldn't be removed.
        let _ = std::fs::remove_file(partial);
    }
    written?;
    // The copy stands either way, and some filesystems can't sync a directory.
    if let Err(err) = File::open(folder).and_then(|folder| folder.sync_all()) {
        tracing::warn!(
            "bazhen: {} can't be flushed to disk, so a power cut soon may lose the copy: {err}",
            folder.display()
        );
    }
    Ok(())
}

fn fill(db: &Connection, file: &File, partial: &Path) -> Result<(), String> {
    // The umask may have taken bits the owner needs.
    file.set_permissions(Permissions::from_mode(0o600))
        .map_err(|err| err.to_string())?;
    let into = partial.to_str().ok_or("its path isn't UTF-8")?;
    db.execute("VACUUM INTO ?1", [into])
        .map_err(|err| err.to_string())?;
    // SQLite doesn't flush what VACUUM INTO writes.
    file.sync_all().map_err(|err| err.to_string())
}

/// Removes all copies of the database `db` has open at `path` but `made`, just made, and the
/// newest others. A clock set back can date `made` before them. Another host's, and one that
/// can't be read, are neither counted nor removed. One that can't be removed is only said: the
/// database is upgraded either way.
pub(crate) fn keep_newest(db: &Connection, path: &Path, made: &Path) {
    let Ok(host) = crate::host_of(db) else {
        return;
    };
    match Copies::of(path).map(|copies| copies.made()) {
        Ok(Ok(all)) => all
            .iter()
            .filter(|copy| *copy != made && held_by(copy).is_ok_and(|(by, _)| by == host))
            .skip(KEPT - 1)
            .for_each(|old| remove(old)),
        Ok(Err(err)) => {
            tracing::warn!("bazhen: old copies of the database can't be listed: {err}");
        }
        Err(reason) => {
            tracing::warn!("bazhen: old copies of the database can't be listed: {reason}");
        }
    }
}

fn remove(old: &Path) {
    if let Err(err) = std::fs::remove_file(old) {
        tracing::warn!(
            "bazhen: an old copy of the database, {}, can't be removed: {err}",
            old.display()
        );
    }
}

/// The host id the database at `path` holds and the migrations it has run, read without writing.
fn held_by(path: &Path) -> Result<(Option<String>, BTreeSet<String>), OpenError> {
    let db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    Ok((crate::host_of(&db)?, crate::ran(&db)?))
}

/// What a start of this build would make of a database.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fit {
    /// There is none, or an empty one: it would make it.
    New,
    Opens,
    /// It would copy it, then run migrations on it.
    Changes,
    /// A newer build changed it, so it would refuse it.
    TooNew,
}

/// What this build, with `layers`, would make of the database at `path`, which it only reads: one a
/// daemon has open too.
///
/// # Errors
///
/// [`OpenError`]: a file that can't be read, or is no database.
pub fn fit(path: &Path, layers: &[Segment]) -> Result<Fit, OpenError> {
    if !path.try_exists()? {
        return Ok(Fit::New);
    }
    let (_, ran) = held_by(path)?;
    if !crate::unknown(&ran, MIGRATIONS, layers).is_empty() {
        return Ok(Fit::TooNew);
    }
    let mut own = MIGRATIONS
        .iter()
        .chain(layers.iter().flat_map(|layer| layer.migrations));
    Ok(match (ran.is_empty(), own.all(|m| ran.contains(m.name))) {
        (true, _) => Fit::New,
        (false, true) => Fit::Opens,
        (false, false) => Fit::Changes,
    })
}

/// The newest copy of the database at `path`, the same host's, that this build, with `layers`,
/// can open: what to go back to when it refuses the database as a newer build's. None when there
/// is no such copy; one that can't be read is passed over.
pub fn copy_to_go_back_to(path: &Path, layers: &[Segment]) -> Option<PathBuf> {
    let copies = Copies::of(path).ok()?;
    let (host, _) = held_by(path).ok()?;
    copies.made().ok()?.into_iter().find(|copy| {
        held_by(copy).is_ok_and(|(by, ran)| {
            by == host && crate::unknown(&ran, MIGRATIONS, layers).is_empty()
        })
    })
}

/// Why a copy wasn't put back. The database is then in its place still, with all it held.
#[derive(Debug, thiserror::Error)]
pub enum NotPutBack {
    #[error("{} can't take the database's place: {why}", copy.display())]
    Copy { copy: PathBuf, why: String },
    /// Its log can't be written into it while another has it open.
    #[error("another process has the database open")]
    InUse,
    #[error("the disk is full")]
    Full,
    #[error("the database can't be set aside: {0}")]
    Kept(String),
}

impl From<rusqlite::Error> for NotPutBack {
    fn from(err: rusqlite::Error) -> Self {
        // A log's index is a file too, and SQLite calls it an error of the disk to have no room for it.
        if err.sqlite_error().map(|err| err.extended_code) == Some(ffi::SQLITE_IOERR_SHMSIZE) {
            return Self::Full;
        }
        match err.sqlite_error_code() {
            Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => Self::InUse,
            Some(ErrorCode::DiskFull) => Self::Full,
            _ => Self::Kept(err.to_string()),
        }
    }
}

impl From<OpenError> for NotPutBack {
    fn from(err: OpenError) -> Self {
        match err {
            OpenError::Sqlite(err) => err.into(),
            other => Self::Kept(other.to_string()),
        }
    }
}

/// Puts `copy`, one that [`make`] made of the database at `path` and nothing opened since, in its
/// place, for this build with `layers`, which can't open what a newer one made of it. The newer one
/// stays beside it, whole, under the name this gives. At every moment one or the other is at `path`.
/// No daemon may run on it meanwhile: the caller holds the locks one takes.
///
/// # Errors
///
/// [`NotPutBack`]; nothing has moved then.
pub fn put_back(path: &Path, copy: &Path, layers: &[Segment]) -> Result<PathBuf, NotPutBack> {
    let kept = |why: std::io::Error| NotPutBack::Kept(why.to_string());
    let copies = Copies::of(path).map_err(NotPutBack::Kept)?;
    fits_in_place(&copies, path, copy, layers).map_err(|why| NotPutBack::Copy {
        copy: copy.to_owned(),
        why,
    })?;
    emptied_log(path)?;
    let aside = copies.set_aside();
    let link = |path: &Path, aside: &Path| std::fs::hard_link(path, aside);
    in_its_place(path, copy, &aside, link, || flushed(copies.folder)).map_err(kept)?;
    Ok(aside)
}

/// Has `copy` take the name `path`, and what is there the name `aside`: there is one or the other at `path`
/// at every moment. What is there gets its second name by `link`. Where the file system has none for a
/// file, the two change names in one step, and what is there is whole under the copy's name until it has
/// its own. `flush` has the names in their folder reach the disk.
fn in_its_place(
    path: &Path,
    copy: &Path,
    aside: &Path,
    link: impl FnOnce(&Path, &Path) -> std::io::Result<()>,
    flush: impl Fn() -> std::io::Result<()>,
) -> std::io::Result<()> {
    if let Err(why) = link(path, aside) {
        // A database that was set aside before under this name stays: the rename would replace it.
        if aside.symlink_metadata().is_ok() {
            return Err(ErrorKind::AlreadyExists.into());
        }
        renameat_with(CWD, copy, CWD, path, RenameFlags::EXCHANGE).map_err(|_| why)?;
        std::fs::rename(copy, aside).inspect_err(|_| {
            let _ = renameat_with(CWD, copy, CWD, path, RenameFlags::EXCHANGE);
        })?;
    } else {
        // Before the copy takes the name, or a power cut could keep that alone.
        flush()
            .or_else(|err| if flushes_none(&err) { Ok(()) } else { Err(err) })
            .and_then(|()| std::fs::rename(copy, path))
            .inspect_err(|_| {
                let _ = std::fs::remove_file(aside);
            })?;
    }
    if let Err(err) = flush() {
        tracing::warn!(
            "bazhen: {} was put in its place, but the folder can't be flushed to disk, so a power cut soon \
             may bring back what was there: {err}",
            path.display()
        );
    }
    Ok(())
}

fn flushed(folder: &Path) -> std::io::Result<()> {
    File::open(folder)?.sync_all()
}

/// Whether `err` says that the file system can't flush a folder at all, not that it failed to.
fn flushes_none(err: &std::io::Error) -> bool {
    let cant = [Errno::INVAL, Errno::NOTSUP, Errno::OPNOTSUPP, Errno::NOSYS];
    Errno::from_io_error(err).is_some_and(|err| cant.contains(&err))
}

/// Whether `copy` is a copy of the database at `path` that this build opens, as it was made: one
/// that was opened since may have a log, and what is in that would be missing.
fn fits_in_place(
    copies: &Copies<'_>,
    path: &Path,
    copy: &Path,
    layers: &[Segment],
) -> Result<(), String> {
    let made = copies.made().map_err(|err| err.to_string())?;
    if !made.iter().any(|own| own == copy) {
        return Err("it isn't a copy of this database".to_owned());
    }
    if !is_as_made(copy).map_err(|err| err.to_string())? {
        return Err("it was opened since it was made".to_owned());
    }
    let (own, ran) = held_by(copy).map_err(|err| err.to_string())?;
    let (host, _) = held_by(path).map_err(|err| err.to_string())?;
    if own != host {
        return Err("it is of another host's database".to_owned());
    }
    match crate::unknown(&ran, MIGRATIONS, layers).as_slice() {
        [] => Ok(()),
        _ => Err("a newer build made it too".to_owned()),
    }
}

/// Whether `copy` is as `VACUUM INTO` writes one: marked, in the two bytes of its header that say so,
/// as a database without a write-ahead log, and with nothing of SQLite's beside it.
fn is_as_made(copy: &Path) -> std::io::Result<bool> {
    let mut header = [0; 20];
    File::open(copy)?.read_exact(&mut header)?;
    Ok(header.ends_with(&[1, 1]) && beside(copy)?.is_none())
}

/// What SQLite keeps beside the database at `path`, if anything.
fn beside(path: &Path) -> std::io::Result<Option<PathBuf>> {
    for end in ["-wal", "-shm", "-journal"] {
        let mut name = path.as_os_str().to_owned();
        name.push(end);
        let other = PathBuf::from(name);
        match std::fs::symlink_metadata(&other) {
            Ok(_) => return Ok(Some(other)),
            Err(err) if err.kind() == ErrorKind::NotFound => {}
            Err(err) => return Err(err),
        }
    }
    Ok(None)
}

/// Writes the log of the database at `path` into it, so that the file is whole by itself, and no log
/// is left that SQLite would play into the one that takes its place.
fn emptied_log(path: &Path) -> Result<(), NotPutBack> {
    let db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    db.busy_timeout(IN_USE_WAIT)?;
    // A log still in use is an answer here, not an error.
    let is_busy: i64 = db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", (), |row| row.get(0))?;
    if is_busy != 0 {
        return Err(NotPutBack::InUse);
    }
    // The last to close it takes the log and its index away: what is left is another's.
    db.close().map_err(|(_, err)| err)?;
    match beside(path) {
        Ok(None) => Ok(()),
        Ok(Some(_)) => Err(NotPutBack::InUse),
        Err(err) => Err(NotPutBack::Kept(err.to_string())),
    }
}

#[cfg(test)]
mod tests;
