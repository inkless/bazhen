//! Text a person reads before they decide on it: which characters of it don't show, and how what a
//! request asks is made to fit.

use bazhen_protocol::mail::ApprovalInput;
use bazhen_protocol::text::{trim, whole};

/// `\p{Cc}` and `\p{Cf}` (as of Unicode 16): control characters, and those that only shape the
/// text around them.
#[must_use]
fn control_or_format(c: char) -> bool {
    c.is_control()
        || matches!(c as u32,
            0xad | 0x600..=0x605 | 0x61c | 0x6dd | 0x70f | 0x890..=0x891 | 0x8e2 | 0x180e
            | 0x200b..=0x200f | 0x202a..=0x202e | 0x2060..=0x2064 | 0x2066..=0x206f | 0xfeff
            | 0xfff9..=0xfffb | 0x110bd | 0x110cd | 0x13430..=0x1343f | 0x1bca0..=0x1bca3
            | 0x1d173..=0x1d17a | 0xe0001 | 0xe0020..=0xe007f)
}

/// `\p{Cc}`, `\p{Cf}`, `\p{Zl}` and `\p{Zp}`.
#[must_use]
pub fn unprintable(c: char) -> bool {
    control_or_format(c) || matches!(c, '\u{2028}' | '\u{2029}')
}

/// Whether `c` doesn't show, or shows as a space it isn't.
#[must_use]
pub fn hidden(c: char) -> bool {
    unprintable(c)
        || (c.is_whitespace() && !c.is_ascii())
        // A blank braille cell, then `\p{Default_Ignorable_Code_Point}`, as of Unicode 16.
        || matches!(c as u32,
            0x2800 | 0xad | 0x34f | 0x61c | 0x115f..=0x1160 | 0x17b4..=0x17b5 | 0x180b..=0x180f
            | 0x200b..=0x200f | 0x202a..=0x202e | 0x2060..=0x206f | 0x3164 | 0xfe00..=0xfe0f
            | 0xfeff | 0xffa0 | 0xfff0..=0xfff8 | 0x1bca0..=0x1bca3 | 0x1d173..=0x1d17a
            | 0xe0000..=0xe0fff)
}

/// `text` as one line that can be shown: each run of control and format characters, and of the line
/// and paragraph separators, a space, trimmed.
#[must_use]
pub fn one_line(text: &str) -> String {
    trim(&shown(text)).to_owned()
}

/// `text` as [`one_line`] has it, but in its lines: the end of each blank, and one of several empty
/// ones kept.
#[must_use]
pub fn in_lines(text: &str) -> String {
    let mut clean = String::with_capacity(text.len());
    for line in text.split('\n').map(shown) {
        let line = line.trim_end();
        if line.is_empty() && (clean.is_empty() || clean.ends_with("\n\n")) {
            continue;
        }
        clean.push_str(line);
        clean.push('\n');
    }
    trim(&clean).to_owned()
}

/// The most UTF-16 units an item for the human sums its news in.
pub const SUMMARY_MAX: usize = 500;

/// `text` as one line the inbox can show: each run of control and format characters, and of the
/// line and paragraph separators, a space, trimmed, and cut short with an ellipsis past
/// [`SUMMARY_MAX`]. TypeScript's `printable` kept the separators.
#[must_use]
pub fn printable(text: &str) -> String {
    cut_short(&one_line(text))
}

/// `text` as [`printable`] has it, but in its lines, as the inbox shows what an agent asks: the end
/// of each blank, and one of several empty ones kept.
#[must_use]
pub fn printable_lines(text: &str) -> String {
    cut_short(&in_lines(text))
}

/// `clean` trimmed, and cut short with an ellipsis past [`SUMMARY_MAX`].
fn cut_short(clean: &str) -> String {
    let clean = trim(clean);
    if clean.encode_utf16().count() > SUMMARY_MAX {
        format!("{}…", whole(clean, SUMMARY_MAX - 1))
    } else {
        clean.to_owned()
    }
}

/// `text` with each run of what [`one_line`] doesn't show a space.
fn shown(text: &str) -> String {
    let mut clean = String::with_capacity(text.len());
    let mut run = false;
    for c in text.chars() {
        if unprintable(c) {
            if !run {
                clean.push(' ');
            }
            run = true;
        } else {
            clean.push(c);
            run = false;
        }
    }
    clean
}

/// What JSON writes around an input's name and text.
const AROUND: usize = r#"{"name":"","text":"","cut":false,"loosens":false},"#.len();

/// The most of a text that is never cut: a flag or a number is shown whole, or not at all.
const SPARED: usize = 16;

/// How much room `inputs` take whole, each character as wide as `width` says.
pub fn inputs_width(inputs: &[ApprovalInput], width: impl Fn(char) -> usize) -> usize {
    let texts = inputs.iter().flat_map(|input| [&input.name, &input.text]);
    AROUND * inputs.len()
        + texts
            .flat_map(|text| text.chars())
            .map(width)
            .sum::<usize>()
}

/// Makes `inputs` fit `room` together, each character as wide as `width` says; whether that took
/// any of them away. The longest text is cut first, from its end, and marked, so that no long one
/// takes the room of a short one. Only where even their starts don't fit are the last left out.
pub fn fit_inputs(
    inputs: &mut Vec<ApprovalInput>,
    room: usize,
    width: impl Fn(char) -> usize,
) -> bool {
    let measure = |text: &str| text.chars().map(&width).sum::<usize>();
    let mut left = room;
    let fits = inputs.iter().map_while(|input| {
        let least = measure(&input.text).min(SPARED);
        left = left.checked_sub(AROUND + measure(&input.name) + least)?;
        Some(())
    });
    let fits = fits.count();
    let mut lost = fits < inputs.len();
    inputs.truncate(fits);

    let mut long: Vec<usize> = inputs.iter().map(|input| measure(&input.text)).collect();
    long.retain(|length| *length > SPARED);
    long.sort_unstable();
    let mut most = SPARED;
    let mut sharing = long.len();
    for length in long {
        let step = length - most;
        if step * sharing > left {
            most += left / sharing;
            break;
        }
        left -= step * sharing;
        most = length;
        sharing -= 1;
    }
    for input in inputs {
        let mut written = 0;
        let end = input.text.char_indices().find_map(|(at, c)| {
            written += width(c);
            (written > most).then_some(at)
        });
        if let Some(end) = end {
            input.text.truncate(end);
            input.cut = true;
            lost = true;
        }
    }
    lost
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inputs(texts: &[&str]) -> Vec<ApprovalInput> {
        texts
            .iter()
            .map(|text| ApprovalInput {
                name: "n".to_owned(),
                text: (*text).to_owned(),
                cut: false,
                loosens: false,
            })
            .collect()
    }

    /// The length each of `texts` keeps in `room` beside what stands around it, and whether it is
    /// marked cut; then whether anything was taken away.
    fn fitted(texts: &[&str], room: usize) -> (Vec<(usize, bool)>, bool) {
        let mut kept = inputs(texts);
        let lost = fit_inputs(&mut kept, room + (AROUND + 1) * texts.len(), char::len_utf8);
        let kept = kept.iter().map(|i| (i.text.len(), i.cut)).collect();
        (kept, lost)
    }

    #[test]
    fn cuts_the_longest_input_first_and_marks_it_so_that_a_short_one_stays_whole() {
        let (long, middle) = ("x".repeat(500), "y".repeat(100));
        assert_eq!(
            fitted(&[&long, "true", &middle], 604),
            (vec![(500, false), (4, false), (100, false)], false)
        );
        assert_eq!(
            fitted(&[&long, "true", &middle], 304),
            (vec![(200, true), (4, false), (100, false)], true)
        );
        assert_eq!(
            fitted(&[&long, "true", &middle], 104),
            (vec![(50, true), (4, false), (50, true)], true)
        );
    }

    #[test]
    fn leaves_out_the_last_inputs_only_where_not_even_their_starts_fit() {
        let long = "x".repeat(500);
        assert_eq!(
            fitted(&["true", &long, &long], 36),
            (vec![(4, false), (16, true), (16, true)], true)
        );
        assert_eq!(
            fitted(&["true", &long, &long], 35),
            (vec![(4, false), (31 + AROUND + 1, true)], true)
        );
    }

    #[test]
    fn never_cuts_an_input_inside_a_character() {
        assert_eq!(fitted(&[&"é".repeat(40)], 33), (vec![(32, true)], true));
    }

    #[test]
    fn sums_an_item_for_the_inbox_on_one_line_cut_short_whole() {
        let long = format!("{}\u{1f600}z", "x".repeat(498));
        assert_eq!(
            [
                printable("\u{ad}\u{200b} a\u{0}\u{7f}\u{2066}b \u{feff}"),
                printable(&long),
                printable(&"y".repeat(500)),
                printable("one\u{2028}two\u{2029}three"),
            ],
            [
                "a b".to_owned(),
                format!("{}…", "x".repeat(498)),
                "y".repeat(500),
                "one two three".to_owned(),
            ]
        );
    }

    #[test]
    fn keeps_the_lines_of_what_an_agent_asks_and_cuts_it_short_whole() {
        let face = "\u{1f600}";
        assert_eq!(
            [
                printable_lines("\n Ship it? \r\n\n\t\n\n- a\u{7}b\u{2028}c\n- \u{202e}d\n"),
                printable_lines("\u{ad}\n\u{200b}"),
                printable_lines(&format!("Ship?\n{}{face}z", "\u{8239}".repeat(492))),
                printable_lines(&"y".repeat(500)),
            ],
            [
                "Ship it?\n\n- a b c\n-  d".to_owned(),
                String::new(),
                format!("Ship?\n{}…", "\u{8239}".repeat(492)),
                "y".repeat(500),
            ]
        );
    }
}
