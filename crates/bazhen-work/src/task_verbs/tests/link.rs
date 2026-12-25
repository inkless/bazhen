//! `POST /v1/tasks/:id/link`: what a link on a task says, and who may say it.

use bazhen_protocol::edge::EdgeCheck;
use bazhen_protocol::tasks::{Link, LinkLabel};
use bazhen_protocol::views::Tone;

use super::super::link::GivenLabel;
use super::subtasks::{led, part_given, subtask};
use super::*;
use crate::{LINK_ADDRESS_MAX_CHARS, LINKS_MAX, LinkTaskRequest};

pub(super) const PULL: &str = "https://code.example/lark/pull/431";
pub(super) const OTHER: &str = "https://code.example/lark/pull/432";

/// Asks, as `by`, that `task` be linked as `body` says, over the key `key`.
pub(super) fn link_as(
    f: &Fixture,
    by: Option<&AgentId>,
    task: &str,
    key: &str,
    body: &Value,
) -> (u16, Value) {
    let mut body = body.clone();
    body["idempotencyKey"] = json!(key);
    f.answer(link(
        State(f.core.clone()),
        Extension(caller(by.cloned())),
        PathId(task.to_owned()),
        Bytes::from(body.to_string()),
    ))
}

/// Has the human put the one label `label` on the link at `address`.
pub(super) fn says(f: &Fixture, task: &str, key: &str, address: &str, label: &str) {
    let body = json!({ "address": address, "labels": [{ "text": label }] });
    let answer = link_as(f, None, task, key, &body);
    assert_eq!(answer.0, 200, "{}", answer.1);
}

pub(super) fn label(text: &str, tone: Tone) -> LinkLabel {
    let text = text.to_owned();
    LinkLabel { text, tone }
}

#[test]
fn changes_only_what_is_given_of_a_link_under_one_id_and_takes_it_off() {
    let f = fixture();
    let task = made(&f, "a", "b");
    let mut seen = Vec::new();
    for (key, body) in [
        (
            "1",
            json!({ "address": PULL, "name": " #431 ",
                "labels": [{ "text": " CI failing ", "tone": "danger" }, { "text": "p1" }] }),
        ),
        ("2", json!({ "address": OTHER })),
        (
            "3",
            json!({ "address": PULL, "labels": [{ "text": "merged", "tone": "positive" }] }),
        ),
        ("4", json!({ "address": PULL, "name": "the fix" })),
        ("5", json!({ "address": PULL, "labels": [] })),
        ("6", json!({ "address": PULL, "remove": true })),
    ] {
        let answer = link_as(&f, None, &task, key, &body);
        assert_eq!(answer.0, 200, "{}", answer.1);
        seen.push(f.detail(&task).links);
    }
    let failing = Link {
        id: seen[0][0].id.clone(),
        address: PULL.to_owned(),
        name: Some("#431".to_owned()),
        labels: vec![
            label("CI failing", Tone::Danger),
            label("p1", Tone::Neutral),
        ],
        not_read_since: None,
    };
    let plain = Link {
        id: seen[1][1].id.clone(),
        address: OTHER.to_owned(),
        name: None,
        labels: Vec::new(),
        not_read_since: None,
    };
    let merged = Link {
        labels: vec![label("merged", Tone::Positive)],
        ..failing.clone()
    };
    let named = Link {
        name: Some("the fix".to_owned()),
        ..merged.clone()
    };
    let bare = Link {
        labels: Vec::new(),
        ..named.clone()
    };
    assert_ne!(failing.id, plain.id);
    assert_eq!(
        seen,
        [
            vec![failing.clone()],
            vec![failing, plain.clone()],
            vec![merged, plain.clone()],
            vec![named, plain.clone()],
            vec![bare, plain.clone()],
            vec![plain],
        ]
    );
}

#[test]
fn records_each_change_to_a_link_once_a_key_and_nothing_when_nothing_changes() {
    let f = fixture();
    let task = made(&f, "a", "b");
    let body = json!({ "address": PULL, "labels": [{ "text": "ready" }] });
    let first = link_as(&f, None, &task, "k", &body);
    let id = f.detail(&task).links[0].id.clone();
    let answers = [
        link_as(&f, None, &task, "k", &body),
        link_as(&f, None, &task, "same", &body),
        link_as(&f, None, &task, "bare", &json!({ "address": PULL })),
        link_as(
            &f,
            None,
            &task,
            "off",
            &json!({ "address": PULL, "remove": true }),
        ),
    ];
    let other = link_as(&f, None, &task, "k", &json!({ "address": OTHER }));
    let recorded: Vec<(String, u64, Value)> = on_store(&f, |store| {
        let events = store.reads().events(0, 1000).unwrap().into_iter();
        let linked = events.filter(|e| e.kind.ends_with("linked"));
        linked
            .map(|e| (e.kind, e.id, serde_json::from_str(&e.payload).unwrap()))
            .collect()
    });
    let ids = |answer: &(u16, Value)| answer.1["eventIds"].as_array().unwrap().len();
    assert_eq!(answers[0], first);
    assert_eq!((answers.each_ref().map(ids), other.0), ([1, 0, 0, 1], 409));
    assert_eq!(
        recorded,
        [
            (
                "task.linked".to_owned(),
                first.1["eventIds"][0].as_u64().unwrap(),
                json!({ "id": id, "address": PULL, "name": null,
                    "labels": [{ "text": "ready", "tone": "neutral" }] })
            ),
            (
                "task.unlinked".to_owned(),
                answers[3].1["eventIds"][0].as_u64().unwrap(),
                json!({ "id": id, "address": PULL })
            ),
        ]
    );
}

#[test]
fn lets_an_agent_on_the_task_its_owner_or_the_human_link_it_and_no_other_agent() {
    let f = fixture();
    let (task, _) = led(&f, "p", &f.to);
    let sub = subtask(&part_given(&f, &f.to, "d", f.peer.as_str(), "worker", None));
    let stranger = f.launched_alone("stranger");
    let asks = [
        ("human", None, &task),
        ("owner", Some(&f.to), &sub),
        ("worker", Some(&f.peer), &sub),
        ("under", Some(&f.peer), &task),
        ("stranger", Some(&stranger), &sub),
    ]
    .map(|(key, by, task)| {
        let body = json!({ "address": PULL, "name": key });
        (key, refused(&link_as(&f, by, task, key, &body)))
    });
    let no = "only an agent on the task, its owner or the human links it".to_owned();
    assert_eq!(
        asks,
        [
            ("human", (200, String::new())),
            ("owner", (200, String::new())),
            ("worker", (200, String::new())),
            ("under", (403, no.clone())),
            ("stranger", (403, no)),
        ]
    );
}

#[test]
fn refuses_a_link_a_task_cant_have_and_records_nothing() {
    let f = fixture();
    let task = made(&f, "a", "b");
    for n in 0..LINKS_MAX {
        let body = json!({ "address": format!("{PULL}/{n}") });
        assert_eq!(link_as(&f, None, &task, &format!("n{n}"), &body).0, 200);
    }
    let unknown = "task_0190a1b2c3d47abc8def0123456789ff".to_owned();
    let before = events(&f);
    let answers = [
        (&task, json!({ "address": PULL })),
        (&task, json!({ "address": PULL, "remove": true })),
        (&unknown, json!({ "address": PULL })),
        (&task, json!({ "address": "lark/431" })),
    ]
    .iter()
    .enumerate()
    .map(|(n, (task, body))| refused(&link_as(&f, None, task, &format!("k{n}"), body)))
    .collect::<Vec<_>>();
    let none = "the task has no link at that address".to_owned();
    assert_eq!(
        (answers, events(&f)),
        (
            vec![
                (409, "a task has 10 links at most".to_owned()),
                (409, none),
                (404, format!("no task {unknown}")),
                (
                    400,
                    "address is an http or https address of at most 1000 characters, all of \
                     them ASCII, with no spaces or quotes"
                        .to_owned()
                ),
            ],
            before
        )
    );
    let full = link_as(
        &f,
        None,
        &task,
        "full",
        &json!({
            "address": format!("{PULL}/0"), "name": "still changes"
        }),
    );
    assert_eq!(full.0, 200, "{}", full.1);
}

#[test]
fn takes_a_link_as_long_as_it_may_be_and_refuses_what_could_disguise_its_line() {
    let asked = |change: &dyn Fn(&mut LinkTaskRequest)| {
        let mut request = LinkTaskRequest {
            idempotency_key: "k".to_owned(),
            address: PULL.to_owned(),
            name: None,
            labels: None,
            remove: None,
        };
        change(&mut request);
        request.checked().is_ok()
    };
    let address = |n: usize| format!("https://{}", "a".repeat(n - "https://".len()));
    let labels = |n: usize, text: &str| {
        Some(vec![
            GivenLabel {
                text: text.to_owned(),
                tone: None
            };
            n
        ])
    };
    let taken = [
        asked(&|r| r.address = address(LINK_ADDRESS_MAX_CHARS)),
        asked(&|r| r.address = "http://localhost:8080".to_owned()),
        asked(&|r| r.name = Some("é".repeat(40))),
        asked(&|r| r.labels = labels(5, &"é".repeat(40))),
        asked(&|r| r.remove = Some(true)),
    ];
    let refused = [
        asked(&|r| r.address = address(LINK_ADDRESS_MAX_CHARS + 1)),
        asked(&|r| r.address = "javascript:alert(1)".to_owned()),
        asked(&|r| r.address = "https://".to_owned()),
        asked(&|r| r.address = "https:///pull".to_owned()),
        asked(&|r| r.address = format!("{PULL} x")),
        asked(&|r| r.address = format!("{PULL}/é")),
        asked(&|r| r.address = format!("{PULL}\"")),
        asked(&|r| r.name = Some("é".repeat(41))),
        asked(&|r| r.name = Some(" ".to_owned())),
        asked(&|r| r.name = Some("a\nb".to_owned())),
        asked(&|r| r.labels = labels(1, &"é".repeat(41))),
        asked(&|r| r.labels = labels(1, "a\u{202e}b")),
        asked(&|r| r.labels = labels(6, "a")),
        asked(&|r| r.idempotency_key = String::new()),
        asked(&|r| {
            r.remove = Some(true);
            r.labels = Some(Vec::new());
        }),
    ];
    assert_eq!((taken, refused), ([true; 5], [false; 15]));
}

#[test]
fn shows_a_link_asked_for_by_how_long_its_words_are() {
    let asked: LinkTaskRequest = serde_json::from_value(json!({
        "idempotencyKey": "k", "address": "https://a.example/?t=s3cret", "name": "s3cret",
        "labels": [{ "text": "a s3cret", "tone": "danger" }]
    }))
    .unwrap();
    crate::testing::hides_the_secret(
        &asked,
        &["address: 27", "name: Some(6)", "text: 8", "Danger"],
    );
}

#[test]
fn takes_a_task_by_its_short_id_and_a_request_repeated_by_the_other_id_as_the_same() {
    let f = fixture();
    let task = made(&f, "a", "b");
    let body = json!({ "address": PULL, "name": "#431" });
    let first = link_as(&f, None, &f.called(&task), "k", &body);
    let again = link_as(&f, None, &task, "k", &body);
    assert_eq!(first.0, 200, "{}", first.1);
    assert_eq!((&again, f.detail(&task).links.len()), (&first, 1));
}

#[test]
fn links_a_finished_task_too() {
    let f = fixture();
    let task = made(&f, "a", "b");
    let ended = finish_as(&f, None, &task, &finishing("f", "done", None, false));
    assert_eq!(ended.0, 200, "{}", ended.1);
    says(&f, &task, "1", PULL, "merged");
    assert_eq!(
        f.detail(&task).links[0].labels,
        [label("merged", Tone::Neutral)]
    );
}

#[test]
fn sends_no_mail_about_a_link_to_the_agents_on_its_task() {
    let f = fixture();
    let task = made(&f, "made", "b");
    granted_id(&assign_as(
        &f,
        None,
        &task,
        "given",
        f.to.as_str(),
        "worker",
    ));
    let before = f.mail().len();
    says(&f, &task, "1", PULL, "CI failing");
    says(&f, &task, "2", PULL, "merged");
    assert_eq!(f.mail().len(), before);
}
