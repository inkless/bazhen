//! What the CLI prints: the answer on stdout, diagnostics on stderr, each a line at a time. A
//! closed stdout, as a pipe into `head` leaves, ends the printing quietly, never in an error. A
//! tool call of the MCP server keeps the lines instead, in the order a terminal would show them.

use std::io::{self, Write};

#[derive(Default)]
pub(crate) struct Out {
    closed: bool,
    err_closed: bool,
    /// The lines kept instead of printed, stdout's and stderr's in the order they came.
    kept: Option<Vec<String>>,
}

/// The kept lines are what an agent or a mail said: it shows how many there are, never the text.
impl std::fmt::Debug for Out {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Out")
            .field("closed", &self.closed)
            .field("err_closed", &self.err_closed)
            .field("kept_lines", &self.kept.as_ref().map(Vec::len))
            .finish()
    }
}

impl Out {
    /// An `Out` that prints nothing and keeps every line.
    pub(crate) fn keeping() -> Self {
        Self {
            kept: Some(Vec::new()),
            ..Self::default()
        }
    }

    /// The lines kept, stdout's and stderr's in the order they came; none for one that prints.
    pub(crate) fn kept(self) -> Option<Vec<String>> {
        self.kept
    }

    /// `text` and a newline on stdout.
    pub(crate) fn line(&mut self, text: &str) {
        if let Some(kept) = &mut self.kept {
            kept.push(text.to_owned());
        } else if !self.closed && writeln!(io::stdout().lock(), "{text}").is_err() {
            self.closed = true;
        }
    }

    /// Asks `question` on stdout and waits for a line on stdin: whether it is a yes, as an empty one
    /// is. An input that ends, and any other word, is a no.
    pub(crate) fn is_yes(&mut self, question: &str) -> bool {
        self.answer(question)
            .is_some_and(|answer| matches!(answer.as_str(), "" | "y" | "yes"))
    }

    /// The same for what may cost something: only a yes is one, an empty line is a no.
    pub(crate) fn is_yes_in_words(&mut self, question: &str) -> bool {
        self.answer(question)
            .is_some_and(|answer| matches!(answer.as_str(), "y" | "yes"))
    }

    /// The line that answers `question`, in small letters; none where the input ends.
    fn answer(&mut self, question: &str) -> Option<String> {
        let mut stdout = io::stdout().lock();
        if write!(stdout, "{question}")
            .and_then(|()| stdout.flush())
            .is_err()
        {
            self.closed = true;
            return None;
        }
        drop(stdout);
        let mut answer = String::new();
        let read = io::stdin().read_line(&mut answer).ok()?;
        (read > 0).then(|| answer.trim().to_lowercase())
    }

    /// Whether stdout was found closed: no one reads what is printed now.
    pub(crate) fn closed(&self) -> bool {
        self.closed
    }

    /// `text` and a newline on stderr; a stderr no one reads is no reason to fail either.
    pub(crate) fn err(&mut self, text: &str) {
        if let Some(kept) = &mut self.kept {
            kept.push(text.to_owned());
        } else if !self.err_closed && writeln!(io::stderr().lock(), "{text}").is_err() {
            self.err_closed = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Out;
    use crate::redaction::hides_the_secret;

    #[test]
    fn kept_lines_show_how_many_there_are_but_never_the_text() {
        let mut out = Out::keeping();
        out.line("a mail saying s3cret");
        out.err("an agent saying s3cret");
        hides_the_secret(&out, &["kept_lines: Some(2)"]);
    }

    #[test]
    fn an_out_that_prints_shows_no_kept_lines() {
        hides_the_secret(&Out::default(), &["kept_lines: None"]);
    }
}
