//! `POST /v1/escalations`, its cases ported from the TypeScript daemon's tests.

use bazhen_protocol::ids::AttentionId;
use bazhen_protocol::mail_events::AttentionClosedReason;

use super::*;

/// Asks, as `caller`, that `summary` be put in the human's inbox, about `task` when it names one.
fn escalate_as(
    f: &Fixture,
    caller: Option<&AgentId>,
    key: &str,
    summary: &str,
    task: Option<&str>,
) -> (u16, Value) {
    let mut body = json!({ "idempotencyKey": key, "summary": summary });
    if let Some(task) = task {
        body["taskId"] = json!(task);
    }
    let response = f.runtime.block_on(escalate(
        State(f.shared.clone()),
        Some(Extension(Caller(caller.cloned()))),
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
fn raised_id(answer: &(u16, Value)) -> String {
    assert_eq!(answer.0, 200, "{}", answer.1);
    answer.1["attentionId"].as_str().unwrap().to_owned()
}

/// Each open escalation raised for the agent itself, its id, agent, task and summary, oldest
/// first.
fn escalations(f: &Fixture) -> Vec<(String, String, Option<String>, String)> {
    sql(f, |db| {
        db.prepare(
            "SELECT id, agent_session_id, task_id, summary FROM attention_items
             WHERE kind = 'escalation' AND state = 'open' AND main_agent = 1
             ORDER BY created_event_id",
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
    let f = fixture(pull());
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
    let f = fixture(pull());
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
    let f = fixture(pull());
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
    let f = fixture(pull());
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
    let f = fixture(pull());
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
    f.runtime
        .block_on(f.shared.store.run(move |store| {
            store.write(|w| w.close_attention(&first, AttentionClosedReason::Dismissed, "user"))
        }))
        .unwrap()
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
fn neither_matches_nor_counts_an_open_item_of_another_kind_on_the_agent() {
    let f = fixture(pull());
    let agent = f.to.clone();
    f.runtime
        .block_on(f.shared.store.run(move |store| {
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
        }))
        .unwrap()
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
    let f = fixture(pull());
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
    let f = fixture(pull());
    let (_, lead, sub) = leading_a_subtask(&f, &f.to);
    let ended = AssignmentId::parse(&lead).unwrap();
    f.runtime
        .block_on(f.shared.store.run(move |store| {
            store.write(|w| w.end_assignment(None, &ended, AssignmentEndedReason::Unassigned))
        }))
        .unwrap()
        .unwrap();
    let stranded = refused(&escalate_as(&f, Some(&f.to), "e1", "Mine?", Some(&sub)));
    let g = fixture(pull());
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
fn keeps_an_item_about_no_task_the_store_names_apart_from_an_escalation_about_none() {
    let f = fixture(pull());
    let agent = f.to.clone();
    f.runtime
        .block_on(f.shared.store.run(move |store| {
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
        }))
        .unwrap()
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
fn answers_a_replayed_escalation_as_it_first_did_and_refuses_its_key_for_another() {
    let f = fixture(pull());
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
    let f = fixture(pull());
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
        &"x".repeat(600),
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
            vec![
                "red [31m alert now".to_owned(),
                format!("{}…", "x".repeat(499))
            ],
            (
                400,
                "the summary has nothing printable: say what the human should know".to_owned()
            )
        )
    );
}
