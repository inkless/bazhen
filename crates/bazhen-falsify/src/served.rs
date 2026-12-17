//! The [`Reader`] falsify reads tests with: one `node scripts/falsify-serve.ts --serve`, started
//! for the run and asked one JSON line at a time, each request asked once.
//!
//! falsify signals nothing, so it can't end a server that hangs: it waits a bounded time for each
//! answer, and for the server to exit, and the caller runs the server under capped, whose time cap
//! ends one that never does.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::io::{self, BufRead as _, BufReader, Write as _};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;

use crate::Unreadable;
use crate::calls::{
    ChangedCase, FileRefs, NewTests, Read, Reader, Side, TestCall, TestLiterals, bool_answer,
    calls_answer, calls_request, changes_code_request, corpus_cases_answer, corpus_cases_request,
    exports_answer, exports_request, fails_test_request, listing_answer, listing_request,
    literals_answer, literals_request, manifest_names_answer, manifest_names_request,
    new_tests_answer, new_tests_request, refs_answer, refs_request, report_answer, report_request,
};
use crate::new_tests::FileSides;
use crate::report::{Listing, RunReport};

/// The longest falsify waits for one answer: the server reads a test file in milliseconds, and
/// gives its first answer once node has started, in seconds.
pub const ANSWER_WAIT: Duration = Duration::from_secs(60);
/// How long a server whose input has closed has to exit before falsify stops waiting for it.
const EXIT_WAIT: Duration = Duration::from_secs(5);
const EXIT_POLL: Duration = Duration::from_millis(20);

/// The server's pipes, and the answers it has given.
#[derive(Debug)]
struct Pipes {
    /// `None` once closed, or given up on when it didn't answer.
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
    /// Each answer line, by its request line.
    answers: HashMap<String, String>,
    answer_wait: Duration,
}

/// A running `--serve`, which ends when this is dropped: its stdin closes, so it reads to its
/// end and exits, and is waited for.
#[derive(Debug)]
pub struct Served {
    child: Child,
    pipes: RefCell<Pipes>,
}

impl Served {
    /// Starts `command`, a `--serve`, its stdin and stdout piped to this process, waiting at most
    /// `answer_wait` for each answer.
    ///
    /// # Errors
    ///
    /// It couldn't be started.
    pub fn start(mut command: Command, answer_wait: Duration) -> io::Result<Self> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let piped = child.stdin.take().zip(child.stdout.take());
        let Some((stdin, stdout)) = piped else {
            // Never so with both piped; reaped all the same.
            let _ = child.wait();
            return Err(io::Error::other("its pipes weren't opened"));
        };
        Ok(Self {
            child,
            pipes: RefCell::new(Pipes {
                stdin: Some(stdin),
                stdout: BufReader::new(stdout),
                answers: HashMap::new(),
                answer_wait,
            }),
        })
    }

    /// The answer line to `request`, which ends at its one newline. A server that gives none in
    /// its time is asked nothing more.
    fn ask(pipes: &mut Pipes, request: &str) -> Result<String, Unreadable> {
        let gone = |e: io::Error| {
            Unreadable::NoAnswer(if e.kind() == io::ErrorKind::BrokenPipe {
                "it exited".to_owned()
            } else {
                e.to_string()
            })
        };
        let stdin = pipes
            .stdin
            .as_mut()
            .ok_or_else(|| Unreadable::NoAnswer("its input is closed".to_owned()))?;
        writeln!(stdin, "{request}")
            .and_then(|()| stdin.flush())
            .map_err(gone)?;
        let deadline = Instant::now() + pipes.answer_wait;
        let mut line = Vec::new();
        loop {
            let buffered = pipes.stdout.buffer();
            if let Some(end) = buffered.iter().position(|b| *b == b'\n') {
                line.extend_from_slice(buffered.get(..=end).unwrap_or_default());
                pipes.stdout.consume(end + 1);
                break;
            }
            line.extend_from_slice(buffered);
            let taken = buffered.len();
            pipes.stdout.consume(taken);
            let left = deadline.saturating_duration_since(Instant::now());
            let wait = Timespec {
                tv_sec: i64::try_from(left.as_secs()).unwrap_or(i64::MAX),
                tv_nsec: i64::from(left.subsec_nanos()),
            };
            let mut fds = [PollFd::new(pipes.stdout.get_ref(), PollFlags::IN)];
            match poll(&mut fds, Some(&wait)) {
                // A signal falsify stops on; it stops once this step ends.
                Err(Errno::INTR) => continue,
                Err(e) => return Err(gone(e.into())),
                Ok(0) => {
                    pipes.stdin = None;
                    return Err(Unreadable::NoAnswer(format!(
                        "it gave none within {:?}",
                        pipes.answer_wait
                    )));
                }
                Ok(_) => {}
            }
            if pipes.stdout.fill_buf().map_err(gone)?.is_empty() {
                return Err(Unreadable::NoAnswer("it exited".to_owned()));
            }
        }
        String::from_utf8(line)
            .map_err(|_| Unreadable::NoAnswer("its answer isn't UTF-8".to_owned()))
    }
}

impl Served {
    /// The answer line to `request`, asked now, as for a file a later run may write again.
    fn fresh(&self, request: &str) -> Result<String, Unreadable> {
        Self::ask(&mut self.pipes.borrow_mut(), request)
    }

    /// The answer line to `request`, asked once.
    fn answer(&self, request: &str) -> Result<String, Unreadable> {
        let mut pipes = self.pipes.borrow_mut();
        if let Some(found) = pipes.answers.get(request) {
            return Ok(found.clone());
        }
        let found = Self::ask(&mut pipes, request)?;
        pipes.answers.insert(request.to_owned(), found.clone());
        Ok(found)
    }
}

impl Reader for Served {
    fn calls(&self, source: &str) -> Result<Read<Vec<TestCall>>, Unreadable> {
        calls_answer(&self.answer(&calls_request(source))?)
    }

    fn literals(&self, source: &str, title: &str) -> Result<Read<TestLiterals>, Unreadable> {
        literals_answer(&self.answer(&literals_request(source, title))?)
    }

    fn new_tests(&self, base: Option<&str>, head: &str) -> Result<Read<NewTests>, Unreadable> {
        new_tests_answer(&self.answer(&new_tests_request(base, head))?)
    }

    fn fails_test(&self, source: &str, title: &str) -> Result<bool, Unreadable> {
        bool_answer(&self.answer(&fails_test_request(source, title))?)
    }

    fn changes_code(&self, before: &str, after: &str) -> Result<bool, Unreadable> {
        bool_answer(&self.answer(&changes_code_request(before, after))?)
    }

    fn refs(&self, path: &str, source: &str) -> Result<FileRefs, Unreadable> {
        refs_answer(&self.answer(&refs_request(path, source))?)
    }

    fn exports(
        &self,
        manifests: &[(String, String)],
    ) -> Result<Read<BTreeMap<String, String>>, Unreadable> {
        exports_answer(&self.answer(&exports_request(manifests))?)
    }

    fn manifest_names(&self, manifest: &str) -> Result<Vec<String>, Unreadable> {
        manifest_names_answer(&self.answer(&manifest_names_request(manifest))?)
    }

    fn corpus_cases(
        &self,
        base: &BTreeMap<String, String>,
        head: &BTreeMap<String, String>,
        olds: &BTreeMap<String, FileSides>,
    ) -> Result<Result<Vec<ChangedCase>, (Side, String)>, Unreadable> {
        corpus_cases_answer(&self.answer(&corpus_cases_request(base, head, olds))?)
    }

    fn report(&self, report: &str, records: &str) -> Result<RunReport, Unreadable> {
        report_answer(&self.fresh(&report_request(report, records))?)
    }

    fn listing(&self, listing: &str, roots: &[&str]) -> Result<Listing, Unreadable> {
        listing_answer(&self.fresh(&listing_request(listing, roots))?)
    }
}

impl Drop for Served {
    fn drop(&mut self) {
        // Its input ends, so it does.
        drop(self.pipes.get_mut().stdin.take());
        let deadline = Instant::now() + EXIT_WAIT;
        // An error is a server that can't be waited for, which leaves nothing to do.
        while matches!(self.child.try_wait(), Ok(None)) {
            if Instant::now() >= deadline {
                // Left to the time cap of the capped it runs under.
                return;
            }
            thread::sleep(EXIT_POLL);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A server that answers each request line with the next of `answers`, then exits.
    fn served(answers: &[&str]) -> io::Result<Served> {
        let mut command = Command::new("sh");
        command.arg("-c").arg(
            "for answer in \"$@\"; do IFS= read -r line || exit 0; printf '%s\\n' \"$answer\"; \
             done",
        );
        command.arg("sh").args(answers);
        Served::start(command, ANSWER_WAIT)
    }

    #[test]
    fn asks_each_source_once_and_reads_each_answer_to_its_newline()
    -> Result<(), Box<dyn std::error::Error>> {
        let server = served(&[
            r#"{"ok":[{"title":"a b","titleTokens":"[]","body":"[]","lines":[1,1]}]}"#,
            r#"{"unreadable":"an unterminated literal at offset 3"}"#,
        ])?;
        let first = server.calls("a")?;
        let again = server.calls("a")?;
        let other = server.calls("b")?;
        let gone = server.calls("c").map_err(|e| e.to_string());
        let titles = |read: Read<Vec<TestCall>>| {
            read.map(|c| c.into_iter().map(|t| t.title).collect::<Vec<_>>())
        };
        assert_eq!(
            (titles(first), titles(again), titles(other), gone),
            (
                Ok(vec![Some("a\u{2028}b".to_owned())]),
                Ok(vec![Some("a\u{2028}b".to_owned())]),
                Err("an unterminated literal at offset 3".to_owned()),
                Err("scripts/falsify-serve.ts --serve gave no answer: it exited".to_owned()),
            )
        );
        Ok(())
    }

    #[test]
    fn gives_up_on_a_server_that_does_not_answer_in_its_time_and_asks_it_nothing_more()
    -> io::Result<()> {
        let mut command = Command::new("sh");
        // Reads the request, then waits for input that comes only as its input closes.
        command
            .arg("-c")
            .arg("IFS= read -r line; IFS= read -r line; exit 0");
        let server = Served::start(command, Duration::from_millis(200))?;
        let started = Instant::now();
        let asked = [server.calls("a"), server.calls("b")].map(|r| r.map_err(|e| e.to_string()));
        assert_eq!(
            (asked, started.elapsed() < Duration::from_secs(5)),
            (
                [
                    Err(
                        "scripts/falsify-serve.ts --serve gave no answer: it gave none within 200ms"
                            .to_owned()
                    ),
                    Err(
                        "scripts/falsify-serve.ts --serve gave no answer: its input is closed"
                            .to_owned()
                    ),
                ],
                true
            )
        );
        Ok(())
    }
}
