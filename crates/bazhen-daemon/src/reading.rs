//! The words of the files below the folder served, read for a layer to look through. Agents write
//! them, so each is opened as `/v1/files` opens it, by a walk no link can turn, and only so much of it
//! is read.

use std::io::{self, Read as _};
use std::path::{Path, PathBuf};

use bazhen_fs_trust::open_beneath;

/// How much of a file tells whether it is text.
const START: u64 = 8 * 1024;

/// Reads the files of the folder served, which it finds once.
#[derive(Debug)]
pub struct FileReader {
    root: PathBuf,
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
