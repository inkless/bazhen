//! The [`Reader`] falsify reads tests with: one `node scripts/test-calls.ts --serve`, started for
//! the run and asked one JSON line at a time, each answer read once per source.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{self, BufRead as _, BufReader, Write as _};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use crate::Unreadable;
use crate::calls::{
    Read, Reader, TestCall, TestLiterals, calls_answer, calls_request, literals_answer,
    literals_request,
};

/// The server's pipes, and the answers it has given.
#[derive(Debug)]
struct Pipes {
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
    calls: HashMap<String, Read<Vec<TestCall>>>,
    literals: HashMap<(String, String), Read<TestLiterals>>,
}

/// A running `--serve`, which ends when this is dropped: its stdin closes, so it reads to its
/// end and exits, and is waited for.
#[derive(Debug)]
pub struct Served {
    child: Child,
    pipes: RefCell<Pipes>,
}

impl Served {
    /// Starts `command`, a `--serve`, its stdin and stdout piped to this process.
    ///
    /// # Errors
    ///
    /// It couldn't be started.
    pub fn start(mut command: Command) -> io::Result<Self> {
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
                calls: HashMap::new(),
                literals: HashMap::new(),
            }),
        })
    }

    /// The answer line to `request`, which ends at its one newline.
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
        let mut line = String::new();
        if pipes.stdout.read_line(&mut line).map_err(gone)? == 0 {
            return Err(Unreadable::NoAnswer("it exited".to_owned()));
        }
        Ok(line)
    }
}

impl Reader for Served {
    fn calls(&self, source: &str) -> Result<Read<Vec<TestCall>>, Unreadable> {
        let mut pipes = self.pipes.borrow_mut();
        if let Some(found) = pipes.calls.get(source) {
            return Ok(found.clone());
        }
        let found = calls_answer(&Self::ask(&mut pipes, &calls_request(source))?)?;
        pipes.calls.insert(source.to_owned(), found.clone());
        Ok(found)
    }

    fn literals(&self, source: &str, title: &str) -> Result<Read<TestLiterals>, Unreadable> {
        let mut pipes = self.pipes.borrow_mut();
        let key = (source.to_owned(), title.to_owned());
        if let Some(found) = pipes.literals.get(&key) {
            return Ok(found.clone());
        }
        let found = literals_answer(&Self::ask(&mut pipes, &literals_request(source, title))?)?;
        pipes.literals.insert(key, found.clone());
        Ok(found)
    }
}

impl Drop for Served {
    fn drop(&mut self) {
        // Its input ends, so it does.
        drop(self.pipes.get_mut().stdin.take());
        // Nothing is left to do with a server that can't be waited for.
        let _ = self.child.wait();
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
        Served::start(command)
    }

    #[test]
    fn asks_each_source_once_and_reads_each_answer_to_its_newline()
    -> Result<(), Box<dyn std::error::Error>> {
        let server = served(&[
            r#"{"ok":[{"title":"a b","titleTokens":"[]","body":"[]"}]}"#,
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
                Err("scripts/test-calls.ts --serve gave no answer: it exited".to_owned()),
            )
        );
        Ok(())
    }
}
