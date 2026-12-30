//! `/v1/notebook-decisions` and `/v1/notebook-answers`: what a page asks, and the human's answers sent
//! to an agent.

use std::path::Path;
use std::time::{Duration, SystemTime};

use super::folders::notebook;
use super::routes::{router, send};
use super::*;
use crate::page_decisions::{Asking, Asks, Lasts, Pages, SLOW_FOR};

const PAGE: &str = "tasks/T-1/a b.html";
const ADDRESS: &str = "tasks/T-1/a%20b.html";
const HTML: &str = "<!doctype html><title>T</title>\
    <h2 data-decision='Go?'>Go</h2><p data-option='Yes: now (recommended)'>y<p data-option=No>n\
    <h2 data-decision='When?'>When</h2><p data-option=Soon>s<p data-option=Late>l";

pub(super) fn write(f: &Fixture, path: &str, text: &str) {
    let file = notebook(f).join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

fn asks(f: &Fixture, address: &str) -> (u16, Value) {
    let path = format!("/v1/notebook-decisions/{address}");
    send(f, &router(f, true), "GET", &path, None)
}

/// What stands for each decision of the page, in its order.
fn shown(f: &Fixture) -> Vec<String> {
    let (status, page) = asks(f, ADDRESS);
    assert_eq!(status, 200, "{page}");
    let shown = |it: &Value| it["shown"].as_str().unwrap().to_owned();
    page["decisions"]
        .as_array()
        .unwrap()
        .iter()
        .map(shown)
        .collect()
}

/// The answer No to the page's first decision, whose second is still open, under `key`.
fn says_no(f: &Fixture, key: &str) -> Value {
    let shown = shown(f);
    json!({
        "idempotencyKey": key, "address": ADDRESS, "agentId": f.to.as_str(),
        "answers": [{ "shown": shown[0], "pick": "No", "words": "not\nyet" }], "open": [shown[1]],
    })
}

fn sends(f: &Fixture, body: &Value) -> (u16, Value) {
    send(
        f,
        &router(f, true),
        "POST",
        "/v1/notebook-answers",
        Some(body),
    )
}

#[test]
fn shows_what_a_page_asks_to_decide() {
    let f = fixture();
    write(&f, PAGE, HTML);
    let (status, mut page) = asks(&f, ADDRESS);
    assert_eq!(status, 200, "{page}");
    for decision in page["decisions"].as_array_mut().unwrap() {
        assert_eq!(decision["shown"].take().as_str().map(str::len), Some(64));
    }
    let option = |label: &str, why: Value, recommended: bool| json!({ "label": label, "why": why, "recommended": recommended });
    assert_eq!(
        page,
        json!({
            "address": ADDRESS,
            "decisions": [
                {
                    "number": 1, "question": "Go?", "shown": null,
                    "options": [option("Yes", json!("now"), true), option("No", Value::Null, false)],
                },
                {
                    "number": 2, "question": "When?", "shown": null,
                    "options": [
                        option("Soon", Value::Null, false), option("Late", Value::Null, false),
                    ],
                },
            ],
            "mistakes": [],
        })
    );
}

#[test]
fn says_why_a_page_can_t_be_read_and_finds_none_that_isn_t_there() {
    let f = fixture();
    write(&f, "tasks/T-1/plain.html", "<p>x");
    write(&f, "tasks/T-1/deep.html", &"<div>".repeat(100_000));
    write(&f, "tasks/T-1/odd.html", "\0");
    write(&f, "tasks/T-1/large.html", &" ".repeat((10 << 20) + 1));
    let says = |name: &str| {
        let (status, page) = asks(&f, &format!("tasks/T-1/{name}"));
        assert_eq!((status, &page["decisions"]), (200, &json!([])), "{page}");
        page["mistakes"][0]["says"].clone()
    };
    assert_eq!(
        ["plain.html", "deep.html", "odd.html", "large.html"].map(says),
        [
            Value::Null,
            json!("the page's marks can't be read: the page nests its elements more than 512 deep"),
            json!("the file isn't a web page"),
            json!("the page is over the 10 MB one may be to have marks"),
        ]
    );
    let refused = |address| asks(&f, address).0;
    assert_eq!(
        ["tasks/T-1/gone.html", "../a.html", "tasks/T-1/a.md"].map(refused),
        [404, 404, 400]
    );
}

#[test]
fn sends_the_human_s_answers_to_the_agent_once_for_a_key_as_their_own_words() {
    let f = fixture();
    write(&f, PAGE, HTML);
    let body = says_no(&f, "k");
    let (status, sent) = sends(&f, &body);
    assert_eq!(status, 200, "{sent}");
    assert_eq!(sends(&f, &body), (200, sent.clone()));
    let queued: Vec<Value> = (f.mail().into_iter())
        .filter(|(kind, _)| kind == "mailbox.queued")
        .map(|(_, mail)| mail)
        .collect();
    assert_eq!(queued.len(), 1, "{queued:?}");
    assert_eq!(
        queued[0]["body"],
        "The human answered decisions on the page \"tasks/T-1/a b.html\". Each numbered line is the \
         page's question; below it is what the human picked or wrote, each further line of theirs set \
         in:\n> 1. \"Go?\"\n> Picked: \"No\"\n> Wrote: not\n>   yet\n\
         Still open on the page, with nothing answered there:\n\
         > 2. \"When?\""
    );
    let (message, agent) = (sent["messageId"].as_str().unwrap().to_owned(), f.to.clone());
    let row = sql(&f, move |db| {
        db.query_row(
            "SELECT agent_session_id, words, from_agent_id IS NULL AND NOT composed FROM mailbox
             WHERE id = ?",
            [message],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, bool>(2)?,
                ))
            },
        )
    });
    let words = "No\nnot\nyet";
    assert_eq!(row, (agent.as_str().to_owned(), words.to_owned(), true));
    let mut other = body;
    other["open"] = json!([]);
    assert_eq!(sends(&f, &other).0, 409);
}

#[test]
fn sends_nothing_once_the_page_asks_something_else_than_was_shown_or_is_gone() {
    let f = fixture();
    write(&f, PAGE, HTML);
    let first = says_no(&f, "first");
    assert_eq!(sends(&f, &first).0, 200);
    let before = f.mail().len();
    let body = says_no(&f, "k");
    write(&f, PAGE, &HTML.replace("now", "next week"));
    let (status, refused) = sends(&f, &body);
    assert_eq!((status, &refused["error"]), (409, &json!("conflict")));
    std::fs::remove_file(notebook(&f).join(PAGE)).unwrap();
    assert_eq!(sends(&f, &body).0, 409);
    assert_eq!(f.mail().len(), before);
    // What was sent before stays sent, also to a client that asks again.
    assert_eq!(sends(&f, &first).0, 200);
}

#[test]
fn sends_nothing_with_an_answer_the_page_doesn_t_offer_or_to_an_agent_that_is_gone() {
    let f = fixture();
    write(&f, PAGE, HTML);
    let mut body = says_no(&f, "k");
    body["answers"][0]["pick"] = json!("Maybe");
    assert_eq!(sends(&f, &body).0, 400);
    let body = says_no(&f, "k2");
    f.set_state(&f.to, "closed");
    let (status, refused) = sends(&f, &body);
    assert_eq!(status, 409, "{refused}");
    assert_eq!(bodies(&f), [] as [String; 0]);
}

#[test]
fn refuses_an_agent_that_would_answer_in_the_human_s_name() {
    let f = fixture();
    write(&f, PAGE, HTML);
    let asking = Asking {
        core: f.core.clone(),
        pages: Arc::default(),
    };
    let (status, refused) = f.answer(crate::page_answers::send(
        State(asking),
        Extension(caller(Some(f.launched_alone("other")))),
        Bytes::from(says_no(&f, "k").to_string()),
    ));
    assert_eq!((status, &refused["error"]), (403, &json!("forbidden")));
    assert_eq!(bodies(&f), [] as [String; 0]);
}

#[test]
fn reads_a_page_again_only_once_it_changed_and_never_trusts_a_change_just_made() {
    let f = fixture();
    write(&f, PAGE, HTML);
    let reader = f.core.folders().reader().unwrap().unwrap();
    let (page, pages) = (Path::new(PAGE), Pages::default());
    let mut read = 0;
    let mut look = |now: SystemTime| {
        let stamp = reader.stamp(page).unwrap();
        let asks = || {
            read += 1;
            Ok((Asks::default(), Lasts::UntilItChanges))
        };
        pages.kept(page, stamp, now, asks).unwrap();
        read
    };
    let (new, later) = (
        SystemTime::now(),
        SystemTime::now() + Duration::from_secs(60),
    );
    assert_eq!(
        [look(new), look(new), look(later), look(later)],
        [1, 2, 3, 3]
    );
    write(&f, PAGE, "<p>Another");
    assert_eq!([look(later), look(later)], [4, 4]);
}

/// How long a page takes depends on how busy the computer is, so it gets another look, but not at each
/// request, nor at each change of the file.
#[test]
fn reads_a_page_that_took_too_long_again_only_after_a_while() {
    let f = fixture();
    write(&f, PAGE, HTML);
    let reader = f.core.folders().reader().unwrap().unwrap();
    let (page, pages) = (Path::new(PAGE), Pages::default());
    let mut read = 0;
    let mut look = |now: SystemTime| {
        let stamp = reader.stamp(page).unwrap();
        let asks = || {
            read += 1;
            Ok((Asks::default(), Lasts::Shortly))
        };
        pages.kept(page, stamp, now, asks).unwrap();
        read
    };
    let new = SystemTime::now();
    let soon = new + SLOW_FOR / 2;
    assert_eq!([look(new), look(soon)], [1, 1]);
    write(&f, PAGE, "<p>Another");
    assert_eq!([look(soon), look(new + SLOW_FOR * 2)], [1, 2]);
}
