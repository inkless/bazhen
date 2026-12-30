//! The words of the files below the folder served, read for a layer to look through. Agents write
//! them, so each is opened as `/v1/files` opens it, by a walk no link can turn, and only so much of it
//! is read.

use std::io::{self, Read as _};
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bazhen_fs_trust::open_beneath;

/// How much of a file tells whether it is text.
const START: u64 = 8 * 1024;

/// Reads the files of the folder served, which it finds once.
#[derive(Debug)]
pub struct FileReader {
    root: PathBuf,
}

/// Which file it is and when it last changed, as the disk says: the same for as long as what it holds
/// is, once it is [`Stamp::settled`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    device: u64,
    inode: u64,
    bytes: u64,
    /// Since 1970. The disk sets it at each change, and no program can set it back.
    changed: Duration,
}

/// How long after a change another may still leave the same stamp: disks tell times apart by their
/// clock's ticks, some by whole seconds.
const TICK: Duration = Duration::from_secs(2);

impl Stamp {
    /// Whether any change from `now` on gives the file another stamp.
    #[must_use]
    pub fn settled(&self, now: SystemTime) -> bool {
        let now = now.duration_since(UNIX_EPOCH).unwrap_or_default();
        self.changed + TICK < now
    }
}

/// What a file holds, to a reader of text.
#[derive(PartialEq, Eq)]
pub enum Words {
    /// Its text, with a mark in place of what isn't UTF-8.
    Text(String),
    /// Something else, as a picture, or no plain file at all.
    Other,
    /// More than was asked for, so none of it is read.
    TooLarge,
}

/// How long a text is, never what it says.
impl std::fmt::Debug for Words {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Text(text) => f.debug_tuple("Text").field(&text.len()).finish(),
            Self::Other => f.write_str("Other"),
            Self::TooLarge => f.write_str("TooLarge"),
        }
    }
}

impl FileReader {
    /// One of the folder at `root`, its canonical path.
    pub(crate) const fn of(root: PathBuf) -> Self {
        Self { root }
    }

    /// The stamp of the file at `below`, plain names below the folder served. It reads the disk, so
    /// never call it on the async threads.
    ///
    /// # Errors
    ///
    /// As [`Self::words`]'s.
    pub fn stamp(&self, below: &Path) -> io::Result<Stamp> {
        let meta = open_beneath(&self.root, below)?.metadata()?;
        let seconds = u64::try_from(meta.ctime()).unwrap_or_default();
        let nanos = u32::try_from(meta.ctime_nsec()).unwrap_or_default();
        Ok(Stamp {
            device: meta.dev(),
            inode: meta.ino(),
            bytes: meta.len(),
            changed: Duration::new(seconds, nanos),
        })
    }

    /// What the file at `below` holds, plain names below the folder served, where it is no more than
    /// `most` bytes. It reads the disk, so never call it on the async threads.
    ///
    /// # Errors
    ///
    /// The disk's own error, as for a file that is gone, or reached only through a link.
    pub fn words(&self, below: &Path, most: u64) -> io::Result<Words> {
        let file = open_beneath(&self.root, below)?;
        let meta = file.metadata()?;
        if !meta.is_file() {
            return Ok(Words::Other);
        }
        if meta.len() > most {
            return Ok(Words::TooLarge);
        }
        let mut bytes = Vec::with_capacity(usize::try_from(meta.len()).unwrap_or_default() + 1);
        (&file).take(START).read_to_end(&mut bytes)?;
        if bytes.contains(&0) {
            return Ok(Words::Other);
        }
        // It may have grown since it was measured.
        let left = (most + 1).saturating_sub(bytes.len() as u64);
        (&file).take(left).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > most {
            return Ok(Words::TooLarge);
        }
        let text = String::from_utf8(bytes)
            .unwrap_or_else(|err| String::from_utf8_lossy(err.as_bytes()).into_owned());
        Ok(Words::Text(text))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::symlink;

    use super::*;
    use crate::testing::TempDir;

    fn folder() -> (TempDir, FileReader) {
        let dir = TempDir::new("read");
        let root = dir.path().canonicalize().unwrap();
        fs::create_dir(root.join("t")).unwrap();
        (dir, FileReader::of(root))
    }

    fn words(reader: &FileReader, below: &str, most: u64) -> io::Result<Words> {
        reader.words(Path::new(below), most)
    }

    #[test]
    fn reads_a_text_whole_with_a_mark_for_what_is_no_text_in_it() {
        let (dir, reader) = folder();
        let long = "a line\n".repeat(5_000);
        fs::write(dir.path().join("t/long.md"), &long).unwrap();
        fs::write(dir.path().join("t/odd.md"), b"caf\xe9 au lait").unwrap();
        fs::write(dir.path().join("t/empty.md"), "").unwrap();
        let read = |file| words(&reader, file, 1 << 20).unwrap();
        assert_eq!(read("t/long.md"), Words::Text(long));
        assert_eq!(read("t/odd.md"), Words::Text("caf\u{fffd} au lait".into()));
        assert_eq!(read("t/empty.md"), Words::Text(String::new()));
    }

    #[test]
    fn stamps_a_file_alike_until_it_changes_or_another_takes_its_place() {
        let (dir, reader) = folder();
        let (file, other) = (dir.path().join("t/a.md"), dir.path().join("t/b.md"));
        fs::write(&file, "one").unwrap();
        fs::write(&other, "two").unwrap();
        let stamp = || reader.stamp(Path::new("t/a.md")).unwrap();
        let first = stamp();
        assert_eq!(stamp(), first);
        fs::rename(&other, &file).unwrap();
        let second = stamp();
        assert_ne!(second, first);
        fs::write(&file, "three").unwrap();
        assert_ne!(stamp(), second);
        assert!(reader.stamp(Path::new("t/gone.md")).is_err());
    }

    #[test]
    fn trusts_no_stamp_so_new_that_a_change_could_leave_it_as_it_is() {
        let (dir, reader) = folder();
        fs::write(dir.path().join("t/a.md"), "one").unwrap();
        let stamp = reader.stamp(Path::new("t/a.md")).unwrap();
        let changed = UNIX_EPOCH + stamp.changed;
        assert!(!stamp.settled(changed));
        assert!(!stamp.settled(changed + TICK));
        assert!(stamp.settled(changed + TICK + Duration::from_nanos(1)));
        assert!(!stamp.settled(UNIX_EPOCH), "a clock set back");
    }

    #[test]
    fn prints_how_long_a_text_is_and_not_what_it_says() {
        let printed = [
            Words::Text("a secret".into()),
            Words::Other,
            Words::TooLarge,
        ];
        assert_eq!(format!("{printed:?}"), "[Text(8), Other, TooLarge]");
    }

    #[test]
    fn reads_no_more_of_a_file_than_was_asked_for() {
        let (dir, reader) = folder();
        fs::write(dir.path().join("t/a.md"), "0123456789").unwrap();
        assert_eq!(
            [10, 9].map(|most| words(&reader, "t/a.md", most).unwrap()),
            [Words::Text("0123456789".into()), Words::TooLarge]
        );
    }

    #[test]
    fn tells_a_picture_a_folder_and_a_socket_from_a_text() {
        let (dir, reader) = folder();
        fs::write(dir.path().join("t/a.md"), b"\x89PNG\x00\x01").unwrap();
        let _socket = std::os::unix::net::UnixListener::bind(dir.path().join("t/s.md")).unwrap();
        assert_eq!(words(&reader, "t/a.md", 100).unwrap(), Words::Other);
        assert_eq!(words(&reader, "t", 1 << 20).unwrap(), Words::Other);
        assert!(!matches!(words(&reader, "t/s.md", 100), Ok(Words::Text(_))));
    }

    #[test]
    fn follows_no_link_to_a_file_nor_through_a_folder() {
        let (dir, reader) = folder();
        let beside = TempDir::new("beside");
        fs::write(beside.path().join("secret.md"), "secret").unwrap();
        symlink(
            beside.path().join("secret.md"),
            dir.path().join("t/link.md"),
        )
        .unwrap();
        symlink(beside.path(), dir.path().join("out")).unwrap();
        for below in ["t/link.md", "out/secret.md"] {
            assert!(words(&reader, below, 100).is_err(), "{below}");
        }
        let gone = words(&reader, "t/gone.md", 100).unwrap_err();
        assert_eq!(gone.kind(), io::ErrorKind::NotFound);
    }
}
