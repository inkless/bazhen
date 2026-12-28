//! What a command run over ssh printed, as the lines it meant for Bazhen.

use super::REMOTE_PREFIX;

/// The most bytes that may come before the first line meant for Bazhen: what a login there prints.
pub const PRINTED_BEFORE_MAX: usize = 256 * 1024;

/// More was printed than a line of Bazhen's has, or than a login prints before the first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TooMuch;

/// What was printed so far, from which each line that begins with [`REMOTE_PREFIX`] is taken, less
/// that. The first may follow what a login there printed with no end of its line; any other text is
/// passed over, and is no more than counted.
pub struct Printed {
    line_max: usize,
    /// The line that hasn't ended.
    line: Vec<u8>,
    /// The bytes that came before the first line meant for Bazhen; none once that came.
    before: Option<usize>,
}

/// By how much it holds: a line carries what an agent wrote.
impl std::fmt::Debug for Printed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Printed")
            .field("line_max", &self.line_max)
            .field("line", &self.line.len())
            .field("before", &self.before)
            .finish()
    }
}

impl Printed {
    /// Nothing printed yet, of lines that have at most `line_max` bytes after their prefix.
    #[must_use]
    pub fn new(line_max: usize) -> Self {
        Self {
            line_max,
            line: Vec::new(),
            before: Some(0),
        }
    }

    /// Takes the next `bytes` printed, and gives each line of Bazhen's they end, in order.
    ///
    /// # Errors
    ///
    /// [`TooMuch`], after which nothing printed can be told apart.
    pub fn take(&mut self, bytes: &[u8]) -> Result<Vec<String>, TooMuch> {
        let mut lines = Vec::new();
        let mut rest = bytes;
        while let Some(end) = rest.iter().position(|byte| *byte == b'\n') {
            let (said, after) = rest.split_at(end);
            self.add(said)?;
            rest = after.get(1..).unwrap_or_default();
            let line = std::mem::take(&mut self.line);
            lines.extend(self.meant(&line)?);
        }
        self.add(rest)?;
        Ok(lines)
    }

    fn add(&mut self, said: &[u8]) -> Result<(), TooMuch> {
        let most = match self.before {
            Some(before) => (PRINTED_BEFORE_MAX - before).max(self.line_max),
            None => self.line_max,
        };
        if self.line.len() + said.len() > most + REMOTE_PREFIX.len() {
            return Err(TooMuch);
        }
        self.line.extend_from_slice(said);
        Ok(())
    }

    /// The line of Bazhen's that `line` is, if it is one.
    fn meant(&mut self, line: &[u8]) -> Result<Option<String>, TooMuch> {
        let prefix = REMOTE_PREFIX.as_bytes();
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        let Some(before) = self.before else {
            return Ok(line.strip_prefix(prefix).map(text));
        };
        let at = line.windows(prefix.len()).position(|part| part == prefix);
        let passed = before + at.unwrap_or(line.len() + 1);
        if passed > PRINTED_BEFORE_MAX {
            return Err(TooMuch);
        }
        let meant = at.and_then(|at| line.get(at + prefix.len()..));
        self.before = meant.is_none().then_some(passed);
        match meant {
            Some(meant) if meant.len() > self.line_max => Err(TooMuch),
            meant => Ok(meant.map(text)),
        }
    }
}

/// Bytes that are no text are kept as marks, so whoever reads the line refuses it.
fn text(line: &[u8]) -> String {
    String::from_utf8_lossy(line).into_owned()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const MAX: usize = 32;

    fn all(printed: &[u8]) -> Result<Vec<String>, TooMuch> {
        Printed::new(MAX).take(printed)
    }

    #[test]
    fn passes_over_what_a_login_prints_and_takes_each_line_meant_for_bazhen_as_it_is() {
        let printed = b"Welcome\n\xff\xfe\nLast login: today bazhen-remote {\"v\":1}\r\n\
            bazhen-remote  two \nnoise\nno bazhen-remote three\nbazhen-remote four\nbazhen-remote fi";
        assert_eq!(
            all(printed),
            Ok(["{\"v\":1}", " two ", "four"].map(str::to_owned).to_vec())
        );
    }

    #[test]
    fn takes_a_line_as_long_as_one_may_be_and_nothing_after_one_longer() {
        let most = "a".repeat(MAX);
        for first in ["", "bazhen-remote {}\n"] {
            let line = format!("{first}bazhen-remote {most}\n");
            assert_eq!(all(line.as_bytes()).unwrap().last(), Some(&most), "{first}");
            let longer = format!("{first}bazhen-remote {most}a\n");
            assert_eq!(all(longer.as_bytes()), Err(TooMuch), "{first}");
        }
        // One without an end is no reason to keep all of it.
        let unended = format!(
            "bazhen-remote {{}}\n{}",
            "a".repeat(MAX + REMOTE_PREFIX.len() + 1)
        );
        assert_eq!(all(unended.as_bytes()), Err(TooMuch));
    }

    #[test]
    fn gives_up_on_a_login_that_prints_more_than_one_does_before_the_first_line() {
        let line = "a".repeat(1023) + "\n";
        let login = line.repeat(PRINTED_BEFORE_MAX / 1024);
        let greets = |login: &str| all(format!("{login}bazhen-remote {{}}\n").as_bytes());
        assert_eq!(greets(&login), Ok(vec!["{}".to_owned()]));
        assert_eq!(greets(&format!("{login}a\n")), Err(TooMuch));
        let endless = "a".repeat(PRINTED_BEFORE_MAX + REMOTE_PREFIX.len() + 1);
        assert_eq!(all(endless.as_bytes()), Err(TooMuch));
        // Once it has begun, what else is printed counts no more.
        let after = format!(
            "bazhen-remote {{}}\n{}bazhen-remote 2\n",
            "a\n".repeat(PRINTED_BEFORE_MAX)
        );
        assert_eq!(all(after.as_bytes()).map(|lines| lines.len()), Ok(2));
    }

    #[test]
    fn shows_how_much_it_holds_and_never_what() {
        let mut printed = Printed::new(MAX);
        printed.take(b"bazhen-remote s3cret").unwrap();
        crate::redaction::hides_the_secret(&printed, &["line: 20"]);
    }

    proptest! {
        #[test]
        fn takes_the_same_lines_however_what_was_printed_is_cut(
            parts in prop::collection::vec("(bazhen-remote |bazhen|\n|\r|[a-c ]){0,6}", 0..8)
        ) {
            let whole = all(parts.concat().as_bytes());
            let mut printed = Printed::new(MAX);
            let cut: Result<Vec<_>, _> = parts.iter().map(|part| printed.take(part.as_bytes())).collect();
            prop_assert_eq!(cut.map(|lines| lines.concat()), whole);
        }
    }
}
