//! The words asked for, and where a text has them: in either case, each as the start of a word, so
//! "search" isn't found in "research". Words in quotes are found as they stand, to the end of the last.

use std::collections::HashSet;

/// What was asked for.
pub(crate) struct Asked {
    /// The words as they were typed, one space between each two, without the quotes around any.
    pub together: String,
    /// Each word once, and what is in quotes as one.
    pub words: Vec<Word>,
}

/// A word to be found, or the words in quotes.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) struct Word {
    pub text: String,
    pub is_quoted: bool,
}

impl Word {
    /// Each place in `text`, folded, that has it.
    pub(crate) fn starts<'a>(&'a self, text: &'a str) -> impl Iterator<Item = usize> + 'a {
        starts(text, &self.text).filter(move |at| {
            let end = text.as_bytes().get(at + self.text.len());
            let within = self.text.ends_with(|c: char| c.is_ascii_alphanumeric());
            !self.is_quoted || !within || !end.is_some_and(u8::is_ascii_alphanumeric)
        })
    }

    pub(crate) fn start(&self, text: &str) -> Option<usize> {
        self.starts(text).next()
    }
}

/// `find` in its words, those in quotes together. A phone writes its quotes curled. One that no other
/// closes at the end of a word is a letter like any other.
fn typed(find: &str) -> Vec<Word> {
    let is_quote = |c: char| matches!(c, '"' | '“' | '”' | '„');
    let mut words = Vec::new();
    let mut rest = find.trim_start();
    while !rest.is_empty() {
        let quoted = rest.strip_prefix(is_quote).and_then(|from| {
            from.match_indices(is_quote).find_map(|(at, quote)| {
                let (within, after) = (from.get(..at)?, from.get(at + quote.len()..)?);
                let ends = after.is_empty() || after.starts_with(char::is_whitespace);
                (ends && !within.trim().is_empty()).then_some((within, after))
            })
        });
        let is_quoted = quoted.is_some();
        let (word, after) = quoted
            .or_else(|| rest.split_once(char::is_whitespace))
            .unwrap_or((rest, ""));
        let parts: Vec<String> = word.split_whitespace().map(folded).collect();
        words.push(Word {
            text: parts.join(" "),
            is_quoted,
        });
        rest = after.trim_start();
    }
    words
}

impl Asked {
    pub(crate) fn of(find: &str) -> Self {
        let typed = typed(find);
        let texts: Vec<&str> = typed.iter().map(|word| word.text.as_str()).collect();
        let together = texts.join(" ");
        let mut seen = HashSet::new();
        Self {
            together,
            words: (typed.into_iter())
                .filter(|word| seen.insert(word.clone()))
                .collect(),
        }
    }

    /// Whether `text`, folded, has every word.
    pub(crate) fn all_in(&self, text: &str) -> bool {
        self.words.iter().all(|word| word.start(text).is_some())
    }

    /// Whether `text`, folded, has every word, wherever a line of it ends: one in quotes may go on in
    /// the next.
    pub(crate) fn may_be_in(&self, text: &str) -> bool {
        let words = self.words.iter().flat_map(|word| word.text.split(' '));
        words.into_iter().all(|word| start(text, word).is_some())
    }

    /// Whether `text`, folded, has the words together as they were typed.
    pub(crate) fn together_in(&self, text: &str) -> bool {
        start(text, &self.together).is_some()
    }
}

/// `text` with its case set aside.
pub(crate) fn folded(text: &str) -> String {
    text.to_lowercase()
}

/// Where a word of `text` starts with `word`, both folded. A letter beyond ASCII doesn't bar one after
/// it, as many of those scripts set no space between words.
pub(crate) fn start(text: &str, word: &str) -> Option<usize> {
    starts(text, word).next()
}

/// Each such place.
fn starts<'a>(text: &'a str, word: &'a str) -> impl Iterator<Item = usize> + 'a {
    let within = word.starts_with(|c: char| c.is_ascii_alphanumeric());
    text.match_indices(word)
        .map(|(at, _)| at)
        .filter(move |at| {
            let before = at.checked_sub(1).and_then(|at| text.as_bytes().get(at));
            !within || !before.is_some_and(u8::is_ascii_alphanumeric)
        })
}

/// `line` cut to about `most` characters around the first of the words, with a mark where it is cut.
pub(crate) fn shortened(line: &str, asked: &Asked, most: usize) -> String {
    if line.chars().count() <= most {
        return line.to_owned();
    }
    let low = folded(line);
    let at = start(&low, &asked.together)
        .or_else(|| asked.words.iter().find_map(|word| word.start(&low)))
        .unwrap_or_default();
    // The case set aside may take more bytes or fewer, but hardly ever another number of characters.
    let found = low.get(..at).map_or(0, |before| before.chars().count());
    let from = found.saturating_sub(most / 4);
    let kept: String = line.chars().skip(from).take(most).collect();
    let is_cut = line.chars().nth(from + most).is_some();
    let (start, end) = (
        if from > 0 { "…" } else { "" },
        if is_cut { "…" } else { "" },
    );
    format!("{start}{}{end}", kept.trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_a_word_by_its_start_in_either_case_and_never_from_within_another() {
        let has = |text: &str, word: &str| Asked::of(word).all_in(&folded(text));
        assert!(has("A Search field", "sear"));
        assert!(has("the full-text SEARCH", "Search"));
        assert!(has("research, then search", "search"));
        assert!(!has("research", "search"));
        assert!(has("task_list", "list"));
        assert!(has("see #1603", "#1603"));
        assert!(has("在笔记中搜索", "搜索"));
        assert!(has("Über allem", "über"));
    }

    #[test]
    fn asks_for_each_word_once_and_for_all_of_them() {
        let asked = Asked::of("  Reload   button reload ");
        let words: Vec<&str> = asked.words.iter().map(|word| word.text.as_str()).collect();
        assert_eq!(words, ["reload", "button"]);
        assert!(!asked.all_in("a button"));
        assert!(asked.all_in("the button to reload"));
        assert!(!asked.together_in("the button to reload"));
        assert!(Asked::of("reload  Button").together_in("the reload button"));
    }

    #[test]
    fn cuts_a_long_line_around_the_first_of_its_words() {
        let line = format!("{}Reload button{}", "é ".repeat(200), " b".repeat(200));
        let asked = Asked::of("reload button");
        let short = shortened(&line, &asked, 40);
        assert!(short.starts_with('…') && short.ends_with('…'), "{short}");
        assert!(short.contains("Reload button"), "{short}");
        assert!(short.chars().count() <= 42, "{short}");
        assert_eq!(shortened("Reload button", &asked, 13), "Reload button");
        let first = format!("Reload button{}", " b".repeat(40));
        assert_eq!(shortened(&first, &asked, 15), "Reload button b…");
    }
}
