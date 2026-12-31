//! Reads a harness session's transcript for the line it can be resumed from, and from its end for
//! how full its context is, the harness judging each line. The path is a hook's to name, so what is
//! there is never trusted to be a file, nor to end.

use std::collections::HashSet;
use std::fs::File;
use std::io::ErrorKind;
use std::os::unix::fs::{FileExt as _, OpenOptionsExt as _};
use std::sync::Mutex;

use rustix::fs::OFlags;

/// How much is read at a time.
const CHUNK_BYTES: usize = 16 * 1024;
/// A session's first entry is among its transcript's first few lines, in a resumed one too, which
/// appends; each metadata line ahead of it is a few hundred bytes. A line still open here that is
/// half this long is no metadata but an entry holding a large paste, such as an image.
const LIMIT_BYTES: usize = 1024 * 1024;

/// Reads transcripts, saying once for each path why one can't be read.
pub(crate) struct TranscriptReader {
    chunk_bytes: usize,
    /// How much is read at a time from the end back.
    back_bytes: usize,
    limit_bytes: usize,
    warn: Box<dyn Fn(&str) + Send + Sync>,
    warned: Mutex<HashSet<String>>,
}

impl std::fmt::Debug for TranscriptReader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TranscriptReader")
            .field("chunk_bytes", &self.chunk_bytes)
            .field("limit_bytes", &self.limit_bytes)
            .finish_non_exhaustive()
    }
}

impl TranscriptReader {
    pub(crate) fn new(warn: Box<dyn Fn(&str) + Send + Sync>) -> Self {
        Self::with_limits(warn, CHUNK_BYTES, LIMIT_BYTES)
    }

    fn with_limits(
        warn: Box<dyn Fn(&str) + Send + Sync>,
        chunk_bytes: usize,
        limit_bytes: usize,
    ) -> Self {
        Self {
            chunk_bytes: chunk_bytes.max(1),
            back_bytes: chunk_bytes.max(1).saturating_mul(4),
            limit_bytes,
            warn,
            warned: Mutex::default(),
        }
    }

    /// Whether `line` says one of the transcript's complete lines, read in order, is the one
    /// looked for. A line still without its newline may be mid-write and is not judged, unless it
    /// runs on past half the limit. A path that can't be read holds none; why is said once for
    /// each path, but for a file not there yet, which is how every session starts.
    pub(crate) fn scan(&self, path: &str, line: &mut dyn FnMut(&str) -> bool) -> bool {
        let read = regular(path).and_then(|file| file.map_or(Ok(false), |f| self.holds(&f, line)));
        read.unwrap_or_else(|err| {
            self.unreadable(path, "its session isn't offered to resume", &err)
        })
    }

    /// Whether `line` says one of the transcript's complete lines, read from the last back, is the
    /// one looked for. A line the limit cuts isn't judged. Why a path can't be read is said as
    /// [`Self::scan`] says it.
    pub(crate) fn scan_back(&self, path: &str, line: &mut dyn FnMut(&str) -> bool) -> bool {
        let read = regular(path).and_then(|file| file.map_or(Ok(false), |f| self.back(&f, line)));
        read.unwrap_or_else(|err| {
            self.unreadable(path, "how full its agent's memory is isn't known", &err)
        })
    }

    fn back(&self, file: &File, line: &mut dyn FnMut(&str) -> bool) -> std::io::Result<bool> {
        let mut at = file.metadata()?.len();
        let floor = at.saturating_sub(u64::try_from(self.limit_bytes).unwrap_or(u64::MAX));
        let most = u64::try_from(self.back_bytes).unwrap_or(u64::MAX);
        // What is read of the line whose start isn't yet, and whether that line has its end: what
        // follows the last newline may be mid-write.
        let mut open: Vec<u8> = Vec::new();
        let mut ended = false;
        while at > floor {
            let from = at.saturating_sub(most).max(floor);
            let mut chunk = vec![0; usize::try_from(at - from).unwrap_or(self.back_bytes)];
            file.read_exact_at(&mut chunk, from)?;
            at = from;
            while let Some(newline) = chunk.iter().rposition(|&b| b == b'\n') {
                let mut whole = chunk.split_off(newline);
                whole.append(&mut open);
                if ended && line(&String::from_utf8_lossy(whole.get(1..).unwrap_or_default())) {
                    return Ok(true);
                }
                ended = true;
            }
            chunk.append(&mut open);
            open = chunk;
        }
        Ok(at == 0 && ended && line(&String::from_utf8_lossy(&open)))
    }

    fn holds(&self, file: &File, line: &mut dyn FnMut(&str) -> bool) -> std::io::Result<bool> {
        let mut chunk = vec![0; self.chunk_bytes];
        let mut open: Vec<u8> = Vec::new();
        let mut read = 0;
        while read < self.limit_bytes {
            let want = self.chunk_bytes.min(self.limit_bytes - read);
            let into = chunk.get_mut(..want).unwrap_or_default();
            let n = file.read_at(into, u64::try_from(read).unwrap_or(u64::MAX))?;
            if n == 0 {
                return Ok(false);
            }
            read += n;
            let mut bytes = into.get(..n).unwrap_or_default();
            while let Some(end) = bytes.iter().position(|&b| b == b'\n') {
                let (rest, after) = bytes.split_at(end);
                let judged = if open.is_empty() {
                    line(&String::from_utf8_lossy(rest))
                } else {
                    open.extend_from_slice(rest);
                    let whole = line(&String::from_utf8_lossy(&open));
                    open.clear();
                    whole
                };
                if judged {
                    return Ok(true);
                }
                bytes = after.get(1..).unwrap_or_default();
            }
            open.extend_from_slice(bytes);
        }
        Ok(open.len() >= self.limit_bytes / 2)
    }

    /// Says once of each path, and of each thing that comes `so` of it, why it can't be read.
    fn unreadable(&self, path: &str, so: &str, why: &std::io::Error) -> bool {
        let said = format!("the transcript {path} can't be read, so {so}: {why}");
        let first = self
            .warned
            .lock()
            .map_or(true, |mut warned| warned.insert(format!("{so} {path}")));
        if first {
            (self.warn)(&said);
        }
        false
    }
}

/// The regular file at `path`; none for one not there yet.
fn regular(path: &str) -> std::io::Result<Option<File>> {
    // A FIFO there mustn't block the daemon, nor a terminal become the controlling terminal of the
    // session the daemon leads.
    let flags = (OFlags::NONBLOCK | OFlags::NOCTTY).bits().cast_signed();
    let opened = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(flags)
        .open(path);
    let file = match opened {
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        opened => opened?,
    };
    if file.metadata()?.is_file() {
        Ok(Some(file))
    } else {
        Err(std::io::Error::other("it isn't a regular file"))
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;
    use std::path::Path;
    use std::sync::Arc;

    use super::*;
    use crate::agents_testing::TempDir;

    const METADATA: [&str; 3] = [
        r#"{"type":"mode","mode":"normal"}"#,
        r#"{"type":"permission-mode","permissionMode":"default"}"#,
        r#"{"type":"atis-latch","atis":""}"#,
    ];
    const USER: &str = r#"{"type":"user","message":{"role":"user","content":"hello"}}"#;

    /// The line looked for, as a harness would judge it.
    fn is_user(line: &str) -> bool {
        line == USER
    }

    struct Reader {
        reader: TranscriptReader,
        warnings: Arc<Mutex<Vec<String>>>,
    }

    impl Reader {
        fn holds(&self, path: &Path) -> bool {
            self.reader.scan(path.to_str().unwrap(), &mut is_user)
        }

        fn warnings(&self) -> Vec<String> {
            self.warnings.lock().unwrap().clone()
        }
    }

    fn reader_with(chunk_bytes: usize, limit_bytes: usize) -> Reader {
        let warnings = Arc::new(Mutex::new(Vec::new()));
        let said = Arc::clone(&warnings);
        let warn = Box::new(move |m: &str| said.lock().unwrap().push(m.to_owned()));
        Reader {
            reader: TranscriptReader::with_limits(warn, chunk_bytes, limit_bytes),
            warnings,
        }
    }

    fn reader() -> Reader {
        reader_with(CHUNK_BYTES, LIMIT_BYTES)
    }

    fn transcript(dir: &TempDir, text: &str) -> std::path::PathBuf {
        let path = dir.path().join("session.jsonl");
        std::fs::write(&path, text).unwrap();
        path
    }

    fn lines(dir: &TempDir, lines: &[&str]) -> std::path::PathBuf {
        transcript(
            dir,
            &lines.iter().flat_map(|l| [*l, "\n"]).collect::<String>(),
        )
    }

    #[test]
    fn holds_one_from_the_first_line_the_harness_resumes_from_and_none_before_it() {
        let [before, after] = [TempDir::new("transcript"), TempDir::new("transcript")];
        let r = reader();
        assert_eq!(
            [
                r.holds(&lines(&before, &METADATA)),
                r.holds(&lines(&after, &[METADATA[0], USER, METADATA[1]])),
            ],
            [false, true]
        );
    }

    #[test]
    fn holds_none_for_a_file_not_there_yet_and_says_nothing_of_it() {
        let dir = TempDir::new("transcript");
        let r = reader();
        assert!(!r.holds(&dir.path().join("missing.jsonl")));
        assert_eq!(r.warnings(), Vec::<String>::new());
    }

    #[test]
    fn holds_none_for_what_isnt_a_regular_file_at_once_for_a_fifo_and_says_so_once_per_path() {
        let dir = TempDir::new("transcript");
        let fifo = dir.path().join("fifo.jsonl");
        // mkfifo(1), not rustix's mkfifoat, which Apple's targets don't have.
        let made = std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap();
        assert!(made.success(), "mkfifo failed: {made}");
        let r = reader();
        assert_eq!(
            [r.holds(&fifo), r.holds(&fifo), r.holds(dir.path())],
            [false, false, false]
        );
        let said = |path: &Path| {
            format!(
                "the transcript {} can't be read, so its session isn't offered to resume: it \
                 isn't a regular file",
                path.display()
            )
        };
        assert_eq!(r.warnings(), [said(&fifo), said(dir.path())]);
    }

    #[test]
    fn holds_none_for_a_file_it_may_not_read_and_says_why() {
        let dir = TempDir::new("transcript");
        let path = lines(&dir, &[USER]);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
        let r = reader();
        assert!(!r.holds(&path));
        let warnings = r.warnings();
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(
            warnings.iter().all(|w| w.contains("Permission denied")),
            "{warnings:?}"
        );
    }

    #[test]
    fn finds_a_line_split_across_reads() {
        let dir = TempDir::new("transcript");
        let path = lines(&dir, &[METADATA[0], METADATA[1], METADATA[2], USER]);
        assert!(reader_with(7, LIMIT_BYTES).holds(&path));
    }

    #[test]
    fn reads_on_past_a_line_that_isnt_json() {
        let [with, without] = [TempDir::new("transcript"), TempDir::new("transcript")];
        let r = reader();
        assert_eq!(
            [
                r.holds(&lines(&with, &["{not json", USER])),
                r.holds(&lines(&without, &["{not json"])),
            ],
            [true, false]
        );
    }

    #[test]
    fn doesnt_judge_a_last_line_still_without_its_newline_which_may_be_mid_write() {
        let dir = TempDir::new("transcript");
        let path = transcript(&dir, &format!("{}\n{USER}", METADATA.join("\n")));
        assert!(!reader().holds(&path));
    }

    #[test]
    fn stops_at_its_limit_taking_a_line_still_open_there_for_an_entry_as_a_large_paste_is() {
        let [pasted, many] = [TempDir::new("transcript"), TempDir::new("transcript")];
        let head = METADATA.join("\n").len() + 1;
        let paste = format!(
            r#"{{"type":"user","message":{{"role":"user","content":"{}"}}}}"#,
            "x".repeat(4096)
        );
        let snapshot = r#"{"type":"file-history-snapshot","messageId":"m","snapshot":{}}"#;
        let mut padded = METADATA.to_vec();
        padded.extend([snapshot; 40]);
        padded.push(USER);
        let r = reader_with(256, head + 1024);
        assert_eq!(
            [
                r.holds(&lines(
                    &pasted,
                    &[METADATA[0], METADATA[1], METADATA[2], &paste]
                )),
                r.holds(&lines(&many, &padded)),
            ],
            [true, false]
        );
    }

    /// The lines `reader` hands on from the end of the transcript at `path`, up to `stop`, and what
    /// it answers.
    fn back(reader: &TranscriptReader, path: &Path, stop: Option<&str>) -> (Vec<String>, bool) {
        let mut handed = Vec::new();
        let found = reader.scan_back(path.to_str().unwrap(), &mut |line| {
            handed.push(line.to_owned());
            Some(line) == stop
        });
        (handed, found)
    }

    #[test]
    fn reads_back_from_the_last_line_to_the_one_looked_for_past_one_still_being_written() {
        let dir = TempDir::new("transcript-back");
        let path = transcript(&dir, "first\nsecond\nthird\nhalf a li");
        let read = |stop| back(&reader().reader, &path, stop);
        let owned = |lines: &[&str]| lines.iter().map(|&l| l.to_owned()).collect::<Vec<_>>();
        assert_eq!(
            [read(Some("second")), read(None)],
            [
                (owned(&["third", "second"]), true),
                (owned(&["third", "second", "first"]), false)
            ]
        );
    }

    #[test]
    fn reads_back_nothing_from_a_fifo_or_a_file_not_there_and_says_so_of_the_fifo_once() {
        let dir = TempDir::new("transcript-back");
        let fifo = dir.path().join("fifo.jsonl");
        let made = std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap();
        assert!(made.success(), "mkfifo failed: {made}");
        let r = reader();
        let missing = dir.path().join("missing.jsonl");
        let read = [&fifo, &fifo, &missing].map(|path| back(&r.reader, path, None));
        assert_eq!(read, [(vec![], false), (vec![], false), (vec![], false)]);
        let said = format!(
            "the transcript {} can't be read, so how full its agent's memory is isn't known: it \
             isn't a regular file",
            fifo.display()
        );
        assert_eq!(r.warnings(), [said]);
    }

    mod properties {
        use proptest::prelude::*;

        use super::*;

        /// The lines wholly within the last `limit` of `bytes`, the last first, worked out whole.
        fn expected_back(bytes: &[u8], limit: usize) -> Vec<String> {
            let from = bytes.len().saturating_sub(limit);
            let mut parts: Vec<&[u8]> = bytes.get(from..).unwrap().split(|&b| b == b'\n').collect();
            parts.pop();
            // One the limit may have cut.
            if from > 0 && !parts.is_empty() {
                parts.remove(0);
            }
            let text = |line: &&[u8]| String::from_utf8_lossy(line).into_owned();
            parts.iter().rev().map(text).collect()
        }

        /// What reading `bytes` with these limits hands on and answers, worked out whole: each
        /// line ended within the first `limit` bytes, and, once the limit is reached, whether
        /// the line still open there is half as long.
        fn expected(bytes: &[u8], limit: usize) -> (Vec<String>, bool) {
            let read = bytes.get(..limit.min(bytes.len())).unwrap();
            let mut parts: Vec<&[u8]> = read.split(|&b| b == b'\n').collect();
            let open = parts.pop().unwrap_or_default();
            let lines = parts
                .iter()
                .map(|l| String::from_utf8_lossy(l).into_owned())
                .collect();
            (lines, bytes.len() >= limit && open.len() >= limit / 2)
        }

        proptest! {
            #[test]
            fn hands_on_each_line_within_its_limit_of_the_end_last_first_whatever_its_reads_cut(
                bytes in proptest::collection::vec(
                    prop_oneof![Just(b'\n'), Just(b'a'), Just(0xff_u8), any::<u8>()],
                    0..600,
                ),
                chunk in 1_usize..64,
                limit in 1_usize..512,
            ) {
                let dir = TempDir::new("transcript-back-property");
                let path = dir.path().join("t.jsonl");
                std::fs::write(&path, &bytes).unwrap();
                let reader = TranscriptReader::with_limits(Box::new(|_| {}), chunk, limit);
                prop_assert_eq!(back(&reader, &path, None), (expected_back(&bytes, limit), false));
            }

            #[test]
            fn hands_on_each_line_ended_within_its_limit_whatever_its_reads_cut(
                bytes in proptest::collection::vec(
                    prop_oneof![Just(b'\n'), Just(b'a'), Just(0xff_u8), any::<u8>()],
                    0..600,
                ),
                chunk in 1_usize..64,
                limit in 1_usize..512,
            ) {
                let dir = TempDir::new("transcript-property");
                let path = dir.path().join("t.jsonl");
                std::fs::write(&path, &bytes).unwrap();
                let reader = TranscriptReader::with_limits(Box::new(|_| {}), chunk, limit);
                let mut handed = Vec::new();
                let holds = reader.scan(path.to_str().unwrap(), &mut |line| {
                    handed.push(line.to_owned());
                    false
                });
                prop_assert_eq!((handed, holds), expected(&bytes, limit));
            }
        }
    }
}
