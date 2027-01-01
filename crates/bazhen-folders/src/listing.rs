//! What a folder under the one served holds, for the human to choose a file of. An agent writes it,
//! and may put anything there, a whole checkout too: so only so much of it is looked at, and it is
//! gone through the nearest folders first.
//!
//! Each folder is opened as `/v1/files` opens a file, by a walk no link can turn, and read by that
//! handle. Only plain files are listed, by names a path can hold: a link, a hidden name, one that
//! isn't UTF-8 and what is in a folder the layers leave out aren't. One that route refuses for who may write to it is listed all the same,
//! as it tells the human why.

use std::cmp::Reverse;
use std::collections::VecDeque;
use std::fmt::Write as _;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use bazhen_fs_trust::open_beneath;
use bazhen_protocol::edge::MAX_SAFE_INTEGER;
use bazhen_protocol::folders::{FolderFile, FolderFiles};
use rustix::fs::{AtFlags, Dir, FileType, Stat, fstat, statat};
use rustix::io::Errno;

use crate::keep::{Rule, Skips, copied_from, copies_beside};
use crate::plain_name;

/// The most of one folder, but for a list that says otherwise.
const FOLDER: Most = Most {
    files: 500,
    looked: 5_000,
};
/// The most of a whole list: some 500 folders of 20 files.
pub(crate) const EVERYTHING: Most = Most {
    files: 10_000,
    looked: 50_000,
};
/// How many folders within folders are gone into.
const DEPTH: usize = 8;
/// The latest second `iso` can write, in the last days of the year 9999.
const LATEST: i64 = 253_402_207_200;

/// How far ahead of the daemon's clock a time may be and still be believed, as a disk elsewhere has
/// a clock of its own.
const AHEAD: Duration = Duration::from_mins(5);

/// How much is read before a list is cut short.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Most {
    /// Files listed.
    pub files: usize,
    /// Entries looked at, whatever they are.
    pub looked: usize,
}

/// How far a list of everything goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Extent {
    pub all: Most,
    /// Of each folder, once every one has been listed as far as a list of it alone goes, so that a large
    /// one takes no other's place. One that isn't whole is looked through as far as `all` allows.
    pub folder: Most,
    /// How many folders within a folder are gone into.
    pub depth: usize,
}

impl Extent {
    /// Each folder as far as a list of it alone goes.
    pub const fn of(all: Most) -> Self {
        Self {
            all,
            folder: FOLDER,
            depth: DEPTH,
        }
    }

    /// Each folder as far as `all` goes.
    pub const fn whole(all: Most) -> Self {
        Self {
            all,
            folder: all,
            depth: usize::MAX,
        }
    }
}

/// Every folder below the one served that holds a file, each by its path there.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Everything {
    pub folders: Vec<(PathBuf, FolderFiles)>,
    /// Whether there may be folders beyond those listed. One that is listed says itself whether it
    /// may hold more.
    pub more: bool,
}

/// How much of what is below a folder is listed as in it. Either way a file's old versions are where
/// that file is, whatever folder they lie in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    /// The files directly in it.
    Own,
    /// All of it, the folders in it too.
    Whole,
}

/// What the files under the folder served are told by.
#[derive(Clone, Copy)]
pub(crate) struct By<'a> {
    /// What old versions are kept by, which tells the files that hold them.
    pub(crate) rules: &'a [Rule],
    /// Which folders are left out.
    pub(crate) skips: &'a Skips,
}

/// A file found by a list that keeps the newest, with when it was written.
struct Found {
    file: FolderFile,
    time: i128,
    /// Named in `first`, so always kept.
    pinned: bool,
}

/// A list as it is made.
struct Listing<'a> {
    /// The folder listed, below the one served.
    top: &'a Path,
    reach: Reach,
    first: &'a [&'a str],
    by: By<'a>,
    most: Most,
    depth: usize,
    /// Asked before each folder in it.
    goes_on: &'a dyn Fn() -> bool,
    looked: usize,
    /// Whether those written to last are kept where the folder holds more than `most` names.
    newest: bool,
    /// The files found for such a list, in the order they are found.
    found: Vec<Found>,
    listed: FolderFiles,
}

/// The files in the folder at `below`, plain names under `root`, or in `root` itself where it is
/// empty, as far as `reach` says; `root` is by its canonical path. Those in its top named in `first`
/// come before the rest, by name, and those that hold old versions are marked, both `by` what is
/// given. Where a folder holds more files than the list may name, those written to last are the
/// ones kept, and those named in `first` always come; the files are still listed in the order they
/// are found. Of a folder with more entries than are looked at (5,000), the newest may be missing.
/// None where the folder isn't there, or something else is in its place.
///
/// # Errors
///
/// The disk's own, but for a folder closed to the daemon, of which it says only that it may hold
/// more.
pub(crate) fn list(
    root: &Path,
    below: &Path,
    reach: Reach,
    first: &[&str],
    by: By<'_>,
) -> io::Result<FolderFiles> {
    let mut listing = Listing::of(below, reach, first, by);
    listing.newest = true;
    listing.look(root)?;
    listing.finish();
    Ok(listing.listed)
}

/// The plain file at `path` as a list of the folder at `top`, which it is below, has it, both plain
/// names under `root`, also where such a list leaves it out for its folder. None for a hidden name, where
/// no such file is there, or only through a link.
pub(crate) fn one(root: &Path, top: &Path, path: &Path, by: By<'_>) -> Option<FolderFile> {
    if !path
        .iter()
        .all(|name| name.to_str().is_some_and(plain_name))
    {
        return None;
    }
    let stat = fstat(open_beneath(root, path).ok()?).ok()?;
    let mut listing = Listing::of(top, Reach::Whole, &[], by);
    listing.file(path.strip_prefix(top).ok()?, &stat);
    listing.listed.files.pop()
}

/// One folder's own folders and files, a part of them at a time ([`level`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Level {
    /// Folders first, each kind in the order asked for.
    pub rows: Vec<LevelRow>,
    /// How many rows are after these.
    pub rest: usize,
    /// Whether the folder holds more names than are read, so some are in no part of it.
    pub cut: bool,
    /// Whether it holds a name that no list shows, as one that starts with a dot.
    pub hidden: bool,
}

/// A folder or a file in a [`Level`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LevelRow {
    pub name: String,
    /// As [`FolderFile::address`], for a folder too.
    pub address: String,
    pub kind: LevelKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LevelKind {
    /// `left_out` where every list leaves it out ([`Skips`]), so it has no level of its own.
    Folder { left_out: bool },
    File {
        bytes: u64,
        /// As [`FolderFile::modified_at`].
        modified_at: String,
    },
}

/// The most rows a [`Level`] has.
const LEVEL: usize = 200;

/// The most names a [`Level`] is made from.
const NAMES: usize = 50_000;

/// What is directly in the folder at `at` below `root`, in the order of what `key` makes of each
/// name, after the one `after` names, there still or not: a folder's name with a slash at its end, or
/// a file's. Never more is asked of the disk about a name than its row shows. None where no such
/// folder is there, or only through a link, or it is left out or in one that is.
pub(crate) fn level<K: Ord>(
    root: &Path,
    at: &Path,
    after: Option<&str>,
    key: impl Fn(&str) -> K,
    by: By<'_>,
) -> io::Result<Option<Level>> {
    let plain = at.iter().all(|name| name.to_str().is_some_and(plain_name));
    if !plain || at.ancestors().any(|folder| by.skips.has(folder)) {
        return Ok(None);
    }
    let handle = match opened(root, at) {
        Err(err) if absent(&err) => return Ok(None),
        handle => handle?,
    };
    if !handle.metadata()?.is_dir() {
        return Ok(None);
    }
    let mut level = Level::default();
    let mut names = Vec::new();
    for (looked, entry) in Dir::read_from(&handle)?.enumerate() {
        let entry = entry?;
        let name = entry.file_name();
        if matches!(name.to_bytes(), b"." | b"..") {
            continue;
        }
        if looked >= NAMES {
            level.cut = true;
            break;
        }
        let Some(name) = name.to_str().ok().filter(|name| plain_name(name)) else {
            level.hidden = true;
            continue;
        };
        let kind = match entry.file_type() {
            // Some disks don't say in a folder's list what each entry is.
            FileType::Unknown => kind_of(&handle, name),
            kind => Some(kind),
        };
        match kind {
            Some(FileType::Directory) => names.push((false, key(name), name.to_owned())),
            Some(FileType::RegularFile) => names.push((true, key(name), name.to_owned())),
            _ => {}
        }
    }
    if let Some(after) = after {
        let folder = after.strip_suffix('/');
        let name = folder.unwrap_or(after);
        let shown = (folder.is_none(), key(name), name.to_owned());
        names.retain(|row| *row > shown);
    }
    names.sort_unstable();
    level.rest = names.len().saturating_sub(LEVEL);
    for (file, _, name) in names.into_iter().take(LEVEL) {
        let path = at.join(&name);
        let kind = if file {
            // One that went away since has no row.
            let Ok(stat) = statat(&handle, &*name, AtFlags::SYMLINK_NOFOLLOW) else {
                continue;
            };
            let (bytes, modified_at) = size_and_time(&stat);
            LevelKind::File { bytes, modified_at }
        } else {
            LevelKind::Folder {
                left_out: by.skips.has(&path),
            }
        };
        let Some(address) = address(&path) else {
            continue;
        };
        level.rows.push(LevelRow {
            name,
            address,
            kind,
        });
    }
    Ok(Some(level))
}

/// What `name` is in the folder `at`, a link as itself, if it can be told.
fn kind_of(at: &File, name: &str) -> Option<FileType> {
    let stat = statat(at, name, AtFlags::SYMLINK_NOFOLLOW).ok()?;
    Some(FileType::from_raw_mode(stat.st_mode))
}

/// The size and the time of a file of `stat`, as a list shows them.
fn size_and_time(stat: &Stat) -> (u64, String) {
    let bytes = u64::try_from(stat.st_size).unwrap_or_default();
    (
        bytes.min(MAX_SAFE_INTEGER),
        iso(stat.st_mtime.clamp(0, LATEST) * 1_000),
    )
}

/// A folder that was listed as far as a list of it alone goes, and has more.
struct Large {
    at: PathBuf,
    reach: Reach,
    /// What that took.
    took: Most,
}

/// Every file below `root`, by folder: `whole` says of a folder whether all below it is one, and one
/// that isn't has only its own files. Each is read as [`list`] reads it, within `extent` and until
/// `goes_on` says no more: those that aren't whole first, then the others, the one changed last first,
/// so what is left out is what has lain still the longest. A folder dated after `now` is read last of
/// all, or it would keep its place at the top for years.
///
/// # Errors
///
/// As [`list`]'s.
pub(crate) fn everything(
    extent: Extent,
    root: &Path,
    whole: impl Fn(&Path) -> bool,
    first: &[&str],
    by: By<'_>,
    now: SystemTime,
    goes_on: impl Fn() -> bool,
) -> io::Result<Everything> {
    let mut all = Everything::default();
    let mut left = extent.all;
    let (mut above, mut wholes) = (VecDeque::from([PathBuf::new()]), Vec::new());
    let mut large = Vec::new();
    let is_large =
        |listing: &Listing<'_>| extent.folder != FOLDER && listing.full() && listing.listed.more;
    while let Some(at) = above.pop_front() {
        if !goes_on() {
            all.more = true;
            return Ok(all);
        }
        let mut listing = Listing::of(&at, Reach::Own, first, by);
        // It may hold a folder for each piece of work, so more are looked at than in a whole one.
        listing.most = Most {
            files: FOLDER.files.min(left.files),
            looked: left.looked,
        };
        let folders = listing.look(root)?;
        let took = left.take(&listing);
        if is_large(&listing) {
            let (at, reach) = (at.clone(), Reach::Own);
            large.push(Large { at, reach, took });
        } else {
            all.more |= listing.listed.more;
        }
        for folder in folders {
            let folder = at.join(folder);
            if whole(&folder) {
                wholes.push((changed(root, &folder, now), folder));
            } else {
                above.push_back(folder);
            }
        }
        let listed = listing.listed;
        all.add(at, listed);
    }
    wholes.sort_unstable_by(|(a, at), (b, other)| b.cmp(a).then_with(|| at.cmp(other)));
    for (_, at) in wholes {
        if left.files == 0 || left.looked == 0 || !goes_on() {
            all.more = true;
            break;
        }
        let mut listing = Listing::of(&at, Reach::Whole, first, by);
        (listing.depth, listing.goes_on) = (extent.depth, &goes_on);
        listing.most = Most {
            files: FOLDER.files.min(left.files),
            looked: FOLDER.looked.min(left.looked),
        };
        listing.look(root)?;
        let took = left.take(&listing);
        if is_large(&listing) {
            let (at, reach) = (at.clone(), Reach::Whole);
            large.push(Large { at, reach, took });
        }
        let listed = listing.listed;
        all.add(at, listed);
    }
    for Large { at, reach, took } in large {
        if left.files == 0 || left.looked == 0 || !goes_on() {
            all.more = true;
            break;
        }
        // It is listed anew from its start.
        left.files += took.files;
        left.looked += took.looked;
        let mut listing = Listing::of(&at, reach, first, by);
        (listing.depth, listing.goes_on) = (extent.depth, &goes_on);
        listing.most = Most {
            files: extent.folder.files.min(left.files),
            looked: extent.folder.looked.min(left.looked),
        };
        listing.look(root)?;
        left.take(&listing);
        all.more |= reach == Reach::Own && listing.listed.more;
        let listed = listing.listed;
        all.replace(at, listed);
    }
    Ok(all)
}

impl Most {
    /// Takes off what `listing` read, and answers how much that was.
    fn take(&mut self, listing: &Listing<'_>) -> Self {
        let took = Self {
            files: listing.listed.files.len(),
            looked: listing.looked,
        };
        self.files = self.files.saturating_sub(took.files);
        self.looked = self.looked.saturating_sub(took.looked);
        took
    }
}

impl Everything {
    /// Adds the folder at `at` where it holds a file. One closed to the daemon may, but can't be
    /// shown.
    fn add(&mut self, at: PathBuf, listed: FolderFiles) {
        if listed.files.is_empty() {
            self.more |= listed.more;
        } else {
            self.folders.push((at, listed));
        }
    }

    /// Puts what was `listed` of the folder at `at` in the place of what it has of it, unless it was
    /// stopped before it had as much.
    fn replace(&mut self, at: PathBuf, listed: FolderFiles) {
        match self.folders.iter_mut().find(|(own, _)| *own == at) {
            Some((_, had)) if had.files.len() <= listed.files.len() => *had = listed,
            Some(_) => {}
            None => self.add(at, listed),
        }
    }
}

/// When the folder at `below` last had an entry come or go, by a time that isn't after `now`. It is
/// opened to ask, as `root`'s walk is, so a disk an agent mounted there isn't waited on.
fn changed(root: &Path, below: &Path, now: SystemTime) -> Option<SystemTime> {
    let folder = open_beneath(root, below).ok()?;
    let at = folder.metadata().ok()?.modified().ok()?;
    (at <= now + AHEAD).then_some(at)
}

/// The folder at `below` under `root`, or `root` itself, which is the user's own to place.
fn opened(root: &Path, below: &Path) -> io::Result<File> {
    if below.as_os_str().is_empty() {
        File::open(root)
    } else {
        open_beneath(root, below)
    }
}

/// Whether `err` says there is no such folder: nothing there, a link or a file on the way, or a
/// socket in its place, which Linux and macOS each refuse to open in their own words.
fn absent(err: &io::Error) -> bool {
    [
        Errno::NOENT,
        Errno::LOOP,
        Errno::NOTDIR,
        Errno::NXIO,
        Errno::OPNOTSUPP,
    ]
    .iter()
    .any(|errno| err.raw_os_error() == Some(errno.raw_os_error()))
}

impl<'a> Listing<'a> {
    /// One of the folder at `top`, with nothing looked at yet.
    fn of(top: &'a Path, reach: Reach, first: &'a [&'a str], by: By<'a>) -> Self {
        Self {
            top,
            reach,
            first,
            by,
            most: FOLDER,
            depth: DEPTH,
            goes_on: &|| true,
            looked: 0,
            newest: false,
            found: Vec::new(),
            listed: FolderFiles::default(),
        }
    }

    /// Lists the folder, under `root`: the folders in its top that it doesn't go into.
    fn look(&mut self, root: &Path) -> io::Result<VecDeque<PathBuf>> {
        let top = match opened(root, self.top) {
            Err(err) if absent(&err) => return Ok(VecDeque::new()),
            Err(err) if err.kind() == io::ErrorKind::PermissionDenied => {
                self.listed.more = true;
                return Ok(VecDeque::new());
            }
            top => top?,
        };
        if !top.metadata()?.is_dir() {
            return Ok(VecDeque::new());
        }
        // Looked up by name, so that no number of other files keeps them out.
        for name in self.first {
            if let Some(stat) = self.stat(&top, name) {
                self.file(Path::new(name), &stat);
            }
        }
        let mut folders = VecDeque::new();
        if self.folder(&top, Path::new(""), &mut folders).is_err() {
            self.listed.more = true;
        }
        if self.reach == Reach::Whole {
            self.within(root, folders);
            return Ok(VecDeque::new());
        }
        let beside = copies_beside(self.by.rules, self.top);
        let there = |at: &PathBuf| {
            at.iter()
                .next()
                .is_some_and(|at| folders.contains(&at.into()))
        };
        self.within(root, beside.into_iter().filter(there).collect());
        Ok(folders)
    }

    /// Whether the file at `path` below the top is listed as in it, being of `original`, below the
    /// folder served, where it holds old versions of that one.
    fn holds(&self, path: &Path, original: Option<&Path>) -> bool {
        match (self.reach, original) {
            (Reach::Own, Some(original)) => original.parent() == Some(self.top),
            (Reach::Own, None) => path.components().count() == 1,
            (Reach::Whole, Some(original)) => original.starts_with(self.top),
            (Reach::Whole, None) => true,
        }
    }

    /// Whether no more is to be looked at.
    fn full(&self) -> bool {
        self.looked >= self.most.looked
            || (!self.newest && self.listed.files.len() >= self.most.files)
    }

    /// What `name` is in the folder `at`, a link as itself. One that is there and can't be told may
    /// be a file.
    fn stat(&mut self, at: &File, name: &str) -> Option<Stat> {
        let stat = statat(at, name, AtFlags::SYMLINK_NOFOLLOW);
        if stat.as_ref().is_err_and(|err| *err != Errno::NOENT) {
            self.listed.more = true;
        }
        stat.ok()
    }

    /// Lists what is in `folders`, below the top, and in the folders within them. An agent may have
    /// put a link in the place of one since it was seen, so each is opened from `root` anew.
    fn within(&mut self, root: &Path, mut folders: VecDeque<PathBuf>) {
        while let Some(folder) = folders.pop_front() {
            if self.full() || !(self.goes_on)() {
                self.listed.more = true;
                break;
            }
            let gone_through = open_beneath(root, &self.top.join(&folder))
                .and_then(|handle| self.folder(&handle, &folder, &mut folders));
            if gone_through.is_err() {
                self.listed.more = true;
            }
        }
    }

    /// Lists the files of the folder `handle` is open on, `folder` below the top, and puts the
    /// folders in it at the end of `folders`.
    fn folder(
        &mut self,
        handle: &File,
        folder: &Path,
        folders: &mut VecDeque<PathBuf>,
    ) -> io::Result<()> {
        let mut names = Vec::new();
        for entry in Dir::read_from(handle)? {
            let entry = entry?;
            let name = entry.file_name();
            if matches!(name.to_bytes(), b"." | b"..") {
                continue;
            }
            if self.looked >= self.most.looked {
                self.listed.more = true;
                break;
            }
            self.looked += 1;
            if let Some(name) = name.to_str().ok().filter(|name| plain_name(name)) {
                names.push((name.to_owned(), entry.file_type()));
            }
        }
        names.sort_unstable_by(|(a, _), (b, _)| a.cmp(b));
        for (name, kind) in names {
            let path = folder.join(&name);
            // A folder isn't asked about: it may be a disk an agent mounted, which never answers.
            if kind != FileType::Directory {
                let told = folder.as_os_str().is_empty() && self.first.contains(&name.as_str());
                if told {
                    continue;
                }
                let Some(stat) = self.stat(handle, &name) else {
                    continue;
                };
                // Some disks don't say in a folder's list what each entry is.
                if FileType::from_raw_mode(stat.st_mode) != FileType::Directory {
                    self.file(&path, &stat);
                    continue;
                }
            }
            if self.by.skips.has(&self.top.join(&path)) {
                continue;
            }
            if path.components().count() <= self.depth {
                folders.push_back(path);
            } else {
                self.listed.more = true;
            }
        }
        Ok(())
    }

    /// Lists the file at `path` below the top, if it is a plain one and there is room. An agent can
    /// give a file any size and time: one the wire can't carry is told as the nearest it can, since
    /// a client refuses a whole list for it.
    fn file(&mut self, path: &Path, stat: &Stat) {
        if FileType::from_raw_mode(stat.st_mode) != FileType::RegularFile {
            return;
        }
        let whole = self.top.join(path);
        let original = copied_from(self.by.rules, &whole);
        if !self.holds(path, original.as_deref()) {
            return;
        }
        if !self.newest && self.listed.files.len() >= self.most.files {
            self.listed.more = true;
            return;
        }
        let pinned = self.newest
            && path.components().count() == 1
            && path.to_str().is_some_and(|name| self.first.contains(&name));
        let Some((path, address)) = path.to_str().zip(address(&whole)) else {
            return;
        };
        let (bytes, modified_at) = size_and_time(stat);
        let file = FolderFile {
            path: path.to_owned(),
            address,
            bytes,
            modified_at,
            kept: original.is_some(),
        };
        if self.newest {
            self.found.push(Found {
                file,
                time: written(stat),
                pinned,
            });
        } else {
            self.listed.files.push(file);
        }
    }

    /// Keeps in `listed` the newest of those `found`, where there are more than `most` names, in the
    /// order they were found; all of them otherwise.
    fn finish(&mut self) {
        if !self.newest {
            return;
        }
        let found = std::mem::take(&mut self.found);
        if found.len() <= self.most.files {
            self.listed.files = found.into_iter().map(|found| found.file).collect();
            return;
        }
        self.listed.more = true;
        let mut kept: Vec<(usize, Found)> = found.into_iter().enumerate().collect();
        kept.sort_unstable_by_key(|(at, found)| (!found.pinned, Reverse(found.time), *at));
        kept.truncate(self.most.files);
        kept.sort_unstable_by_key(|(at, _)| *at);
        self.listed.files = kept.into_iter().map(|(_, found)| found.file).collect();
    }
}

/// When a file of `stat` was written, in nanoseconds since the start of 1970, as it tells the time.
fn written(stat: &Stat) -> i128 {
    i128::from(stat.st_mtime.clamp(0, LATEST)) * 1_000_000_000 + i128::from(stat.st_mtime_nsec)
}

fn iso(ms: i64) -> String {
    jiff::Timestamp::from_millisecond(ms).map_or_else(|_| String::new(), |at| format!("{at:.3}"))
}

/// `below` as `/v1/files/` takes it: each byte escaped but those that mean nothing in an address.
pub(crate) fn address(below: &Path) -> Option<String> {
    let mut address = String::new();
    for part in below {
        if !address.is_empty() {
            address.push('/');
        }
        for byte in part.to_str()?.bytes() {
            if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
                address.push(char::from(byte));
            } else {
                let _ = write!(address, "%{byte:02X}");
            }
        }
    }
    Some(address)
}

#[cfg(test)]
mod tests {
    use std::fs::{self, Permissions};
    use std::os::unix::ffi::OsStrExt as _;
    use std::os::unix::fs::{PermissionsExt as _, symlink};
    use std::os::unix::net::UnixListener;

    use super::*;
    use crate::testing::TempDir;

    /// A folder served, by its canonical path, with the task folder `t` in it.
    struct Served {
        _dir: TempDir,
        root: PathBuf,
    }

    /// Leaves out each folder called `heap`, but one directly in `p/tasks`.
    fn skips() -> Skips {
        Skips::new(|folder| folder.ends_with("heap") && folder.parent() != Some("p/tasks".as_ref()))
    }

    /// No old versions, and what `skips` leaves out.
    const fn by(skips: &Skips) -> By<'_> {
        By { rules: &[], skips }
    }

    impl Served {
        fn new() -> Self {
            let dir = TempDir::new("listed");
            let root = dir.path().canonicalize().unwrap();
            fs::create_dir(root.join("t")).unwrap();
            Self { _dir: dir, root }
        }

        /// Files of the task's folder, each holding its own path.
        fn write(&self, paths: &[&str]) {
            for path in paths {
                let whole = self.root.join("t").join(path);
                fs::create_dir_all(whole.parent().unwrap()).unwrap();
                fs::write(whole, path).unwrap();
            }
        }

        fn list(&self) -> FolderFiles {
            let rule = Rule::new("t/plan.md", "old/{date}.md", crate::keep::When::Daily).unwrap();
            list(
                &self.root,
                Path::new("t"),
                Reach::Whole,
                &["plan.md", "notes.md"],
                By {
                    rules: &[rule],
                    skips: &skips(),
                },
            )
            .unwrap()
        }

        fn paths(&self) -> Vec<String> {
            self.list()
                .files
                .into_iter()
                .map(|file| file.path)
                .collect()
        }

        /// Sets when the file at `path` of the task's folder was written.
        fn wrote_at(&self, path: &str, at: SystemTime) {
            let file = File::options()
                .write(true)
                .open(self.root.join("t").join(path))
                .unwrap();
            file.set_modified(at).unwrap();
        }
    }

    #[test]
    fn lists_the_files_told_of_then_the_top_s_then_the_nearest_folders_with_size_and_time() {
        let served = Served::new();
        served.write(&[
            "a/z/deep.md",
            "b/in.md",
            "a.md",
            "zz.md",
            "plan.md",
            "a/x.md",
            "a/plan.md",
        ]);
        let written = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_hours(24);
        let plan = File::options()
            .write(true)
            .open(served.root.join("t/plan.md"));
        plan.unwrap().set_modified(written).unwrap();
        assert_eq!(
            served.paths(),
            [
                "plan.md",
                "a.md",
                "zz.md",
                "a/plan.md",
                "a/x.md",
                "b/in.md",
                "a/z/deep.md"
            ]
        );
        let listed = served.list();
        assert_eq!(
            (listed.files.first(), listed.more),
            (
                Some(&FolderFile {
                    path: "plan.md".to_owned(),
                    address: "t/plan.md".to_owned(),
                    bytes: 7,
                    modified_at: "1970-01-02T00:00:00.000Z".to_owned(),
                    kept: false,
                }),
                false
            )
        );
    }

    #[test]
    fn marks_the_files_a_rule_made_and_no_other() {
        let served = Served::new();
        served.write(&[
            "plan.md",
            "old/2026-12-24.md",
            "old/why.md",
            "a/old/2026-12-24.md",
        ]);
        let files = served.list().files;
        let kept = files.iter().filter(|file| file.kept);
        assert_eq!(
            kept.map(|file| file.path.as_str()).collect::<Vec<_>>(),
            ["old/2026-12-24.md"]
        );
    }

    #[test]
    fn lists_a_folder_s_own_files_with_their_old_versions_and_leaves_those_out_of_every_other() {
        let served = Served::new();
        served.write(&[
            "plan.md",
            "old/2026-12-24.md",
            "old/why.md",
            "a/plan.md",
            "a/old/2026-12-24.md",
        ]);
        fs::write(served.root.join("top.md"), "t").unwrap();
        let rule = Rule::new("**/plan.md", "old/{date}.md", crate::keep::When::Daily).unwrap();
        let rules = [rule];
        let listed = |below: &str, reach| {
            let listed = {
                let by = By {
                    rules: &rules,
                    skips: &skips(),
                };
                list(&served.root, Path::new(below), reach, &[], by).unwrap()
            };
            assert!(!listed.more);
            let files = listed.files.into_iter();
            files.map(|file| file.address).collect::<Vec<_>>()
        };
        assert_eq!(
            listed("t", Reach::Own),
            ["t/plan.md", "t/old/2026-12-24.md"]
        );
        assert_eq!(listed("t/old", Reach::Whole), ["t/old/why.md"]);
        assert_eq!(
            listed("t/a", Reach::Whole),
            ["t/a/plan.md", "t/a/old/2026-12-24.md"]
        );
        assert_eq!(listed("", Reach::Own), ["top.md"]);
    }

    #[test]
    fn tells_a_size_and_a_time_the_wire_can_t_carry_as_the_nearest_it_can() {
        let none = Skips::default();
        let served = Served::new();
        served.write(&["a"]);
        let mut listing = Listing::of(Path::new("t"), Reach::Whole, &[], by(&none));
        let top = File::open(served.root.join("t")).unwrap();
        let mut stat = listing.stat(&top, "a").unwrap();
        for (size, time) in [(1, -1), (i64::MAX, i64::MAX)] {
            stat.st_size = size;
            stat.st_mtime = time;
            listing.file(Path::new("a"), &stat);
        }
        let told = listing.listed.files.iter();
        assert_eq!(
            told.map(|file| (file.bytes, file.modified_at.as_str()))
                .collect::<Vec<_>>(),
            [
                (1, "1970-01-01T00:00:00.000Z"),
                (MAX_SAFE_INTEGER, "9999-12-30T22:00:00.000Z"),
            ]
        );
    }

    #[test]
    fn gives_each_odd_name_an_address_that_opens_that_very_file() {
        let served = Served::new();
        let odd = [
            "a b",
            "a#b",
            "a%2eb",
            "a?b",
            "a.b",
            "é&+;=\"<\n",
            "x%2Fy/%2e%2e",
        ];
        served.write(&odd);
        let listed = served.list().files;
        assert_eq!(listed.len(), odd.len());
        for file in listed {
            let below = crate::below(&file.address).unwrap();
            assert_eq!(
                fs::read_to_string(served.root.join(below)).unwrap(),
                file.path
            );
            let bare = |c: char| c.is_ascii_alphanumeric() || "-_.~%/".contains(c);
            assert!(file.address.chars().all(bare), "{}", file.address);
        }
    }

    #[test]
    fn leaves_out_links_sockets_hidden_names_and_those_no_address_can_hold() {
        let served = Served::new();
        served.write(&["kept.md", ".hidden", ".git/config", r"a\b"]);
        let beyond = served.root.join("beyond");
        fs::create_dir(&beyond).unwrap();
        fs::write(beyond.join("secret.md"), "s").unwrap();
        let top = served.root.join("t");
        symlink(&beyond, top.join("folder")).unwrap();
        symlink(beyond.join("secret.md"), top.join("notes.md")).unwrap();
        let _socket = UnixListener::bind(top.join("socket")).unwrap();
        // macOS takes no name that isn't UTF-8.
        let unnamed = top.join(std::ffi::OsStr::from_bytes(b"\xff.md"));
        let _ = fs::write(unnamed, "u");
        assert_eq!(
            (served.paths(), served.list().more),
            (vec!["kept.md".to_owned()], false)
        );
    }

    #[test]
    fn goes_into_no_link_put_in_the_place_of_a_folder_it_saw_and_says_so() {
        let none = Skips::default();
        let served = Served::new();
        served.write(&["kept/in.md"]);
        fs::create_dir(served.root.join("beyond")).unwrap();
        fs::write(served.root.join("beyond/secret.md"), "s").unwrap();
        symlink(served.root.join("beyond"), served.root.join("t/swapped")).unwrap();
        let mut listing = Listing::of(Path::new("t"), Reach::Whole, &[], by(&none));
        let seen = VecDeque::from(["swapped", "kept"].map(PathBuf::from));
        listing.within(&served.root, seen);
        let listed = listing.listed;
        let paths: Vec<_> = listed.files.iter().map(|file| file.path.as_str()).collect();
        assert_eq!((paths, listed.more), (vec!["kept/in.md"], true));
    }

    #[test]
    fn lists_nothing_for_a_folder_that_isn_t_there_or_has_something_else_in_its_place() {
        let none = Skips::default();
        let served = Served::new();
        served.write(&["file"]);
        symlink(served.root.join("t"), served.root.join("link")).unwrap();
        let _socket = UnixListener::bind(served.root.join("socket")).unwrap();
        for below in ["none", "none/t", "link", "t/file", "t/file/x", "socket"] {
            let listed = list(
                &served.root,
                Path::new(below),
                Reach::Whole,
                &["file"],
                by(&none),
            );
            assert_eq!(listed.unwrap(), FolderFiles::default(), "{below}");
        }
    }

    #[test]
    fn says_there_may_be_more_where_a_folder_is_closed_to_it() {
        // Root reads past any mode.
        if rustix::process::geteuid().is_root() {
            return;
        }
        let served = Served::new();
        served.write(&["plan.md"]);
        let with = |below: &str, mode| {
            let folder = served.root.join(below);
            fs::set_permissions(&folder, Permissions::from_mode(mode)).unwrap();
            let listed = served.list();
            fs::set_permissions(&folder, Permissions::from_mode(0o755)).unwrap();
            (listed.files.len(), listed.more)
        };
        // Closed, only its names to be read, and only its files to be opened.
        assert_eq!(
            [0, 0o400, 0o100].map(|mode| with("t", mode)),
            [(0, true); 3]
        );
        served.write(&["a/in.md"]);
        assert_eq!(with("t/a", 0), (1, true));
    }

    #[test]
    fn stops_at_its_most_files_and_still_lists_those_told_of() {
        let served = Served::new();
        let many: Vec<String> = (0..FOLDER.files).map(|n| format!("a{n:04}")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        served.write(&many);
        let exactly = served.list();
        assert_eq!((exactly.files.len(), exactly.more), (FOLDER.files, false));
        served.write(&["plan.md", "notes.md"]);
        let listed = served.list();
        assert_eq!((listed.files.len(), listed.more), (FOLDER.files, true));
        assert_eq!(listed.files[1].path, "notes.md");

        let served = Served::new();
        served.write(&many);
        served.write(&["z/one-more"]);
        let listed = served.list();
        assert_eq!((listed.files.len(), listed.more), (FOLDER.files, true));
    }

    #[test]
    fn a_folder_past_its_limit_keeps_the_files_written_to_last_in_a_late_subfolder() {
        let served = Served::new();
        let many: Vec<String> = (0..FOLDER.files).map(|n| format!("a{n:04}")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        served.write(&many);
        served.write(&["z/newest.md"]);
        let base = SystemTime::UNIX_EPOCH + Duration::from_hours(24);
        for (n, name) in many.iter().enumerate() {
            served.wrote_at(name, base + Duration::from_secs(u64::try_from(n).unwrap()));
        }
        served.wrote_at("z/newest.md", base + Duration::from_secs(1_000));
        let listed = served.list();
        let paths: Vec<&str> = listed.files.iter().map(|file| file.path.as_str()).collect();
        assert_eq!((paths.len(), listed.more), (FOLDER.files, true));
        assert_eq!(paths.first().copied(), Some("a0001"));
        assert_eq!(paths.last().copied(), Some("z/newest.md"));
    }

    #[test]
    fn a_pinned_file_written_long_ago_still_comes_in_a_folder_past_its_limit() {
        let served = Served::new();
        let many: Vec<String> = (0..FOLDER.files).map(|n| format!("a{n:04}")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        served.write(&many);
        served.write(&["z/newest.md", "plan.md"]);
        let base = SystemTime::UNIX_EPOCH + Duration::from_hours(24);
        served.wrote_at("plan.md", base - Duration::from_hours(1));
        for (n, name) in many.iter().enumerate() {
            served.wrote_at(name, base + Duration::from_secs(u64::try_from(n).unwrap()));
        }
        served.wrote_at("z/newest.md", base + Duration::from_secs(1_000));
        let listed = served.list();
        let paths: Vec<&str> = listed.files.iter().map(|file| file.path.as_str()).collect();
        assert_eq!((paths.len(), listed.more), (FOLDER.files, true));
        assert_eq!(paths.first().copied(), Some("plan.md"));
        assert_eq!(paths.last().copied(), Some("z/newest.md"));
        assert!(!paths.contains(&"a0000"));
    }

    #[test]
    fn a_folder_under_its_limit_lists_as_before_whatever_the_times_are() {
        let served = Served::new();
        served.write(&["plan.md", "a.md", "b.md", "dir/c.md"]);
        let base = SystemTime::UNIX_EPOCH + Duration::from_hours(24);
        for (path, hours) in [("plan.md", 1), ("a.md", 2), ("b.md", 4), ("dir/c.md", 3)] {
            served.wrote_at(path, base + Duration::from_hours(hours));
        }
        let listed = served.list();
        let paths: Vec<&str> = listed.files.iter().map(|file| file.path.as_str()).collect();
        assert_eq!(
            (paths, listed.more),
            (vec!["plan.md", "a.md", "b.md", "dir/c.md"], false)
        );
    }

    #[test]
    fn looks_at_no_more_entries_and_no_deeper_than_its_limits_and_says_so() {
        let served = Served::new();
        let deepest = format!("{}in.md", "d/".repeat(DEPTH));
        served.write(&[&deepest]);
        let listed = served.list();
        assert_eq!((listed.files.len(), listed.more), (1, false));
        served.write(&[&format!("d/{deepest}")]);
        let listed = served.list();
        assert_eq!((listed.files.len(), listed.more), (1, true));
    }

    #[test]
    fn counts_each_entry_it_looks_at_also_those_it_leaves_out() {
        let none = Skips::default();
        // macOS takes no name that isn't UTF-8.
        let kinds: &[&[u8]] = if cfg!(target_os = "macos") {
            &[b"a", b"."]
        } else {
            &[b"a", b".", b"\xff"]
        };
        for kind in kinds {
            let served = Served::new();
            served.write(&["plan.md", "z/last.md"]);
            for n in 0..FOLDER.looked {
                let name = [kind, n.to_string().as_bytes()].concat();
                let folder = served
                    .root
                    .join("t")
                    .join(std::ffi::OsStr::from_bytes(&name));
                fs::create_dir(folder).unwrap();
            }
            let listed = served.list();
            assert_eq!((listed.files.len(), listed.more), (1, true), "{kind:?}");

            let mut listing = Listing::of(Path::new("t"), Reach::Whole, &[], by(&none));
            let top = File::open(served.root.join("t")).unwrap();
            let mut folders = VecDeque::new();
            listing.folder(&top, Path::new(""), &mut folders).unwrap();
            assert_eq!(
                (listing.looked, listing.listed.more),
                (FOLDER.looked, true),
                "{kind:?}"
            );
        }
    }

    /// A notebook of `files`, by its canonical path.
    fn notebook(files: &[&str]) -> Served {
        let served = Served::new();
        for file in files {
            let whole = served.root.join(file);
            fs::create_dir_all(whole.parent().unwrap()).unwrap();
            fs::write(whole, "x").unwrap();
        }
        served
    }

    /// Whether all below `folder` is one, in a notebook of two projects, `p` and `q`.
    fn whole(folder: &Path) -> bool {
        !["", "p", "p/tasks", "q"].map(Path::new).contains(&folder)
    }

    fn dated(served: &Served, folder: &str, at: SystemTime) {
        let folder = File::open(served.root.join(folder)).unwrap();
        folder.set_modified(at).unwrap();
    }

    /// Each folder listed with its files, and whether there may be more folders.
    fn all_of(served: &Served, most: Most, now: SystemTime) -> (Vec<(String, Vec<String>)>, bool) {
        let rule = Rule::new("**/plan.md", "old/{date}.md", crate::keep::When::Daily).unwrap();
        let all = everything(
            Extent::of(most),
            &served.root,
            whole,
            &["plan.md"],
            By {
                rules: &[rule],
                skips: &skips(),
            },
            now,
            || true,
        )
        .unwrap();
        let folders = all.folders.into_iter().map(|(at, listed)| {
            let paths = listed.files.into_iter().map(|file| file.path).collect();
            (at.to_str().unwrap().to_owned(), paths)
        });
        (folders.collect(), all.more)
    }

    fn told(folders: &[(&str, &[&str])]) -> Vec<(String, Vec<String>)> {
        let owned = |files: &[&str]| files.iter().map(|&file| file.to_owned()).collect();
        let folders = folders.iter();
        folders
            .map(|(at, files)| ((*at).to_owned(), owned(files)))
            .collect()
    }

    #[test]
    fn lists_every_folder_that_holds_a_file_the_one_changed_last_first_after_those_above() {
        let served = notebook(&[
            "stray.md",
            "p/plan.md",
            "p/old/2026-12-24.md",
            "p/tasks/T-1/plan.md",
            "p/tasks/T-1/files/a.png",
            "p/tasks/T-1/old/2026-12-24.md",
            "p/tasks/T-2/plan.md",
            "p/research/deep/er/b.html",
            "q/c.md",
        ]);
        fs::create_dir(served.root.join("q/empty")).unwrap();
        let now = SystemTime::now();
        for (folder, hours) in [("p/tasks/T-1", 3), ("p/tasks/T-2", 1), ("p/research", 2)] {
            dated(&served, folder, now - Duration::from_hours(hours));
        }
        assert_eq!(
            all_of(&served, EVERYTHING, now),
            (
                told(&[
                    ("", &["stray.md"]),
                    ("p", &["plan.md", "old/2026-12-24.md"]),
                    ("q", &["c.md"]),
                    ("p/tasks/T-2", &["plan.md"]),
                    ("p/research", &["deep/er/b.html"]),
                    (
                        "p/tasks/T-1",
                        &["plan.md", "files/a.png", "old/2026-12-24.md"]
                    ),
                ]),
                false
            )
        );
    }

    #[test]
    fn cuts_a_whole_list_short_at_what_has_lain_still_longest_and_says_so() {
        let served = notebook(&["p/new/a", "p/new/b", "p/mid/a", "p/mid/b", "p/still/a"]);
        let now = SystemTime::now();
        for (folder, hours) in [("p/new", 1), ("p/mid", 2), ("p/still", 3)] {
            dated(&served, folder, now - Duration::from_hours(hours));
        }
        let within = |files, looked| all_of(&served, Most { files, looked }, now);
        let (new, mid) = (("p/new", &["a", "b"][..]), ("p/mid", &["a", "b"][..]));
        let still = ("p/still", &["a"][..]);
        assert_eq!(within(5, 100), (told(&[new, mid, still]), false));
        assert_eq!(within(4, 100), (told(&[new, mid]), true));
        // Three folders in the top and in `p`, then two entries in each of the first two.
        let above = fs::read_dir(&served.root).unwrap().count() + 3;
        assert_eq!(within(100, above + 5), (told(&[new, mid, still]), false));
        assert_eq!(within(100, above + 4), (told(&[new, mid]), true));
    }

    #[test]
    fn goes_no_further_once_told_and_says_there_may_be_more() {
        let none = Skips::default();
        let served = notebook(&["a", "p/new/a", "p/still/a"]);
        let now = SystemTime::now();
        dated(&served, "p/still", now - Duration::from_hours(1));
        let after = |folders: usize| {
            let left = std::cell::Cell::new(folders);
            let goes_on = || left.replace(left.get().saturating_sub(1)) > 0;
            let all = everything(
                Extent::of(EVERYTHING),
                &served.root,
                whole,
                &[],
                by(&none),
                now,
                goes_on,
            )
            .unwrap();
            let listed = all.folders.into_iter().map(|(at, _)| at);
            (listed.collect::<Vec<_>>(), all.more)
        };
        // The top, `p`, `p/tasks` and `q` aren't whole, so they come first.
        let above = fs::read_dir(&served.root).unwrap().count();
        assert_eq!(after(0), (vec![], true));
        assert_eq!(after(1), (vec![PathBuf::new()], true));
        assert_eq!(
            after(above + 1),
            (vec![PathBuf::new(), "p/new".into()], true)
        );
        assert!(!after(100).1);
    }

    #[test]
    fn says_which_folder_a_whole_list_stopped_in() {
        let none = Skips::default();
        let served = notebook(&["p/new/a", "p/new/b"]);
        let most = Most {
            files: 1,
            looked: 100,
        };
        let now = SystemTime::now();
        let most = Extent::of(most);
        let all = everything(most, &served.root, whole, &[], by(&none), now, || true).unwrap();
        let listed = all.folders.first().unwrap();
        assert_eq!((listed.1.files.len(), listed.1.more), (1, true));
    }

    #[test]
    fn one_folder_past_its_own_limit_takes_no_other_s_place() {
        let none = Skips::default();
        let served = notebook(&["p/still/a"]);
        let many: Vec<String> = (0..=FOLDER.files).map(|n| format!("p/new/{n}")).collect();
        fs::create_dir(served.root.join("p/new")).unwrap();
        for file in many {
            fs::write(served.root.join(file), "x").unwrap();
        }
        let now = SystemTime::now();
        dated(&served, "p/still", now - Duration::from_hours(1));
        let most = Extent::of(EVERYTHING);
        let all = everything(most, &served.root, whole, &[], by(&none), now, || true).unwrap();
        let folders = all.folders.iter();
        let counts: Vec<_> = folders
            .map(|(at, listed)| (at.to_str().unwrap(), listed.files.len(), listed.more))
            .collect();
        assert_eq!(
            (counts, all.more),
            (
                vec![("p/new", FOLDER.files, true), ("p/still", 1, false)],
                false
            )
        );
    }

    /// How many files a list that goes as far as `all` in each folder has of each, and whether there
    /// may be more in it, then whether there may be more folders.
    fn counted(
        served: &Served,
        all: Most,
        goes_on: impl Fn() -> bool,
    ) -> (Vec<(String, usize, bool)>, bool) {
        let (none, now) = (Skips::default(), SystemTime::now());
        let most = Extent::whole(all);
        let all = everything(most, &served.root, whole, &[], by(&none), now, goes_on).unwrap();
        let folders = all.folders.into_iter().map(|(at, listed)| {
            let at = at.to_str().unwrap().to_owned();
            (at, listed.files.len(), listed.more)
        });
        (folders.collect(), all.more)
    }

    #[test]
    fn a_list_of_whole_folders_has_every_file_of_one_past_its_own_limit_and_of_the_deepest() {
        let deep = format!("p/new/{}a", "d/".repeat(DEPTH + 1));
        let served = notebook(&[&deep]);
        for n in 0..=FOLDER.files {
            fs::write(served.root.join(format!("p/new/{n}")), "x").unwrap();
        }
        assert_eq!(
            counted(&served, EVERYTHING, || true),
            (vec![("p/new".to_owned(), FOLDER.files + 2, false)], false)
        );
    }

    #[test]
    fn a_list_of_whole_folders_says_there_is_more_where_one_folder_uses_up_the_limit() {
        let served = notebook(&["p/new/a", "p/new/b", "p/new/c", "p/still/a"]);
        dated(
            &served,
            "p/still",
            SystemTime::now() - Duration::from_hours(1),
        );
        let most = Most {
            files: 2,
            looked: 100,
        };
        let (folders, more) = counted(&served, most, || true);
        assert_eq!(folders, [("p/new".to_owned(), 2, true)]);
        assert!(more);
    }

    #[test]
    fn a_list_of_whole_folders_goes_on_in_a_large_one_with_what_the_others_left() {
        for large in ["p/new", "q"] {
            let served = notebook(&["p/new/a", "p/still/a", "q/a"]);
            let still = SystemTime::now() - Duration::from_hours(1);
            dated(&served, "p/still", still);
            for n in 0..=FOLDER.files {
                fs::write(served.root.join(format!("{large}/{n}")), "x").unwrap();
            }
            let most = Most {
                files: FOLDER.files + 3,
                ..EVERYTHING
            };
            let (folders, more) = counted(&served, most, || true);
            let of = |at: &str| {
                let is_large = at == large;
                let files = if is_large { FOLDER.files + 1 } else { 1 };
                (at.to_owned(), files, is_large)
            };
            let every = ["q", "p/new", "p/still"].map(of).to_vec();
            assert_eq!((folders, more), (every, large == "q"), "{large}");
        }
    }

    #[test]
    fn goes_no_further_within_a_folder_once_told() {
        let served = notebook(&["p/new/a", "p/new/b/c/d"]);
        // The top, `p`, `p/tasks` and `q`, then `p/new` and `b` in it, but not `c`.
        let left = std::cell::Cell::new(fs::read_dir(&served.root).unwrap().count() + 2);
        let goes_on = || left.replace(left.get().saturating_sub(1)) > 0;
        let (folders, _) = counted(&served, EVERYTHING, goes_on);
        assert_eq!(folders, [("p/new".to_owned(), 1, true)]);
    }

    #[test]
    fn a_folder_or_file_dated_in_the_future_or_before_1970_leaves_the_rest_in_order() {
        let served = notebook(&[
            "p/later/a",
            "p/new/a",
            "p/soon/a",
            "p/still/a",
            "p/ancient/a",
        ]);
        let now = SystemTime::now();
        let hours = |hours| Duration::from_hours(hours);
        for (folder, at) in [
            ("p/later", now + hours(24 * 365 * 70)),
            ("p/soon", now + Duration::from_mins(1)),
            ("p/new", now - hours(1)),
            ("p/still", now - hours(2)),
            ("p/ancient", SystemTime::UNIX_EPOCH - hours(24)),
        ] {
            dated(&served, folder, at);
            dated(&served, &format!("{folder}/a"), at);
        }
        let (folders, more) = all_of(&served, EVERYTHING, now);
        let order: Vec<_> = folders.iter().map(|(at, _)| at.as_str()).collect();
        assert_eq!(
            (order, more),
            (
                vec!["p/soon", "p/new", "p/still", "p/ancient", "p/later"],
                false
            )
        );
    }

    #[test]
    fn a_whole_list_goes_into_no_link_and_says_a_closed_folder_may_hold_more() {
        let served = notebook(&["p/kept/a", "beyond/secret"]);
        symlink(served.root.join("beyond"), served.root.join("p/link")).unwrap();
        fs::remove_dir(served.root.join("t")).unwrap();
        let now = SystemTime::now();
        let folders = |(folders, more): (Vec<(String, Vec<String>)>, bool)| {
            let at: Vec<_> = folders.into_iter().map(|(at, _)| at).collect();
            (at, more)
        };
        dated(&served, "beyond", now - Duration::from_hours(1));
        let open = folders(all_of(&served, EVERYTHING, now));
        assert_eq!(
            open,
            (vec!["p/kept".to_owned(), "beyond".to_owned()], false)
        );
        // Root reads past any mode.
        if rustix::process::geteuid().is_root() {
            return;
        }
        let kept = served.root.join("p/kept");
        fs::set_permissions(&kept, Permissions::from_mode(0o0)).unwrap();
        let closed = folders(all_of(&served, EVERYTHING, now));
        fs::set_permissions(&kept, Permissions::from_mode(0o755)).unwrap();
        assert_eq!(closed, (vec!["beyond".to_owned()], true));
    }

    #[test]
    fn a_folder_left_out_takes_no_other_file_s_place_and_isn_t_said_to_be_missing() {
        let served = Served::new();
        served.write(&[
            "plan.md",
            "app/heap/a.md",
            "app/view.md",
            "heap/b.md",
            "z/heap.md",
        ]);
        for i in 0..FOLDER.looked {
            fs::write(served.root.join(format!("t/heap/{i}")), "").unwrap();
        }
        assert_eq!(
            (served.paths(), served.list().more),
            (
                ["plan.md", "app/view.md", "z/heap.md"]
                    .map(str::to_owned)
                    .into(),
                false
            )
        );
    }

    #[test]
    fn a_whole_list_leaves_out_a_folder_by_where_it_is_and_not_by_its_name_alone() {
        let served = notebook(&[
            "p/a.md",
            "p/heap/b.md",
            "p/tasks/heap/plan.md",
            "p/tasks/heap/heap/c.md",
        ]);
        assert_eq!(
            all_of(&served, EVERYTHING, SystemTime::now()),
            (
                told(&[("p", &["a.md"]), ("p/tasks/heap", &["plan.md"])]),
                false
            )
        );
    }

    #[test]
    fn tells_one_file_as_a_list_would_also_in_a_folder_left_out_but_no_hidden_one_and_no_link() {
        let served = Served::new();
        served.write(&["plan.md", "heap/a b.md", "heap/.env", "heap/.git/config"]);
        fs::write(served.root.join("beyond.md"), "s").unwrap();
        symlink(&served.root, served.root.join("t/heap/up")).unwrap();
        symlink("plan.md", served.root.join("t/link.md")).unwrap();
        let skips = skips();
        let one = |path: &str| {
            let (top, path) = (Path::new("t"), Path::new(path));
            one(&served.root, top, path, by(&skips))
        };
        assert_eq!(one("t/plan.md"), served.list().files.into_iter().next());
        assert_eq!(
            one("t/heap/a b.md").map(|file| (file.path, file.address, file.bytes)),
            Some(("heap/a b.md".to_owned(), "t/heap/a%20b.md".to_owned(), 11))
        );
        for none in [
            "t/heap/.env",
            "t/heap/.git/config",
            "t/heap/up/beyond.md",
            "t/link.md",
            "t/../beyond.md",
            "beyond.md",
            "t/heap",
            "t/none.md",
        ] {
            assert_eq!(one(none), None, "{none}");
        }
    }

    /// Each row of the level at `at`, a folder's name with a slash at its end, and one left out with
    /// two; and how many are after them.
    fn level_of(served: &Served, at: &str, after: Option<&str>) -> Option<(Vec<String>, usize)> {
        let skips = skips();
        let level = level(
            &served.root,
            Path::new(at),
            after,
            str::to_lowercase,
            by(&skips),
        );
        let level = level.unwrap()?;
        let named = |row: LevelRow| match row.kind {
            LevelKind::Folder { left_out: false } => format!("{}/", row.name),
            LevelKind::Folder { left_out: true } => format!("{}//", row.name),
            LevelKind::File { .. } => row.name,
        };
        Some((level.rows.into_iter().map(named).collect(), level.rest))
    }

    #[test]
    fn a_level_has_its_own_folders_first_then_its_files_in_the_order_asked_and_names_one_left_out()
    {
        let served = notebook(&[
            "p/b.md",
            "p/C.md",
            "p/a.md",
            "p/z/deep/d.md",
            "p/Hay/e",
            "p/heap/f",
        ]);
        assert_eq!(
            level_of(&served, "p", None),
            Some((
                ["Hay/", "heap//", "z/", "a.md", "b.md", "C.md"]
                    .map(str::to_owned)
                    .into(),
                0
            ))
        );
        assert_eq!(
            level_of(&served, "", None),
            Some((vec!["p/".to_owned(), "t/".to_owned()], 0))
        );
    }

    #[test]
    fn a_level_goes_on_after_the_last_row_shown_also_once_that_is_gone() {
        let served = notebook(&["p/m/x", "p/a/x"]);
        for i in 0..LEVEL {
            fs::write(served.root.join(format!("p/{i:03}")), "").unwrap();
        }
        let (first, more) = level_of(&served, "p", None).unwrap();
        assert_eq!(
            (first.len(), &*first[1], &*first[LEVEL - 1], more),
            (LEVEL, "m/", "197", 2)
        );
        let rest = |after| level_of(&served, "p", Some(after)).unwrap();
        assert_eq!(rest("197"), (vec!["198".to_owned(), "199".to_owned()], 0));
        fs::remove_file(served.root.join("p/197")).unwrap();
        assert_eq!(rest("197"), (vec!["198".to_owned(), "199".to_owned()], 0));
        assert_eq!(rest("199"), (Vec::new(), 0));
        // A folder's place isn't that of a file with its name.
        assert_eq!(rest("a/").0.first().map(String::as_str), Some("m/"));
        let files = rest("n/").0;
        assert_eq!((files.len(), files[0].as_str()), (LEVEL - 1, "000"));
    }

    #[test]
    fn a_level_is_of_a_folder_there_and_never_through_a_link_or_of_one_left_out() {
        let served = notebook(&["p/a.md", "p/heap/in/b.md", "p/.git/config"]);
        symlink("p", served.root.join("link")).unwrap();
        symlink(&served.root, served.root.join("p/up")).unwrap();
        symlink("a.md", served.root.join("p/link.md")).unwrap();
        for none in [
            "none",
            "link",
            "p/up",
            "p/a.md",
            "p/heap",
            "p/heap/in",
            "p/.git",
            "p/..",
            "..",
        ] {
            assert_eq!(level_of(&served, none, None), None, "{none}");
        }
        assert_eq!(
            level_of(&served, "p", None),
            Some((vec!["heap//".to_owned(), "a.md".to_owned()], 0))
        );
    }

    #[test]
    fn a_level_tells_a_file_s_size_time_and_address_and_that_it_hides_a_name() {
        let served = notebook(&["p/a b.md", "q/.env"]);
        let file = File::options()
            .write(true)
            .open(served.root.join("p/a b.md"))
            .unwrap();
        file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(7))
            .unwrap();
        let none = Skips::default();
        let of = |at| {
            level(&served.root, Path::new(at), None, str::to_owned, by(&none))
                .unwrap()
                .unwrap()
        };
        let row = LevelRow {
            name: "a b.md".to_owned(),
            address: "p/a%20b.md".to_owned(),
            kind: LevelKind::File {
                bytes: 1,
                modified_at: "1970-01-01T00:00:07.000Z".to_owned(),
            },
        };
        assert_eq!(
            of("p"),
            Level {
                rows: vec![row],
                ..Level::default()
            }
        );
        assert_eq!(
            of("q"),
            Level {
                hidden: true,
                ..Level::default()
            }
        );
    }
}
