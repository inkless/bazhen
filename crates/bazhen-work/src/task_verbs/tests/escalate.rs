//! `POST /v1/escalations`, its cases ported from the TypeScript daemon's tests.

use bazhen_daemon::layer::{AppendError, AttentionItem, AttentionTurn};
use bazhen_protocol::ids::AttentionId;
use bazhen_protocol::mail::AttentionKind;
use bazhen_protocol::mail_events::{AttentionClosedReason, AttentionOpened};

use super::routes::{router, send};
use super::*;

/// Asks, as `caller`, that `summary` be put in the human's inbox, about `task` when it names one.
pub(super) fn escalate_as(
    f: &Fixture,
    by: Option<&AgentId>,
    key: &str,
    summary: &str,
    task: Option<&str>,
) -> (u16, Value) {
    let mut body = json!({ "idempotencyKey": key, "summary": summary });
    if let Some(task) = task {
        body["taskId"] = json!(task);
    }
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

/// A task `agent` makes, its owner.
fn owned_by(f: &Fixture, agent: &AgentId, key: &str) -> String {
    let body = json!({ "idempotencyKey": key, "title": "T", "brief": "b" });
    let (status, made) = create_as(f, Some(agent), &body);
    assert_eq!(status, 200, "{made}");
    made["taskId"].as_str().unwrap().to_owned()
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

#[test]
fn raises_an_agents_escalation_about_its_own_task_in_the_humans_inbox_answering_its_id() {
    let f = fixture();
    let task = made(&f, "c", "b");
    granted_id(&assign_as(&f, None, &task, "a", f.to.as_str(), "worker"));
    let id = raised_id(&escalate_as(
        &f,
        Some(&f.to),
        "e",
        "Pin 24 or 26?",
        Some(&task),
    ));
    assert_eq!(
        escalations(&f),
        [(
            id,
            f.to.as_str().to_owned(),
            Some(task),
            "Pin 24 or 26?".to_owned()
        )]
    );
}

#[test]
fn refuses_the_human_and_an_agent_escalating_about_a_task_not_its_own_recording_nothing() {
    let f = fixture();
    let task = made(&f, "c", "b");
    granted_id(&assign_as(&f, None, &task, "a", f.to.as_str(), "worker"));
    let before = events(&f);
    assert_eq!(
        [
            refused(&escalate_as(&f, None, "e1", "Why?", Some(&task))),
            refused(&escalate_as(&f, Some(&f.peer), "e2", "Why?", Some(&task))),
        ],
        [
            (403, "only an agent escalates".to_owned()),
            (403, format!("{task} is not one of your tasks")),
        ]
    );
    assert_eq!((events(&f), escalations(&f)), (before, Vec::new()));
}

#[test]
fn refuses_an_escalation_from_an_agent_gone_or_about_no_task_or_one_not_open() {
    let f = fixture();
    let task = made(&f, "c", "b");
    granted_id(&assign_as(&f, None, &task, "a", f.to.as_str(), "worker"));
    assert_eq!(
        finish_as(&f, None, &task, &finishing("f", "cancelled", None, false)).0,
        200
    );
    let unknown = "task_01900000000070008000000000000009";
    let mut answers = vec![
        refused(&escalate_as(&f, Some(&f.to), "e1", "Why?", Some(unknown))),
        refused(&escalate_as(&f, Some(&f.to), "e2", "Why?", Some(&task))),
    ];
    f.set_state(&f.peer.clone(), "lost");
    answers.push(refused(&escalate_as(&f, Some(&f.peer), "e3", "Why?", None)));
    assert_eq!(
        answers,
        [
            (404, format!("no task {unknown}")),
            (409, format!("{task} is cancelled")),
            (404, format!("no agent {} that is open", f.peer)),
        ]
    );
}

#[test]
fn refuses_a_second_open_escalation_about_the_same_task_or_none_but_takes_one_about_another() {
    let f = fixture();
    let first = made(&f, "c1", "b");
    let second = made(&f, "c2", "b");
    granted_id(&assign_as(&f, None, &first, "a1", f.to.as_str(), "worker"));
    // A worker holds one task, so its second is as a reviewer.
    granted_id(&assign_as(
        &f,
        None,
        &second,
        "a2",
        f.to.as_str(),
        "reviewer",
    ));
    let about_first = raised_id(&escalate_as(&f, Some(&f.to), "e1", "A?", Some(&first)));
    let about_none = raised_id(&escalate_as(&f, Some(&f.to), "e2", "B?", None));
    let answers = [
        escalate_as(&f, Some(&f.to), "e3", "C?", Some(&first)),
        escalate_as(&f, Some(&f.to), "e4", "D?", Some(&second)),
        escalate_as(&f, Some(&f.to), "e5", "E?", None),
    ];
    let wait = |id: &str| format!("{id} already asks the human this; wait for its answer");
    assert_eq!(
        answers.iter().map(|a| a.0).collect::<Vec<_>>(),
        [409, 200, 409]
    );
    assert_eq!(
        (
            answers[0].1["message"].clone(),
            answers[2].1["message"].clone()
        ),
        (json!(wait(&about_first)), json!(wait(&about_none)))
    );
}

#[test]
fn refuses_a_sixth_open_escalation_after_one_already_asking_and_takes_one_once_one_is_dismissed() {
    let f = fixture();
    let tasks: Vec<String> = (0..5)
        .map(|n| owned_by(&f, &f.to, &format!("c{n}")))
        .collect();
    let ids: Vec<String> = tasks
        .iter()
        .enumerate()
        .map(|(n, task)| {
            raised_id(&escalate_as(
                &f,
                Some(&f.to),
                &format!("e{n}"),
                "Why?",
                Some(task),
            ))
        })
        .collect();
    let again = refused(&escalate_as(&f, Some(&f.to), "e7", "Why?", Some(&tasks[0])));
    let sixth = refused(&escalate_as(&f, Some(&f.to), "e5", "Why?", None));
    let first = AttentionId::parse(&ids[0]).unwrap();
    on_store(&f, move |store| {
        store.write(|w| w.close_attention(&first, AttentionClosedReason::Dismissed, "user"))
    })
    .unwrap();
    assert_eq!(
        (
            again,
            sixth,
            escalate_as(&f, Some(&f.to), "e6", "Why?", None).0
        ),
        (
            (
                409,
                format!(
                    "{} already asks the human this; wait for its answer",
                    ids[0]
                )
            ),
            (
                409,
                "5 of your escalations wait for answers already".to_owned()
            ),
            200
        )
    );
}

#[test]
fn takes_an_escalation_about_a_task_whose_last_one_was_dismissed_though_its_task_stays_on_record() {
    let f = fixture();
    let task = owned_by(&f, &f.to, "c");
    let first = raised_id(&escalate_as(&f, Some(&f.to), "e1", "Why?", Some(&task)));
    let dismissed = AttentionId::parse(&first).unwrap();
    on_store(&f, move |store| {
        store.write(|w| w.close_attention(&dismissed, AttentionClosedReason::Dismissed, "user"))
    })
    .unwrap();
    let kept: i64 = sql(&f, |db| {
        db.query_row("SELECT count(*) FROM escalations", (), |row| row.get(0))
    });
    let again = escalate_as(&f, Some(&f.to), "e2", "Why?", Some(&task));
    assert_eq!((kept, again.0), (1, 200), "{}", again.1);
    assert_eq!(
        escalations(&f)
            .into_iter()
            .map(|(id, _, about, _)| (id, about))
            .collect::<Vec<_>>(),
        [(raised_id(&again), Some(task))]
    );
}

#[test]
fn neither_matches_nor_counts_an_open_item_of_another_kind_on_the_agent() {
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
    raised_id(&escalate_as(&f, Some(&f.to), "e0", "Why?", None));
    for n in 1..5 {
        let task = owned_by(&f, &f.to, &format!("c{n}"));
        raised_id(&escalate_as(
            &f,
            Some(&f.to),
            &format!("e{n}"),
            "Why?",
            Some(&task),
        ));
    }
    let last = owned_by(&f, &f.to, "c5");
    assert_eq!(
        refused(&escalate_as(&f, Some(&f.to), "e5", "Why?", Some(&last))),
        (
            409,
            "5 of your escalations wait for answers already".to_owned()
        )
    );
}

#[test]
fn counts_an_escalation_a_lift_raised_on_the_agent_toward_its_cap() {
    let f = fixture();
    let (task, lead, sub) = leading_a_subtask(&f, &f.to);
    assert_eq!(unassign_as(&f, None, &task, "u", &lead).0, 200);
    let lifted: Vec<Option<String>> = escalations(&f).into_iter().map(|e| e.2).collect();
    for n in 0..4 {
        let task = owned_by(&f, &f.to, &format!("c{n}"));
        raised_id(&escalate_as(
            &f,
            Some(&f.to),
            &format!("e{n}"),
            "Why?",
            Some(&task),
        ));
    }
    assert_eq!(
        (
            lifted,
            refused(&escalate_as(&f, Some(&f.to), "e4", "Why?", None))
        ),
        (
            vec![Some(sub)],
            (
                409,
                "5 of your escalations wait for answers already".to_owned()
            )
        )
    );
}

#[test]
fn refuses_an_owner_that_no_longer_holds_its_subtask_before_and_after_it_moves_up() {
    let f = fixture();
    let (_, lead, sub) = leading_a_subtask(&f, &f.to);
    let ended = AssignmentId::parse(&lead).unwrap();
    f.runtime
        .block_on(crate::testing::system(&f).write(move |tx| {
            crate::store::task_verbs::end_assignment(tx, &ended, AssignmentEndedReason::Unassigned)
        }))
        .unwrap()
        .unwrap();
    let stranded = refused(&escalate_as(&f, Some(&f.to), "e1", "Mine?", Some(&sub)));
    let g = fixture();
    let (task, lead, moved) = leading_a_subtask(&g, &g.to);
    assert_eq!(unassign_as(&g, None, &task, "u", &lead).0, 200);
    let mine = |task: &str| (403, format!("{task} is not one of your tasks"));
    assert_eq!(
        (
            stranded,
            refused(&escalate_as(&g, Some(&g.to), "e1", "Mine?", Some(&moved)))
        ),
        (mine(&sub), mine(&moved))
    );
}

#[test]
fn refuses_a_second_escalation_about_a_task_whether_the_core_raised_the_first_or_the_layer_did() {
    let f = fixture();
    let old = owned_by(&f, &f.to, "c1");
    let new = owned_by(&f, &f.to, "c2");
    // An escalation the core raised before the layer took them over: it kept its task on the
    // item, where the layer keeps its own in the escalations table.
    let (agent, task) = (f.to.clone(), old.clone());
    let (core_raised, _) = on_store(&f, move |store| {
        store.write(|w| {
            w.open_attention(AttentionOpened {
                agent_id: agent,
                summary: "Old?".to_owned(),
                kind: Some(AttentionKind::Escalation),
                task_id: Some(task),
                message_id: None,
                tool_use_id: None,
                main_agent: true,
                detail: None,
            })
        })
    })
    .unwrap();
    let layer_raised = raised_id(&escalate_as(&f, Some(&f.to), "e1", "New?", Some(&new)));
    let answers = [
        escalate_as(&f, Some(&f.to), "e2", "Again?", Some(&old)),
        escalate_as(&f, Some(&f.to), "e3", "Again?", Some(&new)),
    ];
    let wait = |id: &str| {
        json!(format!(
            "{id} already asks the human this; wait for its answer"
        ))
    };
    assert_eq!(
        (
            answers
                .iter()
                .map(|a| (a.0, a.1["message"].clone()))
                .collect::<Vec<_>>(),
            escalations(&f)
        ),
        (
            vec![
                (409, wait(core_raised.as_str())),
                (409, wait(&layer_raised))
            ],
            vec![
                (
                    core_raised.as_str().to_owned(),
                    f.to.as_str().to_owned(),
                    Some(old),
                    "Old?".to_owned()
                ),
                (
                    layer_raised,
                    f.to.as_str().to_owned(),
                    Some(new),
                    "New?".to_owned()
                ),
            ]
        )
    );
}

#[test]
fn keeps_an_item_about_no_task_the_store_names_apart_from_an_escalation_about_none() {
    let f = fixture();
    let agent = f.to.clone();
    on_store(&f, move |store| {
        store.write(|w| {
            w.open_attention(AttentionOpened {
                agent_id: agent,
                summary: "s".to_owned(),
                kind: Some(AttentionKind::Escalation),
                task_id: Some("not a task".to_owned()),
                message_id: None,
                tool_use_id: None,
                main_agent: true,
                detail: None,
            })
        })
    })
    .unwrap();
    for n in 0..3 {
        let task = owned_by(&f, &f.to, &format!("c{n}"));
        raised_id(&escalate_as(
            &f,
            Some(&f.to),
            &format!("e{n}"),
            "Why?",
            Some(&task),
        ));
    }
    assert_eq!(
        [
            escalate_as(&f, Some(&f.to), "e3", "Why?", None).0,
            escalate_as(&f, Some(&f.peer), "p", "Why?", None).0,
        ],
        [200, 200]
    );
    assert_eq!(
        refused(&escalate_as(
            &f,
            Some(&f.to),
            "e4",
            "Why?",
            Some("task_01900000000070008000000000000009")
        )),
        (
            404,
            "no task task_01900000000070008000000000000009".to_owned()
        )
    );
    let task = owned_by(&f, &f.to, "c4");
    assert_eq!(
        refused(&escalate_as(&f, Some(&f.to), "e5", "Why?", Some(&task))),
        (
            409,
            "5 of your escalations wait for answers already".to_owned()
        )
    );
}

#[test]
fn refuses_a_question_longer_than_the_inbox_shows_whole_saying_where_to_put_it() {
    let f = fixture();
    let long = "x".repeat(501);
    assert_eq!(
        (
            refused(&escalate_as(&f, Some(&f.to), "e", &long, None)),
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
    let first = escalate_as(&f, Some(&f.to), "e", "Why?", None);
    assert_eq!(
        [
            escalate_as(&f, Some(&f.to), "e", "Why?", None),
            escalate_as(&f, Some(&f.to), "e", "Why not?", None),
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
    let task = made(&f, "c", "b");
    granted_id(&assign_as(&f, None, &task, "a", f.to.as_str(), "worker"));
    raised_id(&escalate_as(
        &f,
        Some(&f.to),
        "e1",
        "red\u{1b}[31m alert\u{7}\u{2028}now",
        None,
    ));
    raised_id(&escalate_as(
        &f,
        Some(&f.peer),
        "e2",
        &"x".repeat(500),
        None,
    ));
    let summaries: Vec<String> = escalations(&f).into_iter().map(|e| e.3).collect();
    assert_eq!(
        (
            summaries,
            refused(&escalate_as(
                &f,
                Some(&f.to),
                "e3",
                "\u{7}\u{1b}",
                Some(&task)
            ))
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
    let id = raised_id(&escalate_as(&f, Some(&f.to), "e", "Pin 24 or 26?", None));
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
    let (task, lead, _) = leading_a_subtask(&f, &f.peer);
    assert_eq!(unassign_as(&f, None, &task, "u", &lead).0, 200);
    let (fell, ..) = escalations(&f).remove(0);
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
    let id = raised_id(&escalate_as(&f, Some(&f.to), "e", "Pin 24 or 26?", None));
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
