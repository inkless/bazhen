//! Which marks can be answered, and what is said of each that can't.

use std::fmt::Write as _;

use super::*;

/// What the page `html` asks.
fn asks(html: &str) -> Asks {
    Asks::of(&marks(html, Duration::from_secs(60), MOST).unwrap())
}

/// A page's marks for `question` with `options`.
fn asking(question: &str, options: &[&str]) -> String {
    let mut html = format!("<h2 data-decision=\"{question}\">Q</h2>");
    for option in options {
        write!(html, "<p data-option=\"{option}\">A").unwrap();
    }
    html
}

/// Each mistake: the decision's number and question, and what is said.
fn mistakes(html: &str) -> Vec<(Option<u32>, Option<String>, String)> {
    let mistake = |it: PageMistake| (it.number, it.question, it.says);
    asks(html).mistakes.into_iter().map(mistake).collect()
}

#[test]
fn reads_a_decision_and_its_answers_as_a_question_s_options_are_written() {
    let html = asking(
        "How many\nyears?",
        &[
            "One",
            "Two: as long as it runs (recommended)",
            "\u{200b}Four:",
        ],
    );
    let asks = asks(&html);
    let option = |label: &str, why: Option<&str>, recommended| PageOption {
        label: label.to_owned(),
        why: why.map(str::to_owned),
        recommended,
    };
    let read: Vec<_> = (asks.decisions.iter())
        .map(|it| (it.number, it.question.as_str(), it.options.as_slice()))
        .collect();
    assert_eq!(
        (read.as_slice(), asks.mistakes.len()),
        (
            &[(
                1,
                "How many years?",
                &[
                    option("One", None, false),
                    option("Two", Some("as long as it runs"), true),
                    option("Four", None, false),
                ][..]
            )][..],
            0
        )
    );
}

#[test]
fn asks_nothing_and_finds_no_mistake_in_a_page_without_marks() {
    assert_eq!(asks("<h1>Notes</h1><p>None."), Asks::default());
}

#[test]
fn counts_the_answers_that_stand_before_the_first_question() {
    let html = format!(
        "<p data-option=a><p data-option=b>{}",
        asking("Right?", &["a", "b"])
    );
    let says: Vec<String> = mistakes(&html).into_iter().map(|(.., says)| says).collect();
    assert_eq!(
        says,
        [
            "2 data-option stand before the first data-decision: put each after the question it \
             answers"
        ]
    );
}

#[test]
fn names_each_mistake_with_its_decision_and_keeps_the_decisions_that_are_right() {
    let long = "x".repeat(121);
    let html = [
        "<p data-option=stray>".to_owned(),
        asking("Right?", &["a", "b"]),
        asking("Alone?", &["a"]),
        asking("Seven?", &["1", "2", "3", "4", "5", "6", "7"]),
        asking("Alike?", &["a: one", "a: two"]),
        asking("Both?", &["a (recommended)", "b (recommended)"]),
        asking("Right?", &["c", "d"]),
        asking(" ", &["a", "b"]),
        asking(&long, &["a", "b"]),
        asking("Right too?", &["1", "2", "3", "4", "5", "6"]),
    ]
    .concat();
    let right: Vec<u32> = asks(&html).decisions.iter().map(|it| it.number).collect();
    assert_eq!(right, [1, 9]);
    let of = |number, question: &str, says: &str| {
        (Some(number), Some(question.to_owned()), says.to_owned())
    };
    assert_eq!(
        mistakes(&html),
        [
            (
                None,
                None,
                "1 data-option stands before the first data-decision: put each after the \
                 question it answers"
                    .to_owned()
            ),
            of(
                2,
                "Alone?",
                "a decision has from 2 to 6 data-option after it, not 1"
            ),
            of(
                3,
                "Seven?",
                "a decision has from 2 to 6 data-option after it, not 7"
            ),
            of(
                4,
                "Alike?",
                "two options have the same answer: the human couldn't tell which they pick"
            ),
            of(
                5,
                "Both?",
                "more than one option ends with (recommended): recommend one, or none"
            ),
            of(
                6,
                "Right?",
                "the page asks this question twice: an answer couldn't say which it is for"
            ),
            (
                Some(7),
                None,
                "the decision has no words: write the question in data-decision".to_owned()
            ),
            of(
                8,
                &"x".repeat(120),
                "the question is 121 characters, over the 120 it may be: ask it short, and say the \
                 rest in the page"
            ),
        ]
    );
}

#[test]
fn holds_an_answer_to_the_length_a_question_s_option_may_have() {
    let label = |long: usize| "l".repeat(long);
    let whole = |long: usize| format!("a: {}", "w".repeat(long - 3));
    let says = |option: &str| mistakes(&asking("Q?", &["b", option])).pop().unwrap().2;
    assert!(says(&label(81)).starts_with("an option's answer is 81 characters, over the 80"));
    assert!(says(&whole(201)).starts_with("an option is 201 characters, over the 200"));
    let html = asking("Q?", &["b", &label(80), &whole(200)]);
    assert_eq!(mistakes(&html), []);
}

#[test]
fn says_that_a_page_has_too_many_decisions_and_reads_no_more_than_it_may_have() {
    let page = |many: usize| -> String {
        (0..many)
            .map(|n| asking(&format!("Q{n}?"), &["a", "b"]))
            .collect()
    };
    assert_eq!(asks(&page(30)).mistakes, []);
    let asks = asks(&page(31));
    assert_eq!(asks.decisions.len(), 30);
    assert_eq!(
        asks.mistakes[0].says,
        "the page has 31 decisions, over the 30 it may have"
    );
}

/// What an answer names changes with every word a person was shown, and with nothing else.
#[test]
fn stands_for_the_question_and_its_answers_and_nothing_around_them() {
    let shown = |html: &str| asks(html).decisions[0].shown.clone();
    let first = shown(&asking("Q?", &["a: one", "b"]));
    let around = format!("<h1>New</h1>{}<p>More", asking("Q?", &["a: one", "b"]));
    assert_eq!(shown(&around), first);
    let others = [
        asking("Q??", &["a: one", "b"]),
        asking("Q?", &["a: two", "b"]),
        asking("Q?", &["a: one (recommended)", "b"]),
        asking("Q?", &["b", "a: one"]),
        asking("Q?", &["a: one", "b", "c"]),
    ];
    for other in others {
        assert_ne!(shown(&other), first, "{other}");
    }
}

#[test]
fn takes_only_a_file_named_as_a_web_page_for_one() {
    let is = |name: &str| is_page(Path::new(name));
    assert!(is("t/a.html") && is("t/a.HTM"));
    assert!(!is("t/a.md") && !is("t/html") && !is("t/a.html.md"));
}

#[test]
fn prints_how_long_a_page_s_words_are_and_not_what_they_say() {
    let html = [
        asking("secret?", &["hush: quiet", "b"]),
        asking("secret?", &[]),
    ]
    .concat();
    let printed = format!("{:?}", asks(&html));
    for word in ["secret", "hush", "quiet", "twice"] {
        assert!(!printed.contains(word), "{printed}");
    }
}
