//! `POST /v1/escalations`, its cases ported from the TypeScript daemon's tests.

use bazhen_daemon::layer::{AppendError, AttentionItem, AttentionTurn};
use bazhen_protocol::ids::AttentionId;
use bazhen_protocol::mail::AttentionKind;
use bazhen_protocol::mail_events::{AttentionClosedReason, AttentionOpened};

use super::routes::{router, send};
use super::*;

/// Asks, as `caller`, that `summary` be put in the human's inbox.
pub(super) fn escalate_as(
    f: &Fixture,
    by: Option<&AgentId>,
    key: &str,
    summary: &str,
) -> (u16, Value) {
    let body = json!({ "idempotencyKey": key, "summary": summary });
    let response = f.runtime.block_on(escalate(
        State(f.core.clone()),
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
fn refuses_a_sixth_open_escalation_and_takes_one_once_one_is_dismissed() {
    let f = fixture();
    let asks = |key: &str| escalate_as(&f, Some(&f.to), key, "Why?");
    let ids = ["e0", "e1", "e2", "e3", "e4"].map(|key| raised_id(&asks(key)));
    let sixth = refused(&asks("e5"));
    let first = AttentionId::parse(&ids[0]).unwrap();
    on_store(&f, move |store| {
        store.write(|w| w.close_attention(&first, AttentionClosedReason::Dismissed, "user"))
    })
    .unwrap();
    assert_eq!((sixth, asks("e6").0), (five_wait(), 200));
}

/// The refusal of an escalation past the most that may wait.
fn five_wait() -> (u16, String) {
    let said = "5 of your escalations wait for answers already";
    (409, said.to_owned())
}

#[test]
fn never_counts_an_open_item_of_another_kind_on_the_agent() {
    let f = fixture();
    let agent = f.to.clone();
    on_store(&f, move |store| {
        store.write(|w| {
            w.open_attention(AttentionOpened {
                agent_id: agent,
                summary: "Task done.".to_owned(),
                kind: Some(AttentionKind::TaskDone),
                task_id: None,
                message_id: None,
                tool_use_id: None,
                main_agent: true,
                detail: None,
            })
        })
    })
    .unwrap();
    for key in ["e0", "e1", "e2", "e3", "e4"] {
        raised_id(&escalate_as(&f, Some(&f.to), key, "Why?"));
    }
    assert_eq!(
        refused(&escalate_as(&f, Some(&f.to), "e5", "Why?")),
        five_wait()
    );
}

#[test]
fn counts_a_subtask_that_fell_to_the_human_toward_its_agents_cap() {
    let f = fixture();
    let (_, lead, sub) = leading_a_subtask(&f, &f.to);
    taken_off(&f, &lead);
    fallen(&f, &f.to, &sub);
    let lifted: Vec<Option<String>> = escalations(&f).into_iter().map(|e| e.2).collect();
    for key in ["e0", "e1", "e2", "e3"] {
        raised_id(&escalate_as(&f, Some(&f.to), key, "Why?"));
    }
    assert_eq!(
        (lifted, refused(&escalate_as(&f, Some(&f.to), "e4", "Why?"))),
        (vec![Some(sub)], five_wait())
    );
}

#[test]
fn refuses_a_question_longer_than_the_inbox_shows_whole_saying_where_to_put_it() {
    let f = fixture();
    let long = "x".repeat(501);
    assert_eq!(
        (
            refused(&escalate_as(&f, Some(&f.to), "e", &long)),
            escalations(&f)
        ),
        (
            (
                400,
                "the question is 501 characters, over the 500 one may be: put it in a note on \
                 the task (bazhen tasks note) and ask about that"
                    .to_owned()
            ),
            vec![]
        )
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
fn shows_the_human_an_escalation_on_one_line_without_control_characters_and_refuses_none_left() {
    let f = fixture();
    raised_id(&escalate_as(
        &f,
        Some(&f.to),
        "e1",
        "red\u{1b}[31m alert\u{7}\u{2028}now",
    ));
    raised_id(&escalate_as(&f, Some(&f.peer), "e2", &"x".repeat(500)));
    let summaries: Vec<String> = escalations(&f).into_iter().map(|e| e.3).collect();
    assert_eq!(
        (
            summaries,
            refused(&escalate_as(&f, Some(&f.to), "e3", "\u{7}\u{1b}",))
        ),
        (
            vec!["red [31m alert now".to_owned(), "x".repeat(500)],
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
