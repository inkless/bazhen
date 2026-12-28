//! The text of a server elsewhere, before a terminal, a log or the daemon gets it: titles, folders,
//! names and errors there are whatever anybody wrote.

use bazhen_protocol::text::title_safe;

/// `text` as one line of at most `most` characters: what can move a terminal's cursor, end the line,
/// reorder it or hide in it is a space, and spaces that follow each other are one.
pub(crate) fn one_line(text: &str, most: usize) -> String {
    let shown: String = text
        .chars()
        .map(|c| if is_shown(c) { c } else { ' ' })
        .collect();
    let line = shown.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= most {
        return line;
    }
    let kept: String = line.chars().take(most.saturating_sub(1)).collect();
    format!("{kept}…")
}

/// Whether `text` is one line as it is, of at most `most` characters: what is used and not only
/// shown, as a folder or a model's name, is taken whole or not at all.
pub(crate) fn is_plain(text: &str, most: usize) -> bool {
    !text.is_empty() && text.chars().count() <= most && title_safe(text)
}

fn is_shown(c: char) -> bool {
    title_safe(c.encode_utf8(&mut [0; 4]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn makes_one_plain_line_of_text_that_would_move_or_mislead_a_terminal() {
        let title = "a\u{1b}[31m red\u{7}\r\n\tnext\u{202e}txt.exe\u{200b}\u{9b}2J";
        assert_eq!(one_line(title, 100), "a [31m red next txt.exe 2J");
        assert_eq!(one_line("\u{1b}\n", 100), "");
    }

    #[test]
    fn cuts_a_long_line_at_its_length_and_says_so() {
        assert_eq!(one_line("éééé", 4), "éééé");
        assert_eq!(one_line("ééééé", 4), "ééé…");
    }

    #[test]
    fn takes_a_name_whole_or_not_at_all() {
        assert!(is_plain("/workspace/an app", 17));
        for refused in ["", "/workspace/an apps", "/a\u{1b}[2J", "/a\nb"] {
            assert!(!is_plain(refused, 17), "{refused:?}");
        }
    }
}
