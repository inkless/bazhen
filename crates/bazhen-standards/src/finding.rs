use std::fmt;

/// A rule broken at a place, and why: printed as `<file>[:<line>]: <message>`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Finding {
    /// The rule's stable id, `<family>.<what>`.
    pub rule: &'static str,
    pub file: String,
    pub line: Option<usize>,
    pub message: String,
}

impl Finding {
    pub fn new(rule: &'static str, file: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            rule,
            file: file.into(),
            line: None,
            message: message.into(),
        }
    }

    #[must_use]
    pub fn at_line(mut self, line: usize) -> Self {
        self.line = Some(line);
        self
    }
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.line {
            Some(line) => write!(f, "{}:{line}: {}", self.file, self.message),
            None => write!(f, "{}: {}", self.file, self.message),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prints_the_file_then_the_line_when_there_is_one() {
        let finding = Finding::new("r.x", "a/b.rs", "why");
        assert_eq!(
            (finding.to_string(), finding.at_line(7).to_string()),
            ("a/b.rs: why".to_owned(), "a/b.rs:7: why".to_owned())
        );
    }
}
