//! The words asked for, and where a text has them: in either case, each as the start of a word, so
//! "search" isn't found in "research".

use std::collections::HashSet;

/// What was asked for.
pub(crate) struct Asked {
    /// The words as they were typed, one space between each two.
    pub together: String,
    /// Each word once.
    pub words: Vec<String>,
}

impl Asked {
    pub(crate) fn of(find: &str) -> Self {
        let typed: Vec<String> = find.split_whitespace().map(folded).collect();
        let mut seen = HashSet::new();
        Self {
            together: typed.join(" "),
            words: (typed.iter())
                .filter(|word| seen.insert(word.as_str()))
                .cloned()
                .collect(),
        }
    }

    /// Whether `text`, folded, has every word.
    pub(crate) fn all_in(&self, text: &str) -> bool {
        self.words.iter().all(|word| start(text, word).is_some())
    }

    /// The words that `text`, folded, doesn't have.
    pub(crate) fn missing(&self, text: &str) -> Vec<&str> {
        let words = self.words.iter().map(String::as_str);
        words.filter(|word| start(text, word).is_none()).collect()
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
    let within = word.starts_with(|c: char| c.is_ascii_alphanumeric());
    text.match_indices(word).map(|(at, _)| at).find(|at| {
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
    let at = [&asked.together]
        .into_iter()
        .chain(&asked.words)
        .find_map(|word| start(&low, word))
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
        assert_eq!(asked.words, ["reload", "button"]);
        assert_eq!(asked.missing("a button"), ["reload"]);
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
