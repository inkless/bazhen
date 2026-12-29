//! Which marks a page has, as a browser's document would have them.

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use bazhen_page_marks::{DEEPEST, LONGEST, MOST_ELEMENTS, Marked, Marks, Most, Unread};
use proptest::prelude::*;

/// Long enough for any page here on a busy machine.
const LONG: Duration = Duration::from_secs(60);

/// More than any page here has but those that are to have too many.
const MOST: Most = Most {
    decisions: 30,
    options: 6,
};

fn marks(html: &str, within: Duration) -> Result<Marks, Unread> {
    bazhen_page_marks::marks(html, within, MOST)
}

/// Each question of `html` with its answers.
fn read(html: &str) -> Result<Vec<(String, Vec<String>)>, Unread> {
    let Marks { decisions, .. } = marks(html, LONG)?;
    let each = |Marked {
                    question, options, ..
                }| (question, options);
    Ok(decisions.into_iter().map(each).collect())
}

fn asked(question: &str, options: &[&str]) -> (String, Vec<String>) {
    let options = options.iter().map(|&one| one.to_owned()).collect();
    (question.to_owned(), options)
}

#[test]
fn gives_each_answer_to_the_last_question_before_it() {
    let html = r#"<!doctype html><title>T</title>
        <h2 data-decision="Where?">Where</h2><table>
        <tr data-option="Here"><td>x<tr data-option="There: far (recommended)"><td>y</table>
        <section><h2 data-decision="When?">When</h2></section><p data-option="Now">Now"#;
    assert_eq!(
        read(html).unwrap(),
        [
            asked("Where?", &["Here", "There: far (recommended)"]),
            asked("When?", &["Now"])
        ]
    );
}

#[test]
fn reads_an_attribute_as_html_writes_one() {
    let html = "<P DATA-DECISION='Is &quot;a &amp; b&quot; caf&eacute;?' data-decision=no>\
                <i data-option=Yes data-option=twice></i><i data-option='No\nway'></i>";
    assert_eq!(
        read(html).unwrap(),
        [asked("Is \"a & b\" café?", &["Yes", "No\nway"])]
    );
}

#[test]
fn counts_the_answers_before_the_first_question() {
    let html = "<p data-option=a><p data-option=b><p data-decision=Q><p data-option=c>";
    let found = marks(html, LONG).unwrap();
    assert_eq!((found.strays, found.decisions.len()), (2, 1));
}

#[test]
fn takes_no_mark_that_is_only_text_to_a_browser() {
    let html = "<!-- <p data-decision=comment> --><script>'<p data-decision=script>'</script>\
                <style><p data-decision=style></style><textarea><p data-decision=field></textarea>\
                <template><p data-decision=template></template>\
                <pre>&lt;p data-decision=shown&gt;</pre><p data-decision=Q>";
    assert_eq!(read(html).unwrap(), [asked("Q", &[])]);
}

#[test]
fn takes_marks_in_what_a_page_without_scripts_shows() {
    let html = "<noscript><p data-decision=Q></noscript><svg><g data-option=A></g></svg>";
    assert_eq!(read(html).unwrap(), [asked("Q", &["A"])]);
}

/// What HTML doesn't allow in a table stands before it in the document.
#[test]
fn keeps_the_document_s_order_where_the_browser_moves_an_element() {
    let html = "<table><tr data-option=A><td>x</td></tr><h2 data-decision=Q>Q</h2></table>";
    assert_eq!(read(html).unwrap(), [asked("Q", &["A"])]);
}

/// A second `<body>` only gives the first one what it lacks.
#[test]
fn takes_a_mark_a_second_body_brings_and_keeps_the_first_one_s() {
    assert_eq!(
        read("<body class=a><p data-option=A><body data-decision=Q>").unwrap(),
        [asked("Q", &["A"])]
    );
    assert_eq!(
        read("<body data-decision=Q><p data-option=A><body data-decision=R>").unwrap(),
        [asked("Q", &["A"])]
    );
}

#[test]
fn prints_how_long_the_words_are_and_not_what_they_say() {
    let found = marks("<p data-decision=secret><p data-option=hush>", LONG).unwrap();
    let printed = format!("{found:?}");
    assert!(printed.contains("question: 6, options: [4]"), "{printed}");
}

#[test]
fn reads_a_page_as_deep_as_browsers_nest_one_and_gives_up_a_deeper_one() {
    let nested = |n| format!("{}<p data-decision=Q>", "<div>".repeat(n));
    assert_eq!(read(&nested(DEEPEST - 10)).unwrap(), [asked("Q", &[])]);
    for deeper in [DEEPEST + 10, 2_000_000] {
        assert_eq!(marks(&nested(deeper), LONG), Err(Unread::TooDeep));
    }
}

#[test]
fn gives_up_a_page_of_too_many_elements() {
    let html = "<br>".repeat(MOST_ELEMENTS * 2);
    assert_eq!(marks(&html, LONG), Err(Unread::TooMany));
}

/// A browser opens each `<b>` left open again in every paragraph after it.
#[test]
fn gives_up_a_page_that_has_the_browser_repeat_what_was_left_open() {
    let html = (0..300_000).fold(String::new(), |mut html, n| {
        write!(html, "<p><b a={n}>x</p>").unwrap();
        html
    });
    let began = Instant::now();
    assert_eq!(marks(&html, LONG), Err(Unread::TooDeep));
    assert!(began.elapsed() < LONG / 2, "{:?}", began.elapsed());
}

/// Those past the most are counted, and the words of none are kept.
#[test]
fn gives_the_words_of_no_more_marks_than_are_asked_for_and_counts_all() {
    let options = "<p data-option=A>".repeat(MOST.options + 3);
    let html = format!("<p data-decision=Q>{options}").repeat(MOST.decisions + 4);
    let found = marks(&html, LONG).unwrap();
    let counted: Vec<_> = (found.decisions.iter())
        .map(|one| (one.options.len(), one.offers))
        .collect();
    assert_eq!(found.many, MOST.decisions + 4);
    assert_eq!(
        counted,
        vec![(MOST.options, MOST.options + 3); MOST.decisions]
    );
}

#[test]
fn reads_a_mark_of_the_most_bytes_and_gives_up_a_page_with_a_longer_one() {
    for mark in ["data-decision=Q data-option", "data-option=A data-decision"] {
        let page = |long| format!("<p {mark}={}>", "q".repeat(long));
        assert!(marks(&page(LONGEST), LONG).is_ok(), "{mark}");
        assert_eq!(
            marks(&page(LONGEST + 1), LONG),
            Err(Unread::TooLong),
            "{mark}"
        );
        let second = format!("<body><body {mark}={}>", "q".repeat(LONGEST + 1));
        assert_eq!(marks(&second, LONG), Err(Unread::TooLong), "{mark}");
    }
}

/// Each attribute is held against all before it, so ten times as many take a hundred times as long.
#[test]
fn stops_soon_after_its_time_is_up_within_one_tag() {
    let html = (0..30_000).fold("<p".to_owned(), |mut html, n| {
        write!(html, " a{n}").unwrap();
        html
    });
    let began = Instant::now();
    let read = marks(&html, Duration::from_millis(50));
    assert_eq!(read, Err(Unread::TooSlow));
    assert!(began.elapsed() < LONG / 2, "{:?}", began.elapsed());
}

/// Nothing is read of an empty page, so only its document is looked through.
#[test]
fn looks_at_the_time_as_it_looks_through_the_document_too() {
    assert_eq!(marks("", Duration::ZERO), Err(Unread::TooSlow));
}

/// Only the file's own first character is a byte-order mark; the page is read in pieces.
#[test]
fn leaves_out_a_byte_order_mark_at_the_page_s_start_and_nowhere_else() {
    let marks = "\u{feff}".repeat(1_300);
    let html = format!("\u{feff}<p data-decision=\"{marks}\"><p data-option=A>");
    let found = read(&html).unwrap();
    let lengths: Vec<_> = (found.iter())
        .map(|(question, options)| (question.chars().count(), options.len()))
        .collect();
    assert_eq!(lengths, [(1_300, 1)]);
}

/// Nearly all of a large page is its pictures, written into it.
#[test]
fn reads_past_a_picture_of_megabytes_in_one_attribute() {
    let html = format!(
        "<img src='data:image/png;base64,{}'><p data-decision=Q>",
        "iVBORw0KGgo".repeat(900_000)
    );
    assert_eq!(read(&html).unwrap(), [asked("Q", &[])]);
}

/// `words` as an attribute holds them, in double quotes.
fn quoted(words: &str) -> String {
    words.replace('&', "&amp;").replace('"', "&quot;")
}

proptest! {
    /// Every word an agent writes comes back as written, whatever its characters, but for a line's
    /// end, which HTML reads as one `\n`, and NUL, which it can't hold.
    #[test]
    fn reads_back_each_word_as_it_was_written(
        page in prop::collection::vec(("[^\0\r]{0,60}", prop::collection::vec("[^\0\r]{0,60}", 0..5)), 0..6),
    ) {
        let mut html = String::from("<!doctype html><title>T</title>");
        for (question, options) in &page {
            write!(html, "<h2 data-decision=\"{}\">Q</h2><ul>", quoted(question)).unwrap();
            for option in options {
                write!(html, "<li data-option=\"{}\">A", quoted(option)).unwrap();
            }
            html.push_str("</ul>");
        }
        prop_assert_eq!(read(&html), Ok(page));
    }

    /// Tags in any order, closed or not, never bring the reader down.
    #[test]
    fn reads_tags_in_any_order(
        tags in prop::collection::vec("</?(p|b|a|table|tr|td|template|select|option|svg|math|form|frameset|body|html|li)( data-(decision|option)=x)?>|x|<!--|&no", 0..80),
    ) {
        let html = tags.concat();
        let found = marks(&html, LONG);
        prop_assert!(found.is_ok(), "{found:?}");
    }
}
