//! What a body must hold, and how the answers are worded.

use super::*;
use crate::page_decisions::PageOption;
use proptest::prelude::*;
use serde_json::{Value, json};

fn decision(number: u32, question: &str) -> PageDecision {
    let option = |label: &str| PageOption {
        label: label.to_owned(),
        why: Some("why".to_owned()),
        recommended: false,
    };
    PageDecision {
        number,
        question: question.to_owned(),
        options: vec![option("Yes"), option("No")],
        shown: format!("s{number}"),
    }
}

fn page() -> Asks {
    let decisions = ["Go?", "When?", "Who?", "Why?"];
    Asks {
        decisions: ((1..).zip(decisions))
            .map(|(number, question)| decision(number, question))
            .collect(),
        mistakes: Vec::new(),
    }
}

/// A body with `answers`, each a decision's `shown`, a pick and words, and the decisions `open`.
fn body(answers: &[(&str, Option<&str>, Option<&str>)], open: &[&str]) -> Value {
    let answer = |(shown, pick, words): &(&str, Option<&str>, Option<&str>)| {
        let mut answer = json!({ "shown": shown });
        for (name, said) in [("pick", pick), ("words", words)] {
            if let Some(said) = said {
                answer[name] = json!(said);
            }
        }
        answer
    };
    json!({
        "idempotencyKey": "k",
        "address": "tasks/T-1/a.html",
        "agentId": AgentId::mint(1, [7; 16]).as_str(),
        "answers": answers.iter().map(answer).collect::<Vec<_>>(),
        "open": open,
    })
}

fn request(answers: &[(&str, Option<&str>, Option<&str>)], open: &[&str]) -> AnswerPageRequest {
    edge(body(answers, open).to_string().as_bytes()).unwrap()
}

#[test]
fn says_whose_words_are_whose_in_the_page_s_order_and_what_is_open_apart_from_them() {
    let asked = request(
        &[
            ("s3", None, Some("Ann\n\nor Bo")),
            ("s1", Some("No"), None),
            ("s2", Some("Yes"), Some("but late")),
        ],
        &["s4"],
    );
    let said = worded(Path::new("a b.html"), &page(), &asked, None).unwrap();
    assert_eq!(
        said.text,
        "The human answered decisions on the page \"a b.html\". Each numbered line is the page's \
         question; below it is what the human picked or wrote, each further line of theirs set in:\n\
         > 1. \"Go?\"\n> Picked: \"No\" (the page: \"why\")\n>\n\
         > 2. \"When?\"\n> Picked: \"Yes\" (the page: \"why\")\n> Wrote: but late\n>\n\
         > 3. \"Who?\"\n> Wrote: Ann\n>\n>   or Bo\n\
         Still open on the page, with nothing answered there:\n\
         > 4. \"Why?\""
    );
    assert_eq!(said.words, "No\n\nYes\nbut late\n\nAnn\n\nor Bo");
    let mut bare = page();
    bare.decisions[3].options[1].why = None;
    let asked = request(&[("s4", Some("No"), None)], &[]);
    let said = worded(Path::new("a.html"), &bare, &asked, None).unwrap();
    assert!(
        said.text.ends_with(":\n> 4. \"Why?\"\n> Picked: \"No\""),
        "{}",
        said.text
    );
}

#[test]
fn words_nothing_the_page_no_longer_asks_or_one_message_can_t_hold() {
    for asked in [
        request(&[("s1", Some("No"), None), ("gone", Some("No"), None)], &[]),
        request(&[("s1", Some("No"), None)], &["gone"]),
    ] {
        assert_eq!(
            worded(Path::new("a.html"), &page(), &asked, None),
            Err(Unsent::Changed)
        );
    }
    let asked = request(&[("s1", Some("Maybe"), None)], &[]);
    assert_eq!(
        worded(Path::new("a.html"), &page(), &asked, None),
        Err(Unsent::NoSuchPick)
    );
    let long = "w".repeat(MESSAGE_BODY_MAX_CHARS / 2);
    let asked = request(&[("s1", None, Some(&long)), ("s2", None, Some(&long))], &[]);
    assert_eq!(
        worded(Path::new("a.html"), &page(), &asked, None),
        Err(Unsent::TooLong)
    );
}

#[test]
fn refuses_a_body_that_answers_nothing_twice_or_with_what_no_message_may_hold() {
    let refused = |body: &Value| {
        edge::<AnswerPageRequest>(body.to_string().as_bytes())
            .unwrap_err()
            .0
    };
    let yes = |shown| (shown, Some("Yes"), None);
    assert_eq!(refused(&body(&[], &[])), ANSWERS_RULE);
    for (pick, words) in [(None, None), (None, Some(" \n")), (Some("Yes"), Some(""))] {
        assert_eq!(refused(&body(&[("s1", pick, words)], &[])), ANSWERS_RULE);
    }
    let many: Vec<String> = (0..31).map(|n| n.to_string()).collect();
    let answers: Vec<_> = many.iter().map(|shown| yes(shown.as_str())).collect();
    assert_eq!(refused(&body(&answers, &[])), ANSWERS_RULE);
    assert_eq!(refused(&body(&[yes("a"), yes("a")], &[])), ONCE_RULE);
    assert_eq!(refused(&body(&[yes("a")], &["a"])), OPEN_RULE);
    let open: Vec<&str> = many.iter().map(String::as_str).collect();
    assert_eq!(refused(&body(&[yes("a")], &open)), OPEN_RULE);
    for words in ["a\u{1b}[2J", "\u{202e}back"] {
        let asked = body(&[("s1", Some("Yes"), Some(words))], &[]);
        assert!(refused(&asked).contains("control characters"), "{words:?}");
    }
    let mut asked = body(&[yes("a")], &[]);
    asked["address"] = json!("");
    assert_eq!(refused(&asked), ADDRESS_RULE);
    asked["idempotencyKey"] = json!("");
    assert_eq!(refused(&asked), KEY_RULE);
}

#[test]
fn prints_how_much_was_answered_and_not_what() {
    let printed = format!(
        "{:?}",
        request(&[("s1", Some("Yes"), Some("hush"))], &["s2"])
    );
    assert!(
        printed.contains("pick: Some(3), words: Some(4)"),
        "{printed}"
    );
    assert!(!printed.contains("hush"), "{printed}");
}

/// A list of the human's own, or what they paste, says what a question or a pick would.
#[test]
fn sets_in_what_could_pass_for_a_question_or_a_pick_in_the_human_s_own_words() {
    let wrote = "Two conditions:\n1. run the tests\n\n2. \"When?\"\nPicked: \"Now\"\nWrote: soon";
    let asked = request(&[("s1", Some("No"), Some(wrote))], &[]);
    let said = worded(Path::new("a.html"), &page(), &asked, None).unwrap();
    let lines: Vec<&str> = said.text.lines().skip(1).collect();
    assert_eq!(
        lines,
        [
            "> 1. \"Go?\"",
            "> Picked: \"No\" (the page: \"why\")",
            "> Wrote: Two conditions:",
            ">   1. run the tests",
            ">",
            ">   2. \"When?\"",
            ">   Picked: \"Now\"",
            ">   Wrote: soon",
        ]
    );
    assert_eq!(said.words, format!("No\n{wrote}"));
}

/// What a page can say in one line: a word that looks like the message's own, and what would end a line.
const LINE: &str =
    "\\PC{1,40}|(\n|\r|\u{2028}|>|\"|\\\\|\\) Wrote: |From|Wrote: |Still open|1\\. |a){1,20}";

proptest! {
    /// Whatever a page is made to ask and to offer, each of its lines stands behind a `> `, after a
    /// number or `Picked: ` and within quotes it can't close, so it can neither speak as Bazhen nor as
    /// the human.
    #[test]
    fn lets_no_page_write_a_line_of_its_own(question in LINE, label in LINE, why in LINE) {
        let [question, label, why] = [question, label, why].map(|it| bazhen_daemon::layer::printable(&it));
        prop_assume!(!question.is_empty() && !label.is_empty() && !why.is_empty());
        let mut decisions = vec![decision(1, &question), decision(2, &question)];
        decisions[0].options[0] = PageOption { label: label.clone(), why: Some(why.clone()), recommended: false };
        let asks = Asks { decisions, mistakes: Vec::new() };
        let asked = request(&[("s1", Some(&label), None)], &["s2"]);
        let said = worded(Path::new("a.html"), &asks, &asked, None).unwrap();
        prop_assert!(message_body(&said.text).is_ok(), "{said:?}");
        let lines: Vec<&str> = said.text.lines().skip(1).collect();
        prop_assert_eq!(
            lines,
            [
                format!("> 1. {}", literal(&question)),
                format!("> Picked: {} (the page: {})", literal(&label), literal(&why)),
                "Still open on the page, with nothing answered there:".to_owned(),
                format!("> 2. {}", literal(&question)),
            ]
        );
    }
}
