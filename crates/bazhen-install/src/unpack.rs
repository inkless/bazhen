//! Reading a release's archive, once it is unzipped: a tar of the six files that
//! scripts/release-archive.ts puts in one, and of what a later release may have beside them, each a
//! plain file in one folder. Whatever else a tar may hold, as a link, a folder or a path that leads
//! elsewhere, is refused, so a file is only ever written by a plain name of its own.

use std::io::{self, Read, Write};

use bazhen_client::layout::INSTALL_FILE;

use crate::places::{COPIED, is_plain};

const BLOCK: usize = 512;
/// The most files it has, and the most bytes they have together, some six times what they have today.
const FILES_MAX: usize = 32;
const BYTES_MAX: u64 = 1024 * 1024 * 1024;
/// How much of a file is held at once.
const PIECE: usize = 64 * 1024;
/// The format, with its version.
const USTAR: &[u8] = b"ustar\x0000";

/// Why an archive wasn't unpacked.
#[derive(Debug, thiserror::Error)]
pub enum Unfit {
    /// It breaks off, or can't be unzipped.
    #[error("the archive can't be read: {0}")]
    Unread(io::Error),
    #[error("the archive isn't one of Bazhen's: {0}")]
    Odd(&'static str),
    #[error("{name} can't be written: {why}")]
    Unwritten { name: String, why: io::Error },
}

/// A file of an archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// A plain name, in the archive's one folder.
    pub name: String,
    pub size: u64,
    /// Whether it is marked as one to be run. Nothing else of its mode counts.
    pub runs: bool,
}

/// Reads `tar`, whose files are all in `folder`, writes each to what `open` gives for it, and says
/// their names: `install.json`, the five an install copies, and a later release's own.
///
/// # Errors
///
/// [`Unfit`], at the first thing that is wrong; what was written by then counts for nothing.
pub fn unpack<W: Write>(
    tar: &mut impl Read,
    folder: &str,
    mut open: impl FnMut(&Entry) -> io::Result<W>,
) -> Result<Vec<String>, Unfit> {
    let mut names: Vec<String> = Vec::new();
    let mut room = BYTES_MAX;
    while let Some(entry) = next_entry(tar, folder)? {
        if names.contains(&entry.name) {
            return Err(Unfit::Odd("a file is in it twice"));
        }
        if names.len() == FILES_MAX {
            return Err(Unfit::Odd("it has too many files"));
        }
        let fits = room.checked_sub(entry.size);
        room = fits.ok_or(Unfit::Odd("its files are too big"))?;
        write(tar, &entry, open(&entry)).map_err(|why| match why {
            Unwritten::Tar(why) => Unfit::Unread(why),
            Unwritten::File(why) => Unfit::Unwritten {
                name: entry.name.clone(),
                why,
            },
        })?;
        names.push(entry.name);
    }
    let mut needed = COPIED.into_iter().chain([INSTALL_FILE]);
    if !needed.all(|name| names.iter().any(|own| own == name)) {
        return Err(Unfit::Odd("a file is missing in it"));
    }
    // To its very end, where the zip's own checksum is.
    let after = tar.take(1).read_to_end(&mut Vec::new());
    match after.map_err(Unfit::Unread)? {
        0 => Ok(names),
        _ => Err(Unfit::Odd("something comes after its files")),
    }
}

/// Which end of a copy failed.
enum Unwritten {
    Tar(io::Error),
    File(io::Error),
}

/// Writes what `tar` holds of `entry` to `to`, and reads on to the next header.
fn write(tar: &mut impl Read, entry: &Entry, to: io::Result<impl Write>) -> Result<(), Unwritten> {
    let mut to = to.map_err(Unwritten::File)?;
    let mut left = entry.size;
    let mut held = vec![0; PIECE];
    while left > 0 {
        let most = usize::try_from(left).map_or(PIECE, |left| left.min(PIECE));
        let piece = held.get_mut(..most).unwrap_or_default();
        tar.read_exact(piece).map_err(Unwritten::Tar)?;
        to.write_all(piece).map_err(Unwritten::File)?;
        left -= u64::try_from(most).unwrap_or(left);
    }
    to.flush().map_err(Unwritten::File)?;
    let over = usize::try_from(entry.size % BLOCK as u64).unwrap_or(0);
    let mut rest = [0; BLOCK];
    let rest = rest.get_mut(..(BLOCK - over) % BLOCK).unwrap_or_default();
    tar.read_exact(rest).map_err(Unwritten::Tar)
}

/// The next file of `tar`; none at its end, which is two empty blocks.
fn next_entry(tar: &mut impl Read, folder: &str) -> Result<Option<Entry>, Unfit> {
    let mut block = [0; BLOCK];
    tar.read_exact(&mut block).map_err(Unfit::Unread)?;
    if block != [0; BLOCK] {
        return entry(&block, folder).map(Some).map_err(Unfit::Odd);
    }
    tar.read_exact(&mut block).map_err(Unfit::Unread)?;
    if block == [0; BLOCK] {
        Ok(None)
    } else {
        Err(Unfit::Odd("it goes on after its end"))
    }
}

/// The file that the header `block` is of, or what is wrong with it.
fn entry(block: &[u8; BLOCK], folder: &str) -> Result<Entry, &'static str> {
    let field = |from: usize, length: usize| block.get(from..from + length).unwrap_or_default();
    let is_empty = |field: &[u8]| field.iter().all(|b| *b == 0);
    let sum: u64 = block.iter().map(|b| u64::from(*b)).sum();
    let own: u64 = field(148, 8).iter().map(|b| u64::from(*b)).sum();
    // It counts itself as eight spaces.
    if octal(field(148, 7)) != Some(sum - own + 8 * u64::from(b' ')) {
        return Err("a header is damaged");
    }
    if field(257, 8) != USTAR || !is_empty(field(345, 155)) {
        return Err("it is of another format");
    }
    if field(156, 1) != b"0" || !is_empty(field(157, 100)) {
        return Err("not everything in it is a plain file");
    }
    let path = field(0, 100).split(|b| *b == 0).next().unwrap_or_default();
    let ends = path.len() < 100 && is_empty(field(path.len(), 100 - path.len()));
    let name = std::str::from_utf8(path)
        .ok()
        .filter(|_| ends)
        .and_then(|path| path.strip_prefix(folder)?.strip_prefix('/'))
        .filter(|name| is_plain(name));
    Ok(Entry {
        name: name
            .ok_or("a file in it has a name that no release has")?
            .to_owned(),
        size: octal(field(124, 12)).ok_or("a file's size can't be read")?,
        runs: octal(field(100, 8)).ok_or("a file's mode can't be read")? & 0o100 != 0,
    })
}

/// The number `field` writes in octal digits, with a zero byte after them.
fn octal(field: &[u8]) -> Option<u64> {
    let (last, digits) = field.split_last()?;
    let is_number = *last == 0 && digits.iter().all(|b| (b'0'..=b'7').contains(b));
    let digits = std::str::from_utf8(digits).ok().filter(|_| is_number)?;
    u64::from_str_radix(digits, 8).ok()
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::testing::{Tar, archived};

    const FOLDER: &str = "bazhen-0.2.0-x86_64-unknown-linux-gnu";

    type Held = RefCell<Vec<(String, String)>>;

    /// A file that is kept with its name once it is whole.
    struct To<'a>(String, Vec<u8>, &'a Held);

    impl Write for To<'_> {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.1.write(bytes)
        }

        fn flush(&mut self) -> io::Result<()> {
            let held = String::from_utf8(self.1.clone()).unwrap();
            self.2.borrow_mut().push((self.0.clone(), held));
            Ok(())
        }
    }

    /// What is made of `tar`: each file with what it holds, in the archive's order, or why not.
    fn unpacked(tar: &[u8]) -> Result<Vec<(String, String)>, String> {
        let held = Held::default();
        unpack(&mut &*tar, FOLDER, |entry| {
            Ok(To(entry.name.clone(), Vec::new(), &held))
        })
        .map_err(|why| why.to_string())?;
        Ok(held.into_inner())
    }

    fn whole() -> Tar {
        archived(FOLDER, "a")
    }

    #[test]
    fn gives_each_file_with_what_it_holds() {
        let files = unpacked(&whole().bytes()).unwrap();
        let held: Vec<_> = files.iter().map(|(name, _)| name.as_str()).collect();
        let six = COPIED.into_iter().chain([INSTALL_FILE]);
        assert_eq!(held, six.collect::<Vec<_>>());
        assert_eq!(files[1].1, "bazhen-daemon a");
        // One that fills its last block to the end, and an empty one.
        let mut tar = whole();
        tar.files[0].1 = vec![b'x'; 2 * BLOCK];
        tar.files[1].1.clear();
        let files = unpacked(&tar.bytes()).unwrap();
        assert_eq!([files[0].1.len(), files[1].1.len()], [2 * BLOCK, 0]);
        assert_eq!(files[2].1, "bazhen-holder a");
    }

    #[test]
    fn reads_what_the_release_script_writes() {
        // Made with `tarred` of scripts/tar.ts.
        let files = unpacked(include_bytes!("../fuzz/seeds/unpack/whole")).unwrap();
        assert_eq!(files[3], ("bazhen-hook".to_owned(), "hook".to_owned()));
        assert_eq!(files[4].1, "{\"by\": \"archive\"}\n");
    }

    #[test]
    fn refuses_whatever_leads_elsewhere_or_is_no_plain_file() {
        let odd = |name: &str| {
            let mut tar = whole();
            name.clone_into(&mut tar.files[2].0);
            unpacked(&tar.bytes()).unwrap_err()
        };
        let other =
            "the archive isn't one of Bazhen's: a file in it has a name that no release has";
        for name in [
            "../../.profile",
            "/etc/passwd",
            "bazhen-holder",
            &format!("{FOLDER}/../bazhen-holder"),
            &format!("{FOLDER}/bazhen-holder/"),
            &format!("{FOLDER}/lib/more"),
            &format!("{FOLDER}/.profile"),
            &format!("{FOLDER}/.."),
            &format!("{FOLDER}/-rf"),
            &format!("{FOLDER}/Bazhen"),
            &format!("{FOLDER}/a b"),
            &format!("{FOLDER}/a\n"),
            &format!("{FOLDER}/"),
            &format!("{FOLDER}more/more"),
            FOLDER,
        ] {
            assert_eq!(odd(name), other, "{name}");
        }
        for (at, byte) in [
            (156, b'2'),
            (156, b'1'),
            (156, b'5'),
            (156, b'x'),
            (157, b'/'),
        ] {
            let mut tar = whole();
            tar.set = vec![(at, byte)];
            assert_eq!(
                unpacked(&tar.bytes()).unwrap_err(),
                "the archive isn't one of Bazhen's: not everything in it is a plain file"
            );
        }
        for at in [257, 263, 345] {
            let mut tar = whole();
            tar.set = vec![(at, b'x')];
            assert_eq!(
                unpacked(&tar.bytes()).unwrap_err(),
                "the archive isn't one of Bazhen's: it is of another format"
            );
        }
    }

    #[test]
    fn gives_a_later_releases_further_files_with_whether_they_are_run() {
        let mut tar = whole();
        for name in ["bazhen-more", "notes_2.txt"] {
            tar.files.push((format!("{FOLDER}/{name}"), b"x".to_vec()));
        }
        tar.unrun = vec!["notes_2.txt"];
        let mut runs = Vec::new();
        let names = unpack(&mut &*tar.bytes(), FOLDER, |entry| {
            runs.push(entry.runs);
            Ok(io::sink())
        });
        assert_eq!(names.unwrap()[6..], ["bazhen-more", "notes_2.txt"]);
        assert_eq!(runs[6..], [true, false]);
    }

    #[test]
    fn refuses_one_with_a_file_too_many_too_few_or_too_big() {
        let said = |change: fn(&mut Tar)| {
            let mut tar = whole();
            change(&mut tar);
            unpacked(&tar.bytes()).unwrap_err()
        };
        assert_eq!(
            [
                said(|tar| tar.files.push(tar.files[0].clone())),
                said(|tar| drop(tar.files.pop())),
                said(|tar| tar.size = Some(BYTES_MAX + 1)),
                said(|tar| {
                    let more = (0..=FILES_MAX - 6).map(|n| (format!("{FOLDER}/{n}"), vec![]));
                    tar.files.extend(more);
                }),
            ],
            [
                "the archive isn't one of Bazhen's: a file is in it twice",
                "the archive isn't one of Bazhen's: a file is missing in it",
                "the archive isn't one of Bazhen's: its files are too big",
                "the archive isn't one of Bazhen's: it has too many files",
            ]
        );
    }

    #[test]
    fn refuses_files_that_are_too_big_together_though_none_is_by_itself() {
        // Two files of zeros, each as big as fills whole blocks, and more than half of what there may be.
        let size = BYTES_MAX / 2 + BLOCK as u64;
        let mut tar = whole();
        tar.size = Some(size);
        let first = tar.bytes();
        tar.files.remove(0);
        let second = tar.bytes();
        let mut both = first[..BLOCK]
            .chain(io::repeat(0).take(size))
            .chain(&second[..BLOCK]);
        let mut opened = 0;
        let said = unpack(&mut both, FOLDER, |_| {
            opened += 1;
            Ok(io::sink())
        });
        assert_eq!(
            (said.unwrap_err().to_string().as_str(), opened),
            (
                "the archive isn't one of Bazhen's: its files are too big",
                1
            )
        );
    }

    #[test]
    fn refuses_one_that_is_damaged_cut_short_or_goes_on() {
        let whole = whole().bytes();
        let mut damaged = whole.clone();
        damaged[0] ^= 1;
        assert_eq!(
            unpacked(&damaged).unwrap_err(),
            "the archive isn't one of Bazhen's: a header is damaged"
        );
        for length in [0, 100, BLOCK + 3, 2 * BLOCK - 1, whole.len() - 1] {
            let why = unpacked(&whole[..length]).unwrap_err();
            assert!(
                why.starts_with("the archive can't be read: "),
                "{length}: {why}"
            );
        }
        assert_eq!(
            [&[0][..], &[0; BLOCK], &whole[..]]
                .map(|more| unpacked(&[&whole, more].concat()).unwrap_err()),
            ["the archive isn't one of Bazhen's: something comes after its files"; 3]
        );
    }

    #[test]
    fn says_which_file_cannot_be_written() {
        let why = unpack(&mut &*whole().bytes(), FOLDER, |entry| {
            if entry.name == "bazhen-hook" {
                Err(io::ErrorKind::StorageFull.into())
            } else {
                Ok(io::sink())
            }
        });
        let why = why.unwrap_err().to_string();
        assert!(why.starts_with("bazhen-hook can't be written: "), "{why}");
    }
}
