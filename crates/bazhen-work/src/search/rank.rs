//! The order of what was found: by where the words stand, then by whether they stand together as they
//! were typed, or how well a place that was typed fits, then the newest. There are no scores, so why one is above another can be seen.

use std::cmp::Reverse;

use serde::{Deserialize, Serialize};

use super::SearchPart;
use super::page::Page;
use super::words::{Asked, folded, start};

/// Where a result is in the order. The next page goes on by it, so one whose file is written to
/// meanwhile isn't shown twice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Place {
    pub part: SearchPart,
    /// How many better fits its part has: of words, that they stand together is the one.
    pub behind: u8,
    /// Empty for no time, which is the oldest.
    pub at: String,
    /// What tells two of the same time apart.
    pub key: String,
}

impl Place {
    fn order(&self) -> impl Ord + '_ {
        (self.part, self.behind, Reverse(&self.at), &self.key)
    }
}

impl PartialOrd for Place {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Place {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.order().cmp(&other.order())
    }
}

/// Where a page has the words.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Seen {
    /// [`SearchPart::Heading`], [`SearchPart::Text`] or [`SearchPart::Apart`].
    pub part: SearchPart,
    pub together: bool,
    /// How many lines have them all.
    pub places: u64,
    pub under: Option<String>,
    pub line: String,
}

/// Where `page` has every word asked for; none where it lacks one.
pub(crate) fn seen(page: &Page, asked: &Asked) -> Option<Seen> {
    let low = folded(&page.text);
    if !asked.all_in(&low) {
        return None;
    }
    let mut headings = page.headings.iter().copied().peekable();
    let mut above = None;
    let mut best: Option<Seen> = None;
    // The line with the most of the words, for a page where none has them all.
    let mut most = (0, "", None);
    let mut places = 0;
    for (number, (line, low)) in page.text.lines().zip(low.lines()).enumerate() {
        let is_heading = headings.next_if_eq(&number).is_some();
        if asked.all_in(low) {
            places += 1;
            let part = if is_heading {
                SearchPart::Heading
            } else {
                SearchPart::Text
            };
            let together = asked.together_in(low);
            let better = best
                .as_ref()
                .is_none_or(|best| (part, !together) < (best.part, !best.together));
            if better {
                best = Some(Seen {
                    part,
                    together,
                    places: 0,
                    under: above.filter(|_| !is_heading).map(str::to_owned),
                    line: line.to_owned(),
                });
            }
        } else if best.is_none() {
            let has = |word: &&String| start(low, word).is_some();
            let count = asked.words.iter().filter(has).count();
            if count > most.0 {
                most = (count, line, above.filter(|_| !is_heading));
            }
        }
        if is_heading {
            above = Some(line);
        }
    }
    let seen = best.unwrap_or_else(|| Seen {
        part: SearchPart::Apart,
        together: false,
        places: 0,
        under: most.2.map(str::to_owned),
        line: most.1.to_owned(),
    });
    Some(Seen { places, ..seen })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::page::Form;

    #[test]
    fn a_page_is_found_at_its_heading_then_where_the_words_stand_together_then_first() {
        let find = |text: &str| seen(&Form::Notes.page(text), &Asked::of("reload button"));
        let text = "# Page\nA button to reload.\n\nThe reload button.\n\nOur reload button.\n";
        assert_eq!(
            find(text),
            Some(Seen {
                part: SearchPart::Text,
                together: true,
                places: 3,
                under: Some("Page".into()),
                line: "The reload button.".into(),
            })
        );
        let headed = find(&format!("{text}\n## A button that reloads\n\nend")).unwrap();
        assert_eq!(
            (headed.part, headed.together, headed.under, headed.places),
            (SearchPart::Heading, false, None, 4)
        );
        assert_eq!(find("# Page\nreload\n\nbut nothing else"), None);
    }

    #[test]
    fn words_apart_on_a_page_show_the_first_line_with_the_most_of_them() {
        let text =
            "one\n\n## Then\nthe button\n\na button that is two\n\nthree and two buttons\n\none";
        let seen = seen(&Form::Notes.page(text), &Asked::of("one two button")).unwrap();
        assert_eq!(
            (seen.part, seen.places, seen.under, seen.line),
            (
                SearchPart::Apart,
                0,
                Some("Then".into()),
                "a button that is two".into()
            )
        );
    }

    #[test]
    fn the_order_is_the_part_then_the_words_together_then_the_newest() {
        let place = |part, together: bool, at: &str, key: &str| Place {
            part,
            behind: u8::from(!together),
            at: at.into(),
            key: key.into(),
        };
        let ordered = [
            place(SearchPart::Number, true, "1", "a"),
            place(SearchPart::Name, true, "1", "a"),
            place(SearchPart::Name, false, "9", "a"),
            place(SearchPart::Heading, false, "1", "a"),
            place(SearchPart::Text, true, "1", "a"),
            place(SearchPart::Text, false, "3", "b"),
            place(SearchPart::Text, false, "2", "a"),
            place(SearchPart::Text, false, "2", "b"),
            place(SearchPart::Text, false, "", "a"),
            place(SearchPart::Apart, false, "9", "a"),
            place(SearchPart::FileName, false, "9", "a"),
        ];
        let mut mixed = ordered.to_vec();
        mixed.reverse();
        mixed.sort();
        assert_eq!(mixed, ordered);
    }
}
