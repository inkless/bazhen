//! A question about a page: asked with `page` on `POST /v1/escalations`, counted as the page is
//! answered, and closed once all it asks is.

use std::path::Path;

use super::escalate::{escalations, offer_as, raised_id, turned, withdraw_as};
use super::folders::notebook;
use super::page_answers::write;
use super::routes::{router, send};
use super::*;

const PAGE: &str = "tasks/T-1/a b.html";
const ADDRESS: &str = "tasks/T-1/a%20b.html";

/// A page that asks each of `questions`, to be answered Yes or No.
fn page(questions: &[&str]) -> String {
    let ask = |it: &&str| {
        format!("<h2 data-decision='{it}'>?</h2><p data-option=Yes>y</p><p data-option=No>n</p>")
    };
    questions.iter().map(ask).collect()
}

/// `by`'s question about the file at `path` in the notebook, under `key`.
fn asks_about(f: &Fixture, by: &AgentId, key: &str, path: &str) -> (u16, Value) {
    let page = notebook(f).join(path);
    let body = json!({ "idempotencyKey": key, "summary": "How should it look?", "page": page });
    offer_as(f, Some(by), &body)
}

fn get(f: &Fixture, path: &str) -> Value {
    let (status, answer) = send(f, &router(f, true), "GET", path, None);
    assert_eq!(status, 200, "{answer}");
    answer
}

/// The page's decisions as the panel is told them.
fn read(f: &Fixture) -> Value {
    get(f, &format!("/v1/notebook-decisions/{ADDRESS}"))
}

/// The human's Yes to each decision of the page that asks one of `questions`, sent to `to`.
fn says_yes(f: &Fixture, to: &AgentId, questions: &[&str]) -> u16 {
    says_yes_beside(f, to, questions, &[])
}

/// The same, sent by a browser that shows each decision that asks one of `open` as open.
fn says_yes_beside(f: &Fixture, to: &AgentId, questions: &[&str], open: &[&str]) -> u16 {
    let decisions = read(f)["decisions"].as_array().unwrap().clone();
    let of = |those: &[&str]| -> Vec<Value> {
        let is_one = |it: &&Value| those.contains(&it["question"].as_str().unwrap());
        let shown = decisions.iter().filter(is_one);
        shown.map(|it| it["shown"].clone()).collect()
    };
    let yes = |shown: Value| json!({ "shown": shown, "pick": "Yes" });
    let answers: Vec<_> = of(questions).into_iter().map(yes).collect();
    let body = json!({
        "idempotencyKey": format!("{to}{questions:?}"), "address": ADDRESS,
        "agentId": to.as_str(), "answers": answers, "open": of(open),
    });
    let answers = "/v1/notebook-answers";
    send(f, &router(f, true), "POST", answers, Some(&body)).0
}

/// The ids of the questions that are open.
fn open(f: &Fixture) -> Vec<String> {
    escalations(f).into_iter().map(|(id, ..)| id).collect()
}

/// A card about a page: its question's id, how many decisions the page has and how many of them are
/// answered, and those it names with whether each is.
type Card = (String, u64, u64, Vec<(String, bool)>);

fn cards(f: &Fixture) -> Vec<Card> {
    let view = get(f, "/v1/views/work.asked_pages");
    let decision = |it: &Value| {
        let question = it["question"].as_str().unwrap().to_owned();
        (question, it["isAnswered"].as_bool().unwrap())
    };
    let card = |it: &Value| {
        assert_eq!(it["address"], ADDRESS);
        (
            it["id"].as_str().unwrap().to_owned(),
            it["decisionCount"].as_u64().unwrap(),
            it["answeredCount"].as_u64().unwrap(),
            it["decisions"]
                .as_array()
                .unwrap()
                .iter()
                .map(decision)
                .collect(),
        )
    };
    let pages = view["body"]["lists"]["pages"].as_array();
    pages.unwrap().iter().map(card).collect()
}

fn named(decisions: &[(&str, bool)]) -> Vec<(String, bool)> {
    decisions
        .iter()
        .map(|&(q, is)| (q.to_owned(), is))
        .collect()
}

#[test]
fn asks_about_a_page_once_and_shows_what_it_asks_on_the_card() {
    let f = fixture();
    write(&f, PAGE, &page(&["Go?", "When?"]));
    let asked = asks_about(&f, &f.to, "e", PAGE);
    let id = raised_id(&asked);
    assert_eq!(asks_about(&f, &f.to, "e", PAGE), asked);
    assert_eq!(
        cards(&f),
        [(id.clone(), 2, 0, named(&[("Go?", false), ("When?", false)]))]
    );
    assert_eq!(
        read(&f)["asked"],
        json!([{ "attentionId": id, "agentId": f.to.as_str(), "answered": [] }])
    );
}

#[test]
fn asks_nothing_about_a_page_with_mistakes_and_names_each() {
    let f = fixture();
    let html = "<h2 data-decision='Go?'>?</h2><p data-option=Yes>y</p>\
                <h2 data-decision='When?'>?</h2><p data-option=Soon>s</p><p data-option=Soon>s</p>";
    write(&f, PAGE, html);
    let says = "nothing was asked, as the page has mistakes:\n\
                - 1. \"Go?\": a decision has from 2 to 6 data-option after it, not 1\n\
                - 2. \"When?\": two options have the same answer: the human couldn't tell which they \
                pick";
    assert_eq!(
        (
            refused(&asks_about(&f, &f.to, "e", PAGE)),
            open(&f),
            cards(&f)
        ),
        ((400, says.to_owned()), vec![], vec![])
    );
}

#[test]
fn asks_nothing_about_a_file_that_isn_t_a_page_with_decisions_in_the_notebook() {
    let f = fixture();
    write(&f, "tasks/T-1/plain.html", "<p>x");
    write(&f, "tasks/T-1/a.md", "x");
    let why = |path: &str| {
        let (status, says) = refused(&asks_about(&f, &f.to, path, path));
        (status, says.split(':').next().unwrap().to_owned())
    };
    let none = |at: &Path| format!("no file of the notebook is at \"{}\"", at.display());
    assert_eq!(
        [
            why("tasks/T-1/plain.html"),
            why("tasks/T-1/a.md"),
            why("tasks/T-1/gone.html"),
            why("/etc/hosts"),
        ],
        [
            (400, "the page asks nothing".to_owned()),
            (
                400,
                "only a web page, an .html file, has decisions".to_owned()
            ),
            (400, none(&notebook(&f).join("tasks/T-1/gone.html"))),
            (400, none(Path::new("/etc/hosts"))),
        ]
    );
    assert_eq!(open(&f), Vec::<String>::new());
}

#[test]
fn refuses_answers_to_pick_beside_a_page() {
    let f = fixture();
    write(&f, PAGE, &page(&["Go?"]));
    let body = json!({
        "idempotencyKey": "e", "summary": "Go?", "options": ["Yes", "No"],
        "page": notebook(&f).join(PAGE),
    });
    let says = "a question about a page takes no option: the page has the answers to pick";
    assert_eq!(
        (refused(&offer_as(&f, Some(&f.to), &body)), open(&f)),
        ((400, says.to_owned()), vec![])
    );
}

#[test]
fn refuses_an_agent_s_second_question_about_a_page_while_its_first_is_open() {
    let f = fixture();
    write(&f, PAGE, &page(&["Go?"]));
    let first = raised_id(&asks_about(&f, &f.to, "1", PAGE));
    let (status, says) = refused(&asks_about(&f, &f.to, "2", PAGE));
    assert_eq!((status, says.contains(&first)), (409, true), "{says}");
    let others = raised_id(&asks_about(&f, &f.peer, "3", PAGE));
    assert_eq!(open(&f), [first.clone(), others.clone()]);
    assert_eq!(withdraw_as(&f, Some(&f.to), "w", &first).0, 200);
    let again = raised_id(&asks_about(&f, &f.to, "4", PAGE));
    assert_eq!(open(&f), [others, again]);
}

#[test]
fn counts_what_was_answered_and_closes_the_question_once_all_is() {
    let f = fixture();
    write(&f, PAGE, &page(&["Go?", "When?"]));
    let id = raised_id(&asks_about(&f, &f.to, "e", PAGE));
    assert_eq!(says_yes(&f, &f.to, &["Go?"]), 200);
    assert_eq!(
        cards(&f),
        [(id.clone(), 2, 1, named(&[("Go?", true), ("When?", false)]))]
    );
    let shown = read(&f)["decisions"][0]["shown"].clone();
    assert_eq!(read(&f)["asked"][0]["answered"], json!([shown]));
    assert_eq!(says_yes(&f, &f.to, &["When?"]), 200);
    assert_eq!((open(&f), cards(&f)), (vec![], vec![]));
    let firsts: Vec<_> = bodies(&f)
        .iter()
        .map(|body| body.split(". Each").next().unwrap().to_owned())
        .collect();
    let says = |stands: &str| {
        format!(
            "The human answered decisions on the page \"tasks/T-1/a b.html\", for your question \
             {id}, which {stands}"
        )
    };
    assert_eq!(
        firsts,
        [says("stays open for the rest"), says("is closed now")]
    );
}

#[test]
fn says_which_question_the_human_s_answers_answer() {
    let f = fixture();
    write(&f, PAGE, &page(&["Go?"]));
    let id = raised_id(&asks_about(&f, &f.to, "e", PAGE));
    assert_eq!(says_yes(&f, &f.to, &["Go?"]), 200);
    let answers: Vec<Option<String>> = sql(&f, |db| {
        db.prepare("SELECT answers FROM mailbox")?
            .query_map((), |row| row.get(0))?
            .collect()
    });
    assert_eq!(answers, [Some(id)]);
}

#[test]
fn answers_sent_to_another_agent_close_the_question_and_its_agent_is_told_where_they_went() {
    let f = fixture();
    write(&f, PAGE, &page(&["Go?", "When?"]));
    let id = raised_id(&asks_about(&f, &f.to, "e", PAGE));
    assert_eq!(says_yes(&f, &f.to, &["Go?"]), 200);
    f.handed_to();
    let before = bodies(&f).len();
    assert_eq!(says_yes(&f, &f.peer, &["When?"]), 200);
    let told = &bodies(&f)[before..];
    assert_eq!(f.handed_to(), [f.peer.clone(), f.to.clone()]);
    assert!(!told[0].contains(&id), "{}", told[0]);
    let peer = f.peer.as_str();
    let start = format!(
        "Your question {id} is closed: the human answered every decision on the page \
         \"tasks/T-1/a b.html\". The answers went to:\n> 1. \"Go?\": you\n> 2. \"When?\": "
    );
    let rest = told[1].strip_prefix(&start).expect(&told[1]);
    assert!(rest.contains(peer) && !rest.contains("Yes"), "{rest}");
    assert_eq!((open(&f), told.len()), (vec![], 2));
}

#[test]
fn one_answer_counts_for_each_question_about_the_page() {
    let f = fixture();
    write(&f, PAGE, &page(&["Go?"]));
    raised_id(&asks_about(&f, &f.to, "1", PAGE));
    raised_id(&asks_about(&f, &f.peer, "2", PAGE));
    assert_eq!(says_yes(&f, &f.to, &["Go?"]), 200);
    assert_eq!((open(&f), bodies(&f).len()), (vec![], 2));
    assert_eq!(f.handed_to(), [f.to.clone(), f.peer.clone()]);
}

#[test]
fn a_decision_reworded_or_added_after_its_answer_is_open() {
    let f = fixture();
    write(&f, PAGE, &page(&["Go?", "When?"]));
    let id = raised_id(&asks_about(&f, &f.to, "e", PAGE));
    assert_eq!(says_yes(&f, &f.to, &["Go?"]), 200);
    write(&f, PAGE, &page(&["Go now?", "When?", "Who?"]));
    assert_eq!(says_yes(&f, &f.to, &["When?"]), 200);
    let decisions = named(&[("Go now?", false), ("When?", true), ("Who?", false)]);
    assert_eq!(cards(&f), [(id, 3, 1, decisions)]);
}

#[test]
fn a_decision_with_a_mistake_keeps_the_question_open() {
    let f = fixture();
    write(&f, PAGE, &page(&["Go?", "When?"]));
    let id = raised_id(&asks_about(&f, &f.to, "e", PAGE));
    let one = "<h2 data-decision='When?'>?</h2><p data-option=Soon>s</p>";
    write(&f, PAGE, &format!("{}{one}", page(&["Go?"])));
    assert_eq!(says_yes(&f, &f.to, &["Go?"]), 200);
    assert_eq!(
        cards(&f),
        [(id, 2, 1, named(&[("Go?", true), ("When?", false)]))]
    );
}

#[test]
fn an_open_question_shows_what_it_asks_however_many_were_closed_since() {
    let f = fixture();
    write(&f, PAGE, &page(&["Go?"]));
    let first = raised_id(&asks_about(&f, &f.peer, "first", PAGE));
    let closed: Vec<_> = (0..101)
        .map(|n| {
            let id = raised_id(&asks_about(&f, &f.to, &format!("{n}"), PAGE));
            assert_eq!(turned(&f, &id, "dismiss"), 200);
            id
        })
        .collect();
    let last = raised_id(&asks_about(&f, &f.to, "last", PAGE));
    let shown: Vec<_> = cards(&f).into_iter().map(|(id, ..)| id).collect();
    let kept = &closed[81..];
    assert_eq!(shown, [&[first][..], kept, &[last]].concat());
}

#[test]
fn an_answer_in_the_human_s_own_words_closes_the_question() {
    let f = fixture();
    write(&f, PAGE, &page(&["Go?", "When?"]));
    let id = raised_id(&asks_about(&f, &f.to, "1", PAGE));
    let path = format!("/v1/attention/{id}/reply");
    let body = json!({ "idempotencyKey": "r", "body": "All as you recommend." });
    assert_eq!(
        send(&f, &router(&f, true), "POST", &path, Some(&body)).0,
        200
    );
    assert_eq!((open(&f), &read(&f)["asked"]), (vec![], &Value::Null));
    // So it may ask about the page anew, and is what the next answer counts for.
    let again = raised_id(&asks_about(&f, &f.to, "2", PAGE));
    assert_eq!(read(&f)["asked"][0]["attentionId"], json!(again));
}

#[test]
fn an_answer_counts_again_once_its_decision_is_back_on_the_page() {
    let f = fixture();
    write(&f, PAGE, &page(&["Go?", "When?", "Who?"]));
    let id = raised_id(&asks_about(&f, &f.to, "e", PAGE));
    assert_eq!(says_yes(&f, &f.to, &["Go?"]), 200);
    write(&f, PAGE, &page(&["When?", "Who?"]));
    assert_eq!(says_yes(&f, &f.to, &["When?"]), 200);
    let decisions = named(&[("When?", true), ("Who?", false)]);
    assert_eq!(cards(&f), [(id, 2, 1, decisions)]);
    write(&f, PAGE, &page(&["Go?", "When?", "Who?"]));
    assert_eq!(says_yes(&f, &f.to, &["Who?"]), 200);
    assert_eq!((open(&f), bodies(&f).len()), (vec![], 3));
}

#[test]
fn names_no_decision_as_open_that_its_agent_has_an_answer_to() {
    let f = fixture();
    write(&f, PAGE, &page(&["Go?", "When?", "Who?"]));
    raised_id(&asks_about(&f, &f.to, "1", PAGE));
    assert_eq!(says_yes(&f, &f.to, &["Go?"]), 200);
    // For the second to ask it is open again, and so it is for the human.
    raised_id(&asks_about(&f, &f.peer, "2", PAGE));
    let open = ["Go?", "Who?"];
    assert_eq!(says_yes_beside(&f, &f.to, &["When?"], &open), 200);
    let told = bodies(&f).pop().unwrap();
    let left = told.split("nothing answered there:\n").nth(1);
    assert_eq!(left, Some("> 3. \"Who?\""), "{told}");
}

#[test]
fn an_answer_names_each_question_of_its_agent_that_it_answers() {
    let f = fixture();
    write(&f, PAGE, &page(&["Go?"]));
    let first = raised_id(&asks_about(&f, &f.to, "1", PAGE));
    assert_eq!(turned(&f, &first, "dismiss"), 200);
    let second = raised_id(&asks_about(&f, &f.to, "2", PAGE));
    assert_eq!(turned(&f, &first, "reopen"), 200);
    assert_eq!(says_yes(&f, &f.to, &["Go?"]), 200);
    let told = bodies(&f).pop().unwrap();
    let both = format!(
        ", for your questions {first}, which is closed now, and {second}, which is closed now. Each"
    );
    assert!(told.contains(&both), "{told}");
    assert_eq!(open(&f), Vec::<String>::new());
}

#[test]
fn a_dismissed_question_comes_back_with_what_was_answered() {
    let f = fixture();
    write(&f, PAGE, &page(&["Go?", "When?"]));
    let id = raised_id(&asks_about(&f, &f.to, "e", PAGE));
    assert_eq!(says_yes(&f, &f.to, &["Go?"]), 200);
    let before = (cards(&f), read(&f)["asked"].clone());
    assert_eq!(before.1.as_array().map(Vec::len), Some(1));
    assert_eq!(turned(&f, &id, "dismiss"), 200);
    assert_eq!(read(&f)["asked"], Value::Null);
    assert_eq!(turned(&f, &id, "reopen"), 200);
    assert_eq!((cards(&f), read(&f)["asked"].clone()), before);
}

#[test]
fn shows_the_first_four_open_decisions_of_a_page_with_more() {
    let f = fixture();
    write(&f, PAGE, &page(&["1?", "2?", "3?", "4?", "5?", "6?"]));
    let id = raised_id(&asks_about(&f, &f.to, "e", PAGE));
    assert_eq!(says_yes(&f, &f.to, &["2?"]), 200);
    let left = named(&[("1?", false), ("3?", false), ("4?", false), ("5?", false)]);
    assert_eq!(cards(&f), [(id, 6, 1, left)]);
}
