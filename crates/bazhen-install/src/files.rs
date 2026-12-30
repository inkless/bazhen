//! The files of an install: copied, and known again by their SHA-256, which `install.json` keeps.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
use std::path::Path;

use bazhen_client::layout::INSTALL_FILE;
use bazhen_client::sha256::{Sha256, hex};
use rustix::fs::OFlags;
use serde::Deserialize as _;

use crate::Failed;
use crate::places::{COPIED, PROGRAMS, is_plain};

/// Far more than an install file says.
pub(crate) const INSTALL_MAX: u64 = 64 * 1024;
/// How much of a file is held at once.
const PIECE: usize = 256 * 1024;

/// What an install is made of: each file it copied, by name, with its SHA-256 in hex.
pub(crate) type Hashes = BTreeMap<String, String>;

/// Opens the plain file at `path` to be read. Whatever else is there, as a pipe nobody writes to, holds
/// up nothing.
pub(crate) fn opened(path: &Path) -> io::Result<File> {
    let flags = (OFlags::NONBLOCK | OFlags::NOCTTY).bits().cast_signed();
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(flags)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("it isn't a file"));
    }
    Ok(file)
}

/// What the plain file at `path` holds, `most` bytes at most.
pub(crate) fn bytes(path: &Path, most: u64) -> io::Result<Vec<u8>> {
    let mut held = Vec::new();
    opened(path)?
        .take(most.saturating_add(1))
        .read_to_end(&mut held)?;
    if u64::try_from(held.len()).is_ok_and(|held| held > most) {
        return Err(io::Error::other("it is too long"));
    }
    Ok(held)
}

/// Reads `file` to its end, giving each piece to `to`, and says its SHA-256.
fn hashed(file: &mut File, mut to: impl FnMut(&[u8]) -> io::Result<()>) -> io::Result<String> {
    let mut hash = Sha256::new();
    let mut held = vec![0; PIECE];
    loop {
        let read = match file.read(&mut held) {
            Ok(0) => return Ok(hex(&hash.finish())),
            Ok(read) => read,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        };
        let piece = held.get(..read).unwrap_or_default();
        hash.update(piece);
        to(piece)?;
    }
}

/// The SHA-256 of the file at `path`.
fn hash_of(path: &Path) -> io::Result<String> {
    hashed(&mut opened(path)?, |_| Ok(()))
}

/// The SHA-256 of each of the files `names` in `folder`.
pub(crate) fn hashes_in<'a>(
    folder: &Path,
    names: impl IntoIterator<Item = &'a str>,
) -> Result<Hashes, Failed> {
    names
        .into_iter()
        .map(|name| {
            let path = folder.join(name);
            match hash_of(&path) {
                Ok(hash) => Ok((name.to_owned(), hash)),
                Err(why) => Err(Failed::Unread { path, why }),
            }
        })
        .collect()
}

/// Copies the files `names` of `from` to the new folder `to`, and returns once all of it would outlive
/// a loss of power. The bytes alone go over, and whether a file may be run: its marks, as a Mac's of
/// where it was downloaded from, stay behind.
pub(crate) fn copied(from: &Path, names: &[&str], to: &Path) -> Result<(), Failed> {
    fs::create_dir(to).map_err(Failed::at(to))?;
    let mut hashes = Hashes::new();
    for name in names {
        let (source, target) = (from.join(name), to.join(name));
        let opened = opened(&source).and_then(|read| Ok((runs(name, &read)?, read)));
        let (runs, mut read) = opened.map_err(|why| Failed::Unread { path: source, why })?;
        let mode = if runs { 0o755 } else { 0o644 };
        let mut write = fresh(&target, mode).map_err(Failed::at(&target))?;
        let hash = hashed(&mut read, |piece| write.write_all(piece));
        let hash = hash.and_then(|hash| write.sync_all().map(|()| hash));
        hashes.insert((*name).to_owned(), hash.map_err(Failed::at(&target))?);
    }
    if hashes_in(to, names.iter().copied())? != hashes {
        return Err(Failed::Differs(to.to_owned()));
    }
    written(&to.join(INSTALL_FILE), &said(&hashes))?;
    settled(to)
}

/// Whether `name` is to be run: one this version knows by its name, a later one's by its own mark.
fn runs(name: &str, file: &File) -> io::Result<bool> {
    if COPIED.contains(&name) {
        return Ok(PROGRAMS.contains(&name));
    }
    Ok(file.metadata()?.permissions().mode() & 0o100 != 0)
}

/// What `install.json` says of an install of our own with the files `hashes`.
fn said(hashes: &Hashes) -> String {
    format!(
        "{}\n",
        serde_json::json!({ "by": "bazhen", "files": hashes })
    )
}

/// The files that the install in `folder` says it was made of; none where it doesn't say, or names one
/// that isn't there to be a release's.
fn recorded(folder: &Path) -> Option<Hashes> {
    let bytes = bytes(&folder.join(INSTALL_FILE), INSTALL_MAX).ok()?;
    let value = bazhen_json::from_slice(&bytes).ok()?;
    let files = Hashes::deserialize(value.get("files")?).ok()?;
    let has_all = COPIED.iter().all(|name| files.contains_key(*name));
    (has_all && files.keys().all(|name| is_plain(name))).then_some(files)
}

/// How the install in a folder is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum State {
    /// Each file is as it was put there, and those are these.
    Whole(Hashes),
    /// A file is missing, or isn't what was put there.
    Damaged,
    /// Nothing is there at all.
    Absent,
}

/// How the install in `folder` is, by reading all of it.
pub(crate) fn state_of(folder: &Path) -> State {
    if folder.symlink_metadata().is_err() {
        return State::Absent;
    }
    let Some(recorded) = recorded(folder) else {
        return State::Damaged;
    };
    let found = hashes_in(folder, recorded.keys().map(String::as_str));
    if all_run(folder) && found.is_ok_and(|found| found == recorded) {
        State::Whole(recorded)
    } else {
        State::Damaged
    }
}

/// Whether each program in `folder` may be run.
fn all_run(folder: &Path) -> bool {
    PROGRAMS
        .iter()
        .all(|name| rustix::fs::access(folder.join(name), rustix::fs::Access::EXEC_OK).is_ok())
}

fn fresh(path: &Path, mode: u32) -> io::Result<File> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(path)
}

/// Writes `text` to the new file `path`, and returns once it would outlive a loss of power.
pub(crate) fn written(path: &Path, text: &str) -> Result<(), Failed> {
    let mut file = fresh(path, 0o644).map_err(Failed::at(path))?;
    file.write_all(text.as_bytes())
        .and_then(|()| file.sync_all())
        .map_err(Failed::at(path))
}

/// Has the names in `folder` outlive a loss of power.
pub(crate) fn settled(folder: &Path) -> Result<(), Failed> {
    File::open(folder)
        .and_then(|folder| folder.sync_all())
        .map_err(Failed::at(folder))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{TempDir, names};

    #[test]
    fn a_copy_has_each_file_with_the_programs_to_be_run_and_says_what_it_is_made_of() {
        let dir = TempDir::new("copied");
        let from = dir.unpacked("a");
        let to = dir.path().join("to");
        copied(&from, &COPIED, &to).unwrap();
        assert_eq!(
            names(&to),
            [
                "bazhen",
                "bazhen-daemon",
                "bazhen-holder",
                "bazhen-hook",
                "install.json",
                "licences.txt"
            ]
        );
        let runs = COPIED.map(|name| {
            let mode = fs::metadata(to.join(name)).unwrap().permissions().mode();
            mode & 0o100 != 0
        });
        assert_eq!(runs, [true, true, true, true, false]);
        let record = bytes(&to.join(INSTALL_FILE), INSTALL_MAX).unwrap();
        let record = bazhen_json::from_slice(&record).unwrap();
        let hash = hex(&bazhen_client::sha256::sha256(b"bazhen-hook a"));
        assert_eq!(record["by"], "bazhen");
        assert_eq!(record["files"]["bazhen-hook"], hash.as_str());
        assert_eq!(
            state_of(&to),
            State::Whole(hashes_in(&from, COPIED).unwrap())
        );
    }

    #[test]
    fn a_file_that_changed_went_or_may_not_be_run_makes_an_install_damaged() {
        let dir = TempDir::new("damaged");
        let from = dir.unpacked("a");
        let after = |name: &str, harm: fn(&Path)| {
            let to = dir.path().join(name);
            copied(&from, &COPIED, &to).unwrap();
            harm(&to);
            state_of(&to)
        };
        let states = [
            after("cut", |at| fs::write(at.join("bazhen-daemon"), "").unwrap()),
            after("gone", |at| {
                fs::remove_file(at.join("licences.txt")).unwrap();
            }),
            after("unsaid", |at| {
                fs::write(at.join(INSTALL_FILE), "{}").unwrap();
            }),
            after("unrun", |at| {
                let mode = fs::Permissions::from_mode(0o644);
                fs::set_permissions(at.join("bazhen-holder"), mode).unwrap();
            }),
        ];
        assert_eq!(states, [const { State::Damaged }; 4]);
        assert_eq!(state_of(&dir.path().join("none")), State::Absent);
    }

    #[test]
    fn a_missing_file_is_named_before_anything_counts() {
        let dir = TempDir::new("missing");
        let from = dir.unpacked("a");
        fs::remove_file(from.join("bazhen-hook")).unwrap();
        let why = copied(&from, &COPIED, &dir.path().join("to"))
            .unwrap_err()
            .to_string();
        let start = format!("{} can't be read: ", from.join("bazhen-hook").display());
        assert!(why.starts_with(&start), "{why}");
    }
}
