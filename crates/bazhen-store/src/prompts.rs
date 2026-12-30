//! The prompt an agent is launched with: its text, and where each part of it begins.

use std::ops::Range;

use serde::{Deserialize, Serialize};

/// Where a part of a prompt begins, in bytes, under a word of whoever gave it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Start {
    of: String,
    at: usize,
    /// Whether nothing is filled in there. It isn't kept: a kept prompt is filled in already.
    #[serde(skip)]
    as_written: bool,
}

/// A prompt, with where each of its parts begins. One made of a text alone has no parts.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Prompt {
    text: String,
    starts: Vec<Start>,
}

/// A prompt is what an agent is told: it shows only how long it is, and its parts.
impl std::fmt::Debug for Prompt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Prompt")
            .field("text", &self.text.len())
            .field("starts", &self.starts)
            .finish()
    }
}

impl From<String> for Prompt {
    fn from(text: String) -> Self {
        Self {
            text,
            starts: Vec::new(),
        }
    }
}

impl From<&str> for Prompt {
    fn from(text: &str) -> Self {
        text.to_owned().into()
    }
}

impl Prompt {
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The same, with `text` after it as a part of its own.
    #[must_use]
    pub fn with(self, of: &str, text: &str) -> Self {
        self.and(of, text, false)
    }

    /// The same, with `text` after it as a part of its own in which nothing is filled in.
    #[must_use]
    pub fn with_as_written(self, of: &str, text: &str) -> Self {
        self.and(of, text, true)
    }

    fn and(mut self, of: &str, text: &str, as_written: bool) -> Self {
        self.starts.push(Start {
            of: of.to_owned(),
            at: self.text.len(),
            as_written,
        });
        self.text.push_str(text);
        self
    }

    /// Whether [`Prompt::filled`] would find `placeholder` in it.
    #[must_use]
    pub fn places(&self, placeholder: &str) -> bool {
        self.find(placeholder, 0).is_some()
    }

    /// The same, without the blank space it begins with.
    #[must_use]
    pub fn trimmed_start(mut self) -> Self {
        let blank = self.text.len() - self.text.trim_start().len();
        self.text.drain(..blank);
        for start in &mut self.starts {
            start.at = start.at.saturating_sub(blank);
        }
        self
    }

    /// The same, with `with` for each `placeholder`, and without what `over` says of the text after
    /// one and before the next, in bytes, goes with it. A part that began in what is taken out
    /// begins after `with`. A part told as it is written stays as it is.
    #[must_use]
    pub fn filled(&self, placeholder: &str, with: &str, over: impl Fn(&str) -> usize) -> Self {
        let mut said = String::with_capacity(self.text.len());
        let mut starts = self.starts.iter().peekable();
        let mut moved = Vec::with_capacity(self.starts.len());
        let mut from = 0;
        loop {
            let found = self.find(placeholder, from);
            let until = found.unwrap_or(self.text.len());
            // One that begins right at the placeholder begins with what goes there.
            while let Some(start) = starts.next_if(|start| start.at <= until) {
                moved.push(Start {
                    at: said.len() + start.at.saturating_sub(from),
                    ..start.clone()
                });
            }
            said.push_str(self.text.get(from..until).unwrap_or_default());
            if found.is_none() {
                break;
            }
            said.push_str(with);
            let after = until + placeholder.len();
            let next = [
                self.find(placeholder, after),
                self.as_written()
                    .map(|part| part.start)
                    .find(|at| *at >= after),
            ];
            let next = next.into_iter().flatten().min().unwrap_or(self.text.len());
            from = after + over(self.text.get(after..next).unwrap_or_default());
        }
        Self {
            text: said,
            starts: moved,
        }
    }

    /// Where the first `placeholder` from `from` on begins, but one in a part told as it is written.
    fn find(&self, placeholder: &str, mut from: usize) -> Option<usize> {
        if placeholder.is_empty() {
            return None;
        }
        loop {
            let at = from + self.text.get(from..)?.find(placeholder)?;
            let end = at + placeholder.len();
            let within = |part: &Range<usize>| part.start < end && at < part.end;
            match self.as_written().find(within) {
                Some(part) => from = part.end,
                None => return Some(at),
            }
        }
    }

    /// Where the parts told as they are written are.
    fn as_written(&self) -> impl Iterator<Item = Range<usize>> {
        let ends = self.starts.iter().skip(1).map(|start| start.at);
        self.starts
            .iter()
            .zip(ends.chain([self.text.len()]))
            .filter(|(start, _)| start.as_written)
            .map(|(start, end)| start.at..end)
    }

    /// Its parts that say something, each with the word it was given under: together they are the
    /// text. None for a prompt whose parts aren't known.
    #[must_use]
    pub fn parts(&self) -> Vec<(&str, &str)> {
        let ends = self.starts.iter().skip(1).map(|start| start.at);
        self.starts
            .iter()
            .zip(ends.chain([self.text.len()]))
            .filter_map(|(start, end)| Some((start.of.as_str(), self.text.get(start.at..end)?)))
            .filter(|(_, text)| !text.is_empty())
            .collect()
    }

    /// The text as it was kept, its parts as `starts` holds them: none where that can't be read, or
    /// isn't of that text.
    pub(crate) fn kept(text: String, starts: Option<&str>) -> Self {
        let starts = starts.and_then(|starts| serde_json::from_str::<Vec<Start>>(starts).ok());
        let starts = starts.filter(|starts| {
            starts.first().is_some_and(|first| first.at == 0)
                && starts.is_sorted_by_key(|start| start.at)
                && starts.iter().all(|start| text.is_char_boundary(start.at))
        });
        Self {
            text,
            starts: starts.unwrap_or_default(),
        }
    }

    /// Where its parts begin, as it is kept: none for a prompt whose parts aren't known.
    pub(crate) fn starts(&self) -> Result<Option<String>, serde_json::Error> {
        if self.starts.is_empty() {
            return Ok(None);
        }
        serde_json::to_string(&self.starts).map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prompt() -> Prompt {
        Prompt::default()
            .with("shared", "In {f}")
            .with("own", "/a b, {f}")
            .with("folder", "{f}/c é")
    }

    #[test]
    fn fills_in_a_prompt_across_its_parts_and_keeps_where_each_begins() {
        let filled = prompt().filled("{f}", "/home", |_| 0);
        assert_eq!(
            filled.parts(),
            [
                ("shared", "In /home"),
                ("own", "/a b, /home"),
                ("folder", "/home/c é")
            ]
        );
        assert_eq!(filled.text(), "In /home/a b, /home/home/c é");
    }

    #[test]
    fn fills_in_nothing_in_a_part_told_as_it_is_written() {
        let prompt = Prompt::default()
            .with("shared", "In {f}, {n}")
            .with_as_written("own", "é {f}")
            .with("folder", " {f}/a b");
        let below = |after: &str| after.find(' ').filter(|_| after.starts_with('/'));
        let filled = prompt
            .filled("{f}", "none", |after| below(after).unwrap_or(0))
            .filled("{n}", "ada", |_| 0);
        assert_eq!(
            filled.parts(),
            [
                ("shared", "In none, ada"),
                ("own", "é {f}"),
                ("folder", " none b")
            ]
        );
        assert_eq!(
            ["{f}", "{n}"]
                .map(|placeholder| (prompt.places(placeholder), filled.places(placeholder))),
            [(true, false), (true, false)]
        );
    }

    #[test]
    fn begins_a_part_after_what_is_put_in_where_its_own_first_words_are_taken_out() {
        let below = |after: &str| after.find(' ').filter(|_| after.starts_with('/'));
        let filled = prompt().filled("{f}", "none", |after| below(after).unwrap_or(0));
        assert_eq!(
            filled.parts(),
            [
                ("shared", "In none"),
                ("own", " b, none"),
                ("folder", "none é")
            ]
        );
    }

    #[test]
    fn takes_out_no_words_past_the_next_placeholder() {
        let below = |after: &str| after.find(char::is_whitespace).unwrap_or(after.len());
        let filled = |text: &str| {
            let filled = Prompt::from(text).filled("{f}", "none", |after| {
                if after.starts_with('/') {
                    below(after)
                } else {
                    0
                }
            });
            filled.text().to_owned()
        };
        assert_eq!(
            [
                filled("{f}/计划。另见{f}。请先读完再开始。"),
                filled("{f}/a,{f}/b c"),
            ],
            ["nonenone。请先读完再开始。", "nonenone c"]
        );
    }

    #[test]
    fn keeps_a_prompt_whole_where_its_parts_can_t_be_read_or_aren_t_of_its_text() {
        let whole = Prompt::from("é, words");
        for starts in [
            "",
            "[]",
            r#"["shared"]"#,
            r#"[{"of":"shared","at":3}]"#,
            r#"[{"of":"shared","at":0},{"of":"own","at":1}]"#,
            r#"[{"of":"shared","at":0},{"of":"own","at":99}]"#,
            r#"[{"of":"shared","at":0},{"of":"own","at":5},{"of":"folder","at":4}]"#,
        ] {
            assert_eq!(
                Prompt::kept("é, words".to_owned(), Some(starts)),
                whole,
                "{starts}"
            );
        }
        let starts = prompt().starts().unwrap();
        assert_eq!(Prompt::kept(prompt().text, starts.as_deref()), prompt());
    }

    #[test]
    fn drops_the_blank_space_a_prompt_begins_with_and_moves_its_parts_with_it() {
        let blank = Prompt::from("")
            .with("shared", "\n ")
            .with("own", "\n\nwords");
        assert_eq!(blank.trimmed_start().parts(), [("own", "words")]);
    }

    #[test]
    fn a_prompt_shows_how_long_it_is_but_never_its_words() {
        assert!(!format!("{:?}", Prompt::from("s3cret")).contains("s3cret"));
    }
}
