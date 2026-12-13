//! The key probe (`tests/support/key-probe.ts`), run as a terminal's program, and the log it
//! keeps of the input it was given.

use std::fs;
use std::io;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use super::Res;

/// The key probe, which `node` runs as it is.
pub(crate) const KEY_PROBE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tests/support/key-probe.ts"
);

/// What the probe prints once it reads its input raw.
pub(crate) const PROBE_READY: &str = "key-probe ready";

/// One chunk of input the probe was given: when, in ms since the epoch, and its bytes.
#[derive(Debug)]
struct Chunk {
    at: u128,
    bytes: Vec<u8>,
}

/// The log the probe keeps at its path, a line for each chunk: `<epoch ms> <hex bytes>`.
#[derive(Debug, Clone)]
pub(crate) struct KeyLog(PathBuf);

impl KeyLog {
    pub(crate) fn at(path: PathBuf) -> Self {
        Self(path)
    }

    /// The path to give the probe.
    pub(crate) fn path(&self) -> String {
        self.0.display().to_string()
    }

    /// Every chunk logged so far, oldest first: none before the probe has logged any. A line
    /// still being written is left for the next read.
    fn chunks(&self) -> Res<Vec<Chunk>> {
        let text = match fs::read_to_string(&self.0) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e.into()),
        };
        let whole = text
            .rfind('\n')
            .and_then(|end| text.get(..end))
            .unwrap_or_default();
        whole.lines().map(chunk).collect()
    }

    /// How many chunks are logged now: a mark to read what comes after.
    pub(crate) fn mark(&self) -> Res<usize> {
        Ok(self.chunks()?.len())
    }

    /// When the first chunk after the first `mark` whose bytes satisfy `matches` came, if one has.
    pub(crate) fn first_at(
        &self,
        mark: usize,
        matches: impl Fn(&[u8]) -> bool,
    ) -> Res<Option<u128>> {
        Ok(self
            .chunks()?
            .into_iter()
            .skip(mark)
            .find(|c| matches(&c.bytes))
            .map(|c| c.at))
    }

    /// When the first chunk after the first `mark` that `skip` doesn't pass over came, and its
    /// bytes, if one has.
    pub(crate) fn first_after(
        &self,
        mark: usize,
        skip: impl Fn(&[u8]) -> bool,
    ) -> Res<Option<(u128, Vec<u8>)>> {
        Ok(self
            .chunks()?
            .into_iter()
            .skip(mark)
            .find(|c| !skip(&c.bytes))
            .map(|c| (c.at, c.bytes)))
    }

    /// The input given after the first `mark` chunks, as one string.
    pub(crate) fn after(&self, mark: usize) -> Res<String> {
        let bytes: Vec<u8> = self
            .chunks()?
            .into_iter()
            .skip(mark)
            .flat_map(|c| c.bytes)
            .collect();
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }
}

fn chunk(line: &str) -> Res<Chunk> {
    let (at, hex) = line
        .split_once(' ')
        .ok_or_else(|| format!("a key log line with no input: {line:?}"))?;
    let bytes = (0..hex.len())
        .step_by(2)
        .map(|i| {
            hex.get(i..i + 2)
                .and_then(|pair| u8::from_str_radix(pair, 16).ok())
                .ok_or_else(|| format!("a key log line not in hex: {line:?}"))
        })
        .collect::<Result<_, _>>()?;
    Ok(Chunk {
        at: at.parse()?,
        bytes,
    })
}

/// Now, in ms since the epoch, as the probe stamps each chunk.
pub(crate) fn now_ms() -> Res<u128> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis())
}
