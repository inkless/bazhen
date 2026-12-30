//! `POST /v1/escalations`, its cases ported from the TypeScript daemon's tests, and taking a
//! question back.

use bazhen_daemon::layer::{AppendError, AttentionItem, AttentionTurn, PathId};
use bazhen_protocol::ids::AttentionId;
use bazhen_protocol::mail::AttentionKind;

use super::routes::{router, send};
use super::*;
use crate::page_decisions::Asking;
use crate::task_verbs::escalate::withdraw;

/// Asks, as `caller`, that `summary` be put in the human's inbox.
pub(super) fn escalate_as(
    f: &Fixture,
    by: Option<&AgentId>,
    key: &str,
    summary: &str,
) -> (u16, Value) {
    offer_as(f, by, &json!({ "idempotencyKey": key, "summary": summary }))
}

/// Sends `body` as `caller`'s escalation.
pub(super) fn offer_as(f: &Fixture, by: Option<&AgentId>, body: &Value) -> (u16, Value) {
    let response = f.runtime.block_on(escalate(
        State(Asking {
            core: f.core.clone(),
            pages: Arc::default(),
        }),
        Extension(caller(by.cloned())),
        Bytes::from(body.to_string()),
    ));
    let status = response.status().as_u16();
    let bytes = f
        .runtime
        .block_on(axum::body::to_bytes(response.into_body(), 1 << 20))
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// The id an escalation was raised as.
pub(super) fn raised_id(answer: &(u16, Value)) -> String {
    assert_eq!(answer.0, 200, "{}", answer.1);
    answer.1["attentionId"].as_str().unwrap().to_owned()
}

/// Each open escalation raised for the agent itself, its id, agent, task and summary, oldest
/// first.
pub(super) fn escalations(f: &Fixture) -> Vec<(String, String, Option<String>, String)> {
    sql(f, |db| {
        db.prepare(
            "SELECT a.id, a.agent_session_id, coalesce(a.task_id, e.task_id), a.summary
             FROM attention_items a LEFT JOIN escalations e ON e.attention_id = a.id
             WHERE a.kind = 'escalation' AND a.state = 'open' AND a.main_agent = 1
             ORDER BY a.created_event_id",
        )?
        .query_map((), |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .collect()
    })
}

/// `agent` as `task`'s lead, with a subtask it delegates under that assignment: the lead's
/// assignment and the subtask.
fn leading_a_subtask(f: &Fixture, agent: &AgentId) -> (String, String, String) {
    let task = made(f, "c", "b");
    let lead = granted_id(&assign_as(f, None, &task, "a", agent.as_str(), "lead"));
    let (status, sub) = create_as(f, Some(agent), &under("s", &task));
    assert_eq!(status, 200, "{sub}");
    (task, lead, sub["taskId"].as_str().unwrap().to_owned())
}

/// The item an earlier daemon raised on `agent` when `task`, which it delegated, fell to the human.
fn fallen(f: &Fixture, agent: &AgentId, task: &str) -> String {
    let (agent, task) = (agent.clone(), task.to_owned());
    f.runtime
        .block_on(crate::testing::system(f).write(move |tx| {
            let raised = tx.raise(crate::attention::ESCALATION, &agent, "It is yours now.")?;
            tx.execute(
                "INSERT INTO escalations (attention_id, task_id, fell) VALUES (?, ?, 1)",
                (raised.as_str(), &task),
            )?;
            Ok::<_, AppendError>(raised.as_str().to_owned())
        }))
        .unwrap()
        .unwrap()
}

#[test]
fn raises_an_agents_escalation_in_the_humans_inbox_answering_its_id() {
    let f = fixture();
    let id = raised_id(&escalate_as(&f, Some(&f.to), "e", "Pin 24 or 26?"));
    assert_eq!(
        escalations(&f),
        [(
            id,
            f.to.as_str().to_owned(),
            None,
            "Pin 24 or 26?".to_owned()
        )]
    );
}

#[test]
fn refuses_the_human_escalating_recording_nothing() {
    let f = fixture();
    let before = events(&f);
    assert_eq!(
        refused(&escalate_as(&f, None, "e", "Why?")),
        (403, "only an agent escalates".to_owned())
    );
    assert_eq!((events(&f), escalations(&f)), (before, Vec::new()));
}

#[test]
fn refuses_an_escalation_from_an_agent_gone() {
    let f = fixture();
    f.set_state(&f.peer.clone(), "lost");
    assert_eq!(
        refused(&escalate_as(&f, Some(&f.peer), "e", "Why?")),
        (404, format!("no agent {} that is open", f.peer))
    );
}

#[test]
fn puts_every_question_an_agent_asks_in_the_inbox_however_many_wait() {
    let f = fixture();
    let asked: Vec<String> = (0..12)
        .map(|n| raised_id(&escalate_as(&f, Some(&f.to), &format!("e{n}"), "Why?")))
        .collect();
    let open: Vec<String> = escalations(&f).into_iter().map(|e| e.0).collect();
    assert_eq!(open, asked);
}

/// Has `caller` take question `id` back, under `key`.
pub(super) fn withdraw_as(f: &Fixture, by: Option<&AgentId>, key: &str, id: &str) -> (u16, Value) {
    let response = f.runtime.block_on(withdraw(
        State(f.core.clone()),
        Extension(caller(by.cloned())),
        PathId(id.to_owned()),
        Bytes::from(json!({ "idempotencyKey": key }).to_string()),
    ));
    let status = response.status().as_u16();
    let bytes = f
        .runtime
        .block_on(axum::body::to_bytes(response.into_body(), 1 << 20))
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// How item `id` was closed, if it was, and who its latest event names.
fn closing(f: &Fixture, id: &str) -> (Option<String>, String) {
    let id = id.to_owned();
    sql(f, move |db| {
        db.query_row(
            "SELECT i.close_reason, e.actor FROM attention_items i
             JOIN events e ON e.id = i.updated_event_id WHERE i.id = ?",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
    })
}

#[test]
fn takes_back_an_agents_own_question_naming_it_and_mailing_no_one() {
    let f = fixture();
    let id = raised_id(&escalate_as(&f, Some(&f.to), "e", "Pin 24 or 26?"));
    let kept = raised_id(&escalate_as(&f, Some(&f.to), "e2", "Ship it?"));
    let before = bodies(&f).len();
    let first = withdraw_as(&f, Some(&f.to), "w", &id);
    let again = withdraw_as(&f, Some(&f.to), "w", &id);
    let open: Vec<String> = escalations(&f).into_iter().map(|e| e.0).collect();
    assert_eq!(
        (first.0, &again, open, closing(&f, &id), bodies(&f).len()),
        (
            200,
            &first,
            vec![kept],
            (Some("stale".to_owned()), f.to.as_str().to_owned()),
            before
        )
    );
}

#[test]
fn takes_back_no_item_but_an_open_question_its_caller_asked() {
    let f = fixture();
    let (.., sub) = leading_a_subtask(&f, &f.to);
    let fell = fallen(&f, &f.to, &sub);
    let agent = f.to.clone();
    let done = f
        .runtime
        .block_on(
            crate::testing::system(&f)
                .write(move |tx| tx.raise(crate::attention::TASK_DONE, &agent, "Done.")),
        )
        .unwrap()
        .unwrap();
    let theirs = raised_id(&escalate_as(&f, Some(&f.peer), "p", "Theirs?"));
    let over = raised_id(&escalate_as(&f, Some(&f.to), "o", "Over?"));
    let mine = raised_id(&escalate_as(&f, Some(&f.to), "m", "Mine?"));
    assert_eq!(turned(&f, &over, "dismiss"), 200);
    let before = events(&f);
    let none = |id: &str| (409, format!("you have no open question {id}"));
    let by = Some(&f.to);
    let answers = [
        (by, fell.as_str()),
        (by, done.as_str()),
        (by, &theirs),
        (by, "attn_nope"),
        (by, &over),
        (None, &mine),
    ]
    .map(|(by, id)| refused(&withdraw_as(&f, by, &format!("w-{id}"), id)));
    assert_eq!(
        (answers, events(&f)),
        (
            [
                none(&fell),
                none(done.as_str()),
                none(&theirs),
                none("attn_nope"),
                none(&over),
                (
                    403,
                    "only an agent takes back a question; you dismiss one".to_owned()
                ),
            ],
            before
        )
    );
}

#[test]
fn refuses_a_question_longer_than_the_inbox_shows_whole_saying_where_to_put_it() {
    let f = fixture();
    let ask = |length: usize| {
        let key = format!("e{length}");
        refused(&escalate_as(&f, Some(&f.to), &key, &"x".repeat(length)))
    };
    let says = |length: usize| {
        let why = format!(
            "the question is {length} characters, over the 500 one may be: put the rest in a file \
             of your task's folder, or your project's, and give the file's whole path, which is a \
             link there"
        );
        (400, why)
    };
    assert_eq!(
        ([ask(501), ask(2001)], escalations(&f)),
        ([says(501), says(2001)], vec![])
    );
}

#[test]
fn answers_a_replayed_escalation_as_it_first_did_and_refuses_its_key_for_another() {
    let f = fixture();
    let first = escalate_as(&f, Some(&f.to), "e", "Why?");
    assert_eq!(
        [
            escalate_as(&f, Some(&f.to), "e", "Why?"),
            escalate_as(&f, Some(&f.to), "e", "Why not?"),
        ]
        .map(|answer| (answer.0, answer.1)),
        [
            first.clone(),
            (
                409,
                json!({
                    "error": "conflict",
                    "message": "idempotency key e was first used for a different request"
                })
            ),
        ]
    );
    assert_eq!(escalations(&f).len(), 1);
}

#[test]
fn asks_in_a_first_line_of_at_most_120_characters_and_keeps_the_lines_below_it() {
    let f = fixture();
    let ask = |key: &str, summary: &str| escalate_as(&f, Some(&f.to), key, summary);
    let title = "é".repeat(120);
    let below = format!("{title}\n\nWhy:\n- {}\n- b", "x".repeat(300));
    raised_id(&ask("whole", &below));
    let long = format!("{title}?\n\nWhy");
    let says = "the first line is 121 characters, over the 120 it may be, as it is the title: put the \
                question alone there, and below it, after a line break, only what they need to \
                decide. Two decisions are two questions";
    let asked: Vec<String> = escalations(&f).into_iter().map(|e| e.3).collect();
    assert_eq!(
        (refused(&ask("long", &long)), asked),
        ((400, says.to_owned()), vec![below])
    );
}

/// What asking with `options`, under a key of their own, is refused with; empty where it isn't.
fn refused_with(f: &Fixture, options: &[&str]) -> String {
    let key: String = options.join("/").chars().take(100).collect();
    let body = json!({ "idempotencyKey": key, "summary": "Ship it?", "options": options });
    let answer = offer_as(f, Some(&f.to), &body);
    match answer.0 {
        200 => String::new(),
        _ => refused(&answer).1,
    }
}

/// What each question raised keeps to pick from, oldest first.
fn kept_asks(f: &Fixture) -> Vec<Option<Value>> {
    sql(f, |db| {
        db.prepare(
            "SELECT json_extract(payload, '$.asks') FROM events
             WHERE type = 'attention.opened' ORDER BY id",
        )?
        .query_map((), |row| row.get::<_, Option<String>>(0))?
        .map(|asks| asks.map(|asks| asks.map(|asks| serde_json::from_str(&asks).unwrap())))
        .collect()
    })
}

#[test]
fn keeps_the_answers_an_agent_offers_with_what_each_means_and_the_one_it_recommends() {
    let f = fixture();
    let options = [
        "Yes, at 10:30: the page\nis\u{202e}ready (Recommended)",
        " Not yet: I ask again: on Monday ",
        "No",
        "See https://a.example/x",
    ];
    let body = json!({ "idempotencyKey": "o", "summary": "Ship it?", "options": options });
    let first = offer_as(&f, Some(&f.to), &body);
    raised_id(&first);
    raised_id(&escalate_as(&f, Some(&f.to), "none", "Why?"));
    let other = json!({ "idempotencyKey": "o", "summary": "Ship it?", "options": ["Yes", "No"] });
    let option = |label: &str, why: Option<&str>, recommended: bool| json!({ "label": label, "why": why, "recommended": recommended });
    assert_eq!(
        (
            kept_asks(&f),
            offer_as(&f, Some(&f.to), &body) == first,
            offer_as(&f, Some(&f.to), &other).0
        ),
        (
            vec![
                Some(json!([{
                    "question": null,
                    "options": [
                        option("Yes, at 10:30", Some("the page is ready"), true),
                        option("Not yet", Some("I ask again: on Monday"), false),
                        option("No", None, false),
                        option("See https://a.example/x", None, false),
                    ],
                    "many": false,
                }])),
                None,
            ],
            true,
            409
        )
    );
}

#[test]
fn refuses_answers_the_human_could_not_pick_from_and_asks_nothing() {
    let f = fixture();
    let (label, long) = ("é".repeat(81), format!("Yes: {}", "é".repeat(196)));
    let says = [
        refused_with(&f, &["Yes"]),
        refused_with(&f, &["a", "b", "c", "d", "e"]),
        refused_with(&f, &["Yes", "\u{200b}: it is nothing"]),
        refused_with(&f, &["Yes: now", "Yes: later"]),
        refused_with(&f, &["Yes (recommended)", "No (recommended)"]),
        refused_with(&f, &["Yes", &label]),
        refused_with(&f, &["No", &long]),
    ];
    let starts = [
        "a question has from 2 to 4 options, or none, not 1:",
        "a question has from 2 to 4 options, or none, not 5:",
        "an option has no words to pick:",
        "two options have the same answer:",
        "more than one option ends with (recommended):",
        "an option's answer is 81 characters, over the 80 it may be:",
        "an option is 201 characters, over the 200 it may be:",
    ];
    let begun: Vec<bool> = says
        .iter()
        .zip(starts)
        .map(|(said, start)| said.starts_with(start))
        .collect();
    assert_eq!((begun, kept_asks(&f)), (vec![true; 7], vec![]), "{says:#?}");
    assert_eq!(
        refused_with(&f, &[&"é".repeat(80), &format!("Yes: {}", "é".repeat(195))]),
        ""
    );
}

#[test]
fn shows_the_human_an_escalation_without_control_characters_and_refuses_none_left() {
    let f = fixture();
    raised_id(&escalate_as(
        &f,
        Some(&f.to),
        "e1",
        "red\u{1b}[31m alert\u{7}\u{2028}now",
    ));
    raised_id(&escalate_as(
        &f,
        Some(&f.peer),
        "e2",
        &format!("Why?\n{}", "x".repeat(495)),
    ));
    let summaries: Vec<String> = escalations(&f).into_iter().map(|e| e.3).collect();
    assert_eq!(
        (
            summaries,
            refused(&escalate_as(&f, Some(&f.to), "e3", "\u{7}\u{1b}",))
        ),
        (
            vec![
                "red [31m alert now".to_owned(),
                format!("Why?\n{}", "x".repeat(495))
            ],
            (
                400,
                "the summary has nothing printable: say what the human should know".to_owned()
            )
        )
    );
}

/// Has the human `what` item `id`, "dismiss" it or "reopen" it: the status.
pub(super) fn turned(f: &Fixture, id: &str, what: &str) -> u16 {
    let path = match what {
        "reopen" => format!("/v1/needs/{id}/reopen"),
        _ => format!("/v1/attention/{id}/{what}"),
    };
    let key = json!({ "idempotencyKey": format!("{what}-{id}") });
    send(f, &router(f, true), "POST", &path, Some(&key)).0
}

#[test]
fn tells_the_agent_its_question_was_dismissed_and_that_it_is_open_again() {
    let f = fixture();
    let id = raised_id(&escalate_as(&f, Some(&f.to), "e", "Pin 24 or 26?"));
    let before = bodies(&f).len();
    f.handed_to();
    let answered = [turned(&f, &id, "dismiss"), turned(&f, &id, "reopen")];
    assert_eq!(
        (answered, &bodies(&f)[before..], f.handed_to()),
        (
            [200; 2],
            &[
                format!(
                    "Your question {id} was closed without an answer. This is not a yes. Go on \
                     with what doesn't need it."
                ),
                format!("Your question {id} is open again. The answer reaches you as a message."),
            ][..],
            vec![f.to.clone(); 2]
        )
    );
}

#[test]
fn tells_no_agent_of_a_subtask_that_fell_to_the_human_or_a_finished_task_dismissed() {
    let f = fixture();
    let (_, lead, sub) = leading_a_subtask(&f, &f.peer);
    taken_off(&f, &lead);
    let fell = fallen(&f, &f.peer, &sub);
    let peer = f.peer.clone();
    let done = f
        .runtime
        .block_on(
            crate::testing::system(&f)
                .write(move |tx| tx.raise(crate::attention::TASK_DONE, &peer, "Done.")),
        )
        .unwrap()
        .unwrap();
    let before = bodies(&f).len();
    let answered =
        [&fell, done.as_str()].map(|id| [turned(&f, id, "dismiss"), turned(&f, id, "reopen")]);
    assert_eq!((answered, bodies(&f).len()), ([[200; 2]; 2], before));
}

#[test]
fn dismisses_the_question_of_an_agent_gone_by_then_telling_no_one_with_no_failure() {
    let f = fixture();
    let id = raised_id(&escalate_as(&f, Some(&f.to), "e", "Pin 24 or 26?"));
    f.set_state(&f.to.clone(), "closed");
    let before = bodies(&f).len();
    let answered = [turned(&f, &id, "dismiss"), turned(&f, &id, "reopen")];
    // A hook that fails leaves the dismissal standing, so only the hook itself says it didn't.
    let item = AttentionItem {
        id: AttentionId::parse(&id).unwrap(),
        agent: f.to.clone(),
        kind: AttentionKind::Escalation,
        open: false,
        message_id: None,
        agent_state: None,
        task_id: None,
    };
    let told = f
        .runtime
        .block_on(crate::testing::system(&f).write(move |tx| {
            let event = tx.reads().latest_event_id()?;
            Ok::<_, AppendError>(
                crate::attention::on_attention(tx, &item, AttentionTurn::Dismissed, event)
                    .map_err(|err| err.to_string()),
            )
        }))
        .unwrap()
        .unwrap();
    assert_eq!(
        (answered, told, bodies(&f).len()),
        ([200; 2], Ok(Vec::new()), before)
    );
}
