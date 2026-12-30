//! Getting a release: its checksums, then its archive, compared with them as it comes, then its files
//! put in place as `put` does with any others. It waits for all of it, so it is a command's, not the
//! daemon's. Nothing that counts is changed before the last step.

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead as _, BufReader, ErrorKind, Read, Write};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::Path;
use std::process::{Command, Stdio};

use bazhen_client::layout::INSTALL_FILE;
use bazhen_client::sha256::{Sha256, hex};
use bazhen_protocol::latest::{Latest, Released, Unusable};
use flate2::bufread::GzDecoder;

use crate::Failed;
use crate::places::{PART, UNPACKED};
use crate::put::{Install, Put, beside};
use crate::release::{Asking, Got, NOT_GIVEN, Source, Unheard, archive_name, folder_name};
use crate::sums::sum_of;
use crate::unpack::{Entry, Unfit, unpack};

/// How much of an answer is held at once.
const PIECE: usize = 64 * 1024;
/// How much of an answer that is too long is still read, so that curl comes to say what it was: an
/// error's page may be longer than the file may be.
const READ_ON: u64 = 1024 * 1024;
/// The most of what curl says beside the file: a status and an address.
const SAID_MAX: u64 = 16 * 1024;

/// Why a release wasn't got. Nothing that counts is changed then.
#[derive(Debug, thiserror::Error)]
pub enum NotGot {
    #[error(transparent)]
    Unheard(#[from] Unheard),
    #[error("the release doesn't say what {0} has to be")]
    NoSum(String),
    #[error("{0} came damaged: it isn't what the release says it is")]
    Differs(String),
    #[error(transparent)]
    Unfit(#[from] Unfit),
    #[error(transparent)]
    Failed(#[from] Failed),
}

/// Asks `source` for `latest.json`.
///
/// # Errors
///
/// Why there is no answer.
pub fn latest(source: &Source) -> Result<Latest, NotGot> {
    let file = small(source.latest())?;
    Ok(Latest::read(&file).map_err(Unheard::Unusable)?)
}

impl Install<'_> {
    /// Has the release `version` for `system` there, from `source`, whole. Where it is so already nothing
    /// is asked. It isn't in use before [`Install::turn`], unless it was: a damaged one in use is mended
    /// in its place.
    ///
    /// # Errors
    ///
    /// [`NotGot`]; what was there is then as it was, and nothing half made is left.
    pub fn fetch(&self, source: &Source, version: Released, system: &str) -> Result<Put, NotGot> {
        let name = version.to_string();
        if self.is_whole(&name) {
            return Ok(Put::Same);
        }
        let folder = self.places.root.join(&name);
        let (part, unpacked) = (beside(&folder, PART), beside(&folder, UNPACKED));
        let files = got(source, version, system, &part)
            .and_then(|()| unzipped(&part, &unpacked, &folder_name(version, system)));
        // Before the files are copied, which gives back its room.
        let _ = fs::remove_file(&part);
        let put = files.and_then(|files| {
            // Who installed it is written anew.
            let files = files.iter().map(String::as_str);
            let files: Vec<_> = files.filter(|file| *file != INSTALL_FILE).collect();
            Ok(self.put_files(&unpacked, &files, &name)?)
        });
        let _ = fs::remove_dir_all(&unpacked);
        put
    }
}

/// Gets the archive of `version` into the file `part`, once it is what the release says it is.
fn got(source: &Source, version: Released, system: &str, part: &Path) -> Result<(), NotGot> {
    let name = archive_name(version, system);
    // Before the archive, which is far bigger.
    let sums = small(source.sums(version))?;
    let Some(sum) = sum_of(&sums, &name) else {
        return Err(NotGot::NoSum(name));
    };
    let came = brought(source.archive(version, system), || Hashed::at(part));
    let came = came.map_err(|why| why.at(part))?;
    if hex(&came.hash.finish()) == sum {
        Ok(())
    } else {
        Err(NotGot::Differs(name))
    }
}

/// Unpacks the archive `part`, whose files are in `folder`, to the new folder `to`, and names them.
fn unzipped(part: &Path, to: &Path, folder: &str) -> Result<Vec<String>, NotGot> {
    let archive = File::open(part).map_err(Failed::at(part))?;
    fs::create_dir(to).map_err(Failed::at(to))?;
    let fresh = |entry: &Entry| {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(if entry.runs { 0o755 } else { 0o644 })
            .open(to.join(&entry.name))
    };
    let mut zip = GzDecoder::new(BufReader::new(archive));
    let names = unpack(&mut zip, folder, fresh).map_err(|why| match why {
        Unfit::Unwritten { name, why } => Failed::at(to.join(name))(why).into(),
        why => NotGot::from(why),
    })?;
    // Other programs read what is zipped after it too, so they would see other files than these.
    let mut after = zip.into_inner();
    if after.fill_buf().map_err(Unfit::Unread)?.is_empty() {
        Ok(names)
    } else {
        Err(Unfit::Odd("something comes after its files").into())
    }
}

/// A file that is written, with its SHA-256.
struct Hashed {
    file: File,
    hash: Sha256,
}

impl Hashed {
    fn at(path: &Path) -> io::Result<Self> {
        let file = File::create(path)?;
        Ok(Self {
            file,
            hash: Sha256::new(),
        })
    }
}

impl Write for Hashed {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let written = self.file.write(bytes)?;
        self.hash.update(bytes.get(..written).unwrap_or_default());
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

/// Why nothing was brought.
#[derive(Debug)]
enum Unbrought {
    Unheard(Unheard),
    /// What came couldn't be written.
    Unwritten(io::Error),
}

impl Unbrought {
    /// It, of the file `path`.
    fn at(self, path: &Path) -> NotGot {
        match self {
            Self::Unheard(why) => why.into(),
            Self::Unwritten(why) => Failed::at(path)(why).into(),
        }
    }
}

/// The few kilobytes that `asking` asks for.
fn small(asking: Asking) -> Result<Vec<u8>, NotGot> {
    brought(asking, || Ok(Vec::new())).map_err(|why| why.at(Path::new("")))
}

/// Asks, and asks again wherever it is sent on to, writing each answer to a new `fresh`: the last one.
fn brought<W: Write>(
    mut asking: Asking,
    mut fresh: impl FnMut() -> io::Result<W>,
) -> Result<W, Unbrought> {
    loop {
        let mut to = fresh().map_err(Unbrought::Unwritten)?;
        match asked(&mut asking, &mut to)? {
            Got::File => return Ok(to),
            Got::SentOn => {}
        }
    }
}

/// What runs curl for `asking`.
fn command(asking: &Asking) -> Command {
    let line = asking.argv();
    let mut args = line.iter();
    let mut command = Command::new(args.next().map_or("curl", String::as_str));
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for name in NOT_GIVEN {
        command.env_remove(name);
    }
    command
}

/// Runs curl once, writing what it brings to `to`. Curl ends by itself, at the latest by its own time
/// limit, or as nobody reads what it brings any more; nothing here ends it.
fn asked(asking: &mut Asking, to: &mut impl Write) -> Result<Got, Unbrought> {
    let mut curl = command(asking).spawn().map_err(|why| {
        Unbrought::Unheard(match why.kind() {
            ErrorKind::NotFound => Unheard::NoCurl,
            _ => Unheard::NotRun,
        })
    })?;
    let (file, says) = (curl.stdout.take(), curl.stderr.take());
    // Side by side, so that neither holds up the other.
    let (kept, said) = std::thread::scope(|scope| {
        let said = scope.spawn(|| says.map_or_default(said));
        let kept = file.map_or(Ok(false), |file| kept(file, asking.most(), to));
        (kept, said.join().unwrap_or_default())
    });
    let ended = curl.wait();
    let is_too_long = kept.map_err(Unbrought::Unwritten)?;
    let code = ended.ok().and_then(|status| status.code());
    match asking.answer(code, &said) {
        // It ended as nobody read on, or an old one never saw how long it was.
        Ok(Got::File) | Err(Unheard::NotRun | Unheard::NotReached(_)) if is_too_long => {
            Err(Unheard::Unusable(Unusable::TooBig))
        }
        answer => answer,
    }
    .map_err(Unbrought::Unheard)
}

/// Writes what `file` brings to `to`, `most` bytes at most, and says whether there was more.
fn kept(mut file: impl Read, most: u64, to: &mut impl Write) -> io::Result<bool> {
    let mut left = most;
    let mut held = vec![0; PIECE];
    loop {
        let read = match file.read(&mut held) {
            Err(why) if why.kind() == ErrorKind::Interrupted => continue,
            // A pipe that can't be read any more is one that ended: how curl did says the rest.
            Ok(0) | Err(_) => return Ok(false),
            Ok(read) => read,
        };
        let Some(rest) = left.checked_sub(u64::try_from(read).unwrap_or(u64::MAX)) else {
            let _ = io::copy(&mut file.take(READ_ON), &mut io::sink());
            return Ok(true);
        };
        to.write_all(held.get(..read).unwrap_or_default())?;
        left = rest;
    }
}

/// What curl says beside the file. It is read to its end, whatever its length.
fn said(mut says: impl Read) -> String {
    let mut held = Vec::new();
    let _ = says.by_ref().take(SAID_MAX).read_to_end(&mut held);
    let _ = io::copy(&mut says, &mut io::sink());
    String::from_utf8_lossy(&held).into_owned()
}

#[cfg(test)]
mod tests;
