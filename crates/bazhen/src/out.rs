//! What the CLI prints: the answer on stdout, diagnostics on stderr, each a line at a time. A
//! closed stdout, as a pipe into `head` leaves, ends the printing quietly, never in an error. A
//! tool call of the MCP server keeps the lines instead, in the order a terminal would show them.

use std::io::{self, Write};

#[derive(Debug, Default)]
pub(crate) struct Out {
    closed: bool,
    err_closed: bool,
    /// The lines kept instead of printed, stdout's and stderr's in the order they came.
    kept: Option<Vec<String>>,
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
