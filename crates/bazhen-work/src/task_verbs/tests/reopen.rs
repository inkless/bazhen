//! `POST /v1/tasks/:id/reopen`: a finished task opened again and given back.

use super::delegate::{TaskRow, delegate_as, delegating, led, subtask, tasks};
use super::*;
use bazhen_protocol::tasks::{AssignmentState, TaskState};

use crate::ReopenTaskRequest;
use crate::task_mail::{Opened, opened_mail, owner_opened_mail};

/// Asks, as `caller`, that `task` be opened again as `body` says, over the key `key`.
pub(super) fn reopen_as(
    f: &Fixture,
    by: Option<&AgentId>,
    task: &str,
    key: &str,
    body: Value,
) -> (u16, Value) {
    let mut body = body;
    body["idempotencyKey"] = json!(key);
    f.answer(reopen(
        State(f.core.clone()),
        Extension(caller(by.cloned())),
        PathId(task.to_owned()),
        Bytes::from(body.to_string()),
    ))
}

/// Finishes `task` as done for the human.
fn done(f: &Fixture, task: &str) {
    let key = format!("done-{task}-{}", events(f));
    let answer = finish_as(
        f,
        None,
        task,
        &finishing(&key, "done", Some("shipped"), false),
    );
    assert_eq!(answer.0, 200, "{}", answer.1);
}

/// Who is on `task` now, in which role and under which assignment.
fn on(f: &Fixture, task: &str) -> Vec<(AgentId, String, Option<String>)> {
    f.detail(task)
        .assignments
        .into_iter()
        .filter(|a| a.state == AssignmentState::Active)
        .map(|a| {
            (
                a.agent_id,
                a.role.as_str().to_owned(),
                a.parent_assignment_id.map(|id| id.as_str().to_owned()),
            )
        })
        .collect()
}

/// `task`'s row: its owner, its parent and the assignment it was delegated from.
fn row(f: &Fixture, task: &str) -> TaskRow {
    tasks(f).into_iter().find(|row| row.0 == task).unwrap()
}

/// The lead `f.to`'s task, its assignment on it, and the subtask it delegated to `f.peer`, done.
fn done_under_a_lead(f: &Fixture) -> (String, String, String) {
    let (parent, leading) = led(f, "p", &f.to);
    let sub = subtask(&delegate_as(
        f,
        Some(&f.to),
        &delegating("d", f.peer.as_str(), "worker", None),
    ));
    done(f, &sub);
    (parent, leading, sub)
}

#[test]
fn gives_a_done_task_back_to_the_agent_on_it_with_one_brief_that_says_what_to_change() {
    let f = fixture();
    let task = made(&f, "c", "It fails on Node 26.");
    granted_id(&assign_as(&f, None, &task, "a", f.to.as_str(), "worker"));
    done(&f, &task);
    let before = bodies(&f).len();
    let answer = reopen_as(
        &f,
        None,
        &task,
        "r",
        json!({ "note": " Use the new flag. " }),
    );
    assert_eq!(answer.0, 200, "{}", answer.1);
    let detail = f.detail(&task);
    let notes: Vec<(Option<AgentId>, &str)> = detail
        .notes
        .iter()
        .map(|n| (n.agent_id.clone(), n.text.as_str()))
        .collect();
    assert_eq!(
        (detail.state, &detail.note, notes, on(&f, &task)),
        (
            TaskState::Open,
            &None,
            vec![(None, "Use the new flag.")],
            vec![(f.to.clone(), "worker".to_owned(), None)],
        )
    );
    assert_eq!(
        bodies(&f)[before..],
        [opened_mail(
            &detail,
            &Role::parse("worker").unwrap(),
            &[],
            None,
            None,
            Opened {
                by: None,
                note: Some("Use the new flag."),
                said: Some("shipped"),
            },
        )]
    );
    assert_eq!(answer.1["eventIds"].as_array().unwrap().len(), 3);
}

#[test]
fn tells_the_agent_a_cancelled_task_goes_back_to_the_note_it_was_cancelled_with_unless_blank() {
    let f = fixture();
    let told =
        [("1", &f.to, "Leave the tables alone."), ("2", &f.peer, "")].map(|(n, agent, note)| {
            let task = made(&f, &format!("c{n}"), "It fails on Node 26.");
            granted_id(&assign_as(
                &f,
                None,
                &task,
                &format!("a{n}"),
                agent.as_str(),
                "worker",
            ));
            let cancelled = finishing(&format!("x{n}"), "cancelled", Some(note), false);
            assert_eq!(finish_as(&f, None, &task, &cancelled).0, 200);
            let before = bodies(&f).len();
            let answer = reopen_as(&f, None, &task, &format!("r{n}"), json!({}));
            assert_eq!(answer.0, 200, "{}", answer.1);
            let mail = bodies(&f)[before..].concat();
            (
                mail.contains("The note it was finished with"),
                mail.contains("\n\n> Leave the tables alone.\n\n"),
            )
        });
    assert_eq!(told, [(true, true), (false, false)]);
}

#[test]
fn lets_a_lead_whose_own_task_was_opened_again_open_its_subtask_and_keep_it() {
    let f = fixture();
    let (parent, before, sub) = done_under_a_lead(&f);
    done(&f, &parent);
    let leading = granted_id(&reopen_as(&f, None, &parent, "r1", json!({})));
    let answer = reopen_as(&f, Some(&f.to), &sub, "r2", json!({ "note": "Pin 26." }));
    assert_eq!(answer.0, 200, "{}", answer.1);
    let lead = f.to.as_str().to_owned();
    let kept = (
        sub.clone(),
        Some(lead),
        Some(parent.clone()),
        Some(leading.clone()),
    );
    assert_ne!(leading, before);
    assert_eq!(
        (row(&f, &sub), on(&f, &sub)),
        (
            kept.clone(),
            vec![(f.peer.clone(), "worker".to_owned(), Some(leading))]
        )
    );
    let named = crate::task_mail::named(f.to.as_str(), &agent_named(&f, &f.to));
    let last = bodies(&f).last().unwrap().clone();
    assert!(
        last.contains(&format!(
            "This task was finished, and {named} opened it again. What to change, in its words, \
             each line quoted:\n\n> Pin 26."
        )),
        "{last}"
    );
    f.started();
    assert_eq!((row(&f, &sub), items(&f)), (kept, Vec::new()));
}

#[test]
fn leaves_a_lead_the_giver_of_the_subtask_the_human_opens_and_tells_it_so_while_it_leads() {
    let f = fixture();
    let (parent, leading, sub) = done_under_a_lead(&f);
    let before = bodies(&f).len();
    let answer = reopen_as(&f, None, &sub, "r1", json!({}));
    assert_eq!(answer.0, 200, "{}", answer.1);
    let to_name = agent_named(&f, &f.peer);
    let lead = f.to.as_str().to_owned();
    let mail = bodies(&f)[before..].to_vec();
    assert_eq!(
        (row(&f, &sub), on(&f, &sub), mail.len(), mail.get(1)),
        (
            (
                sub.clone(),
                Some(lead),
                Some(parent.clone()),
                Some(leading.clone())
            ),
            vec![(f.peer.clone(), "worker".to_owned(), Some(leading.clone()))],
            2,
            Some(&owner_opened_mail(
                &named(&f, &sub),
                Agent {
                    id: &f.peer,
                    name: &to_name
                }
            ))
        )
    );

    done(&f, &sub);
    let off = unassign_as(&f, None, &parent, "u", &leading);
    assert_eq!(off.0, 200, "{}", off.1);
    let before = bodies(&f).len();
    let answer = reopen_as(&f, None, &sub, "r2", json!({}));
    assert_eq!(answer.0, 200, "{}", answer.1);
    f.started();
    assert_eq!(
        (
            row(&f, &sub),
            on(&f, &sub),
            bodies(&f).len() - before,
            items(&f)
        ),
        (
            (sub.clone(), None, Some(parent), None),
            vec![(f.peer.clone(), "worker".to_owned(), None)],
            1,
            Vec::new()
        )
    );
}

#[test]
fn makes_the_human_the_giver_of_a_lead_s_subtask_given_to_that_lead_or_one_above_it() {
    let f = fixture();
    let top = f.launched_in("launch-3", "lead");
    let (_, _) = led(&f, "p", &top);
    let part = subtask(&delegate_as(
        &f,
        Some(&top),
        &delegating("d1", f.to.as_str(), "lead", None),
    ));
    let mut seen = Vec::new();
    for (key, agent) in [("own", &f.to), ("above", &top), ("below", &f.peer)] {
        let given = delegating(&format!("d-{key}"), f.peer.as_str(), "worker", None);
        let sub = subtask(&delegate_as(&f, Some(&f.to), &given));
        done(&f, &sub);
        let gave = json!({ "agentId": agent.as_str() });
        let answer = reopen_as(&f, None, &sub, key, gave);
        assert_eq!(answer.0, 200, "{key}: {}", answer.1);
        let now: Vec<_> = on(&f, &sub)
            .into_iter()
            .map(|(agent, _, under)| (agent, under.is_some()))
            .collect();
        seen.push((row(&f, &sub).1, now));
        done(&f, &sub);
    }
    assert_eq!(
        (row(&f, &part).1, seen),
        (
            Some(top.as_str().to_owned()),
            vec![
                (None, vec![(f.to.clone(), false)]),
                (None, vec![(top.clone(), false)]),
                (Some(f.to.as_str().to_owned()), vec![(f.peer.clone(), true)]),
            ]
        )
    );
}

#[test]
fn opens_a_subtask_again_as_soon_as_its_worker_is_done_and_gives_it_back_to_it() {
    let f = fixture();
    let (_, leading) = led(&f, "p", &f.to);
    let sub = subtask(&delegate_as(
        &f,
        Some(&f.to),
        &delegating("d", f.peer.as_str(), "worker", None),
    ));
    let reported = finish_as(
        &f,
        Some(&f.peer),
        &sub,
        &finishing("part", "done", Some("shipped"), false),
    );
    assert_eq!(reported.0, 200, "{}", reported.1);
    let answer = reopen_as(&f, Some(&f.to), &sub, "r", json!({ "note": "use it" }));
    assert_eq!(
        (answer.0, on(&f, &sub)),
        (
            200,
            vec![(f.peer.clone(), "worker".to_owned(), Some(leading))]
        ),
        "{}",
        answer.1
    );
}

#[test]
fn leaves_a_gone_agent_s_own_task_to_the_human_who_opens_it_and_a_running_one_s_to_it() {
    let f = fixture();
    let own = |key: &str| {
        let body = json!({ "idempotencyKey": key, "title": "T", "brief": "b" });
        let made = create_as(&f, Some(&f.to), &body);
        made.1["taskId"].as_str().unwrap().to_owned()
    };
    let (first, second) = (own("o1"), own("o2"));
    done(&f, &first);
    done(&f, &second);
    let give = json!({ "agentId": f.peer.as_str() });
    let kept = reopen_as(&f, None, &first, "r1", give.clone());
    done(&f, &first);
    f.set_state(&f.to.clone(), "closed");
    let taken = reopen_as(&f, None, &second, "r2", give);
    assert_eq!((kept.0, taken.0), (200, 200), "{} {}", kept.1, taken.1);
    assert_eq!(
        (row(&f, &first).1, row(&f, &second).1),
        (Some(f.to.as_str().to_owned()), None)
    );
}

#[test]
fn tells_an_owner_the_human_gives_its_task_only_its_brief() {
    let f = fixture();
    let body = json!({ "idempotencyKey": "o", "title": "T", "brief": "b" });
    let made = create_as(&f, Some(&f.to), &body);
    let task = made.1["taskId"].as_str().unwrap().to_owned();
    done(&f, &task);
    let before = bodies(&f).len();
    let answer = reopen_as(&f, None, &task, "r", json!({ "agentId": f.to.as_str() }));
    assert_eq!(answer.0, 200, "{}", answer.1);
    let mail = bodies(&f)[before..].to_vec();
    assert!(
        !mail.iter().any(|body| body.contains("is open again")) && !mail.is_empty(),
        "{mail:?}"
    );
}

#[test]
fn gives_it_in_the_role_the_agent_last_had_on_it_else_the_one_it_was_launched_in_else_worker() {
    let f = fixture();
    let reviewer = f.launched_in("launch-3", "reviewer");
    let task = made(&f, "c", "b");
    let mut seen = Vec::new();
    for (key, body) in [
        ("r1", json!({ "agentId": reviewer.as_str() })),
        ("r2", json!({ "agentId": f.to.as_str() })),
        ("r3", json!({ "agentId": f.peer.as_str() })),
        ("r4", json!({})),
    ] {
        if key == "r3" {
            granted_id(&assign_as(&f, None, &task, "a", f.peer.as_str(), "lead"));
        }
        done(&f, &task);
        let answer = reopen_as(&f, None, &task, key, body);
        assert_eq!(answer.0, 200, "{key}: {}", answer.1);
        seen.extend(
            on(&f, &task)
                .into_iter()
                .map(|(agent, role, _)| (agent, role)),
        );
    }
    let had = |agent: &AgentId, role: &str| (agent.clone(), role.to_owned());
    assert_eq!(
        seen,
        [
            had(&reviewer, "reviewer"),
            had(&f.to, "worker"),
            had(&f.peer, "lead"),
            had(&f.peer, "lead"),
        ]
    );
}

#[test]
fn gives_a_task_held_under_a_role_s_former_name_under_the_name_it_has_now() {
    let f = fixture();
    let (task, held) = led(&f, "p", &f.to);
    let id = held.clone();
    let changed = sql(&f, move |db| {
        db.execute(
            "UPDATE assignments SET role = 'coordinator' WHERE id = ?",
            [&id],
        )
    });
    assert_eq!(changed, 1);
    done(&f, &task);
    let answer = reopen_as(&f, None, &task, "r", json!({}));
    assert_eq!(answer.0, 200, "{}", answer.1);
    assert_eq!(on(&f, &task), [(f.to.clone(), "lead".to_owned(), None)]);
}

#[test]
fn holds_what_to_change_to_a_task_note_s_rules_or_goes_without_and_never_shows_it() {
    let read = |body: &Value| edge::<ReopenTaskRequest>(body.to_string().as_bytes());
    let taken = |body: &Value| read(body).map(|req| serde_json::to_value(req).unwrap());
    let reopen = |note: &str| json!({ "idempotencyKey": "k", "agentId": "dev-27", "note": note });
    let longest = "\u{1f600}".repeat(1000);
    assert_eq!(
        [
            taken(&json!({ "idempotencyKey": "k" })).unwrap(),
            taken(&reopen(" use the new flag\n ")).unwrap(),
            taken(&reopen(&longest)).unwrap(),
        ],
        [
            json!({ "idempotencyKey": "k" }),
            reopen("use the new flag"),
            reopen(&longest),
        ]
    );
    for broken in [
        reopen("  "),
        reopen(&format!("{longest}a")),
        reopen("a\u{202e}b"),
        json!({ "idempotencyKey": "" }),
        json!({ "idempotencyKey": "layer:k" }),
        json!({ "idempotencyKey": "k", "note": null }),
        json!({ "idempotencyKey": "k", "agentId": null }),
        json!(["k", "dev-27", "note"]),
    ] {
        assert!(read(&broken).is_err(), "{broken}");
    }
    let shown = format!("{:?}", read(&reopen("export TOKEN=s3cret")).unwrap());
    assert!(
        shown.contains("note: Some(19)") && !shown.contains("s3cret"),
        "{shown}"
    );
}

#[test]
fn passes_over_a_role_nothing_defines_now_and_answers_the_one_it_gave_instead() {
    let f = fixture();
    let gave = |key: &str, agent: &AgentId, held: Option<&str>| {
        let task = made(&f, key, "b");
        if let Some(role) = held {
            let id = granted_id(&assign_as(
                &f,
                None,
                &task,
                &format!("a-{key}"),
                agent.as_str(),
                "worker",
            ));
            let role = role.to_owned();
            let changed = sql(&f, move |db| {
                db.execute("UPDATE assignments SET role = ? WHERE id = ?", [&role, &id])
            });
            assert_eq!(changed, 1);
        }
        done(&f, &task);
        let answer = reopen_as(
            &f,
            None,
            &task,
            &format!("r-{key}"),
            json!({ "agentId": agent.as_str() }),
        );
        assert_eq!(answer.0, 200, "{key}: {}", answer.1);
        let on: Vec<_> = on(&f, &task).into_iter().map(|(_, role, _)| role).collect();
        done(&f, &task);
        (answer.1["role"].clone(), on)
    };
    let reviewer = f.launched_in("launch-3", "reviewer");
    let scribe = f.launched_in("launch-4", "scribe");
    let coordinator = f.launched_in("launch-5", "coordinator");
    let role = |name: &str| (json!(name), vec![name.to_owned()]);
    assert_eq!(
        [
            gave("held", &reviewer, Some("scribe")),
            gave("both", &scribe, Some("scribe")),
            gave("launched", &scribe, None),
            gave("renamed", &coordinator, None),
        ],
        [
            role("reviewer"),
            role("worker"),
            role("worker"),
            role("lead")
        ]
    );
}

#[test]
fn refuses_a_task_it_can_give_no_one_and_leaves_it_finished() {
    let f = fixture();
    let (task, never, busy) = (made(&f, "c", "b"), made(&f, "n", "b"), made(&f, "o", "b"));
    granted_id(&assign_as(&f, None, &task, "a1", f.to.as_str(), "worker"));
    done(&f, &task);
    done(&f, &never);
    granted_id(&assign_as(&f, None, &busy, "a2", f.to.as_str(), "worker"));
    let unknown = "task_0190a1b2c3d47abc8def0123456789ff";
    let before = events(&f);
    let mut answers = vec![
        refused(&reopen_as(&f, None, &task, "r1", json!({}))),
        refused(&reopen_as(&f, None, &never, "r2", json!({}))),
        refused(&reopen_as(
            &f,
            None,
            &task,
            "r3",
            json!({ "agentId": "nobody" }),
        )),
        refused(&reopen_as(&f, None, unknown, "r4", json!({}))),
        refused(&reopen_as(&f, None, "nonsense", "r5", json!({}))),
        refused(&reopen_as(&f, None, &busy, "r6", json!({}))),
    ];
    let to = f.to.clone();
    let named = crate::task_mail::named(to.as_str(), &agent_named(&f, &to));
    f.set_state(&to, "closed");
    answers.push(refused(&reopen_as(&f, None, &task, "r7", json!({}))));
    answers.push(refused(&reopen_as(
        &f,
        None,
        &task,
        "r8",
        json!({ "agentId": to.as_str() }),
    )));
    assert_eq!(
        answers,
        [
            (
                409,
                format!(
                    "{to} already works on 1 task as a worker, the most a worker may at once: \
                     finish or unassign one first"
                )
            ),
            (
                409,
                format!(
                    "no agent was ever on task {}: name one to give it to, with --to",
                    f.called(&never)
                )
            ),
            (404, "no agent nobody by that name".to_owned()),
            (404, format!("no task {unknown}")),
            (404, "no task nonsense".to_owned()),
            (
                409,
                "the task is still open: assign it again, or mark it done first".to_owned()
            ),
            (
                409,
                format!(
                    "{named} was the last on task {}, and is gone: name another to give it to, \
                     with --to",
                    f.called(&task)
                )
            ),
            (404, format!("no agent {to} that can take a task")),
        ]
    );
    assert_eq!(
        (events(&f), f.detail(&task).state, f.detail(&task).notes),
        (before, TaskState::Done, Vec::new())
    );
}

#[test]
fn refuses_a_malformed_request_and_leaves_the_task_finished() {
    let f = fixture();
    let task = made(&f, "c", "b");
    granted_id(&assign_as(&f, None, &task, "a", f.to.as_str(), "worker"));
    done(&f, &task);
    let before = events(&f);
    let statuses: Vec<u16> = [
        "{",
        "{}",
        r#"{"idempotencyKey":""}"#,
        r#"{"idempotencyKey":"r","note":" "}"#,
        r#"{"idempotencyKey":"r","agentId":7}"#,
    ]
    .into_iter()
    .map(|body| {
        let answer = f.answer(reopen(
            State(f.core.clone()),
            Extension(caller(None)),
            PathId(task.clone()),
            Bytes::from(body),
        ));
        refused(&answer).0
    })
    .collect();
    assert_eq!(statuses, vec![400; 5]);
    assert_eq!(
        (events(&f), f.detail(&task).state),
        (before, TaskState::Done)
    );
}

#[test]
fn refuses_an_agent_that_neither_gave_the_task_nor_leads_what_it_is_part_of() {
    let f = fixture();
    let third = f.launched_in("launch-3", "worker");
    let (parent, leading, sub) = done_under_a_lead(&f);
    let before = events(&f);
    let worker = refused(&reopen_as(&f, Some(&f.peer), &sub, "r1", json!({})));
    let itself = refused(&reopen_as(
        &f,
        Some(&f.to),
        &sub,
        "r2",
        json!({ "agentId": f.to.as_str() }),
    ));
    assert_eq!(events(&f), before);
    let off = unassign_as(&f, None, &parent, "u", &leading);
    assert_eq!(off.0, 200, "{}", off.1);
    let before = events(&f);
    let lost = refused(&reopen_as(&f, Some(&f.to), &sub, "r3", json!({})));
    assert_eq!(events(&f), before);
    done(&f, &parent);
    let before = events(&f);
    let closed = [
        refused(&reopen_as(&f, Some(&f.to), &sub, "r4", json!({}))),
        refused(&reopen_as(
            &f,
            None,
            &sub,
            "r5",
            json!({ "agentId": third.as_str() }),
        )),
    ];
    let first = (
        409,
        format!("it is part of task {parent}, which is done: open that one again first"),
    );
    assert_eq!(
        (worker, itself, lost, closed, events(&f)),
        (
            (
                403,
                "only its owner or the human can open the task again".to_owned()
            ),
            (403, "an agent can't delegate to itself".to_owned()),
            (
                403,
                "only the task's lead or owner can assign it".to_owned()
            ),
            [first.clone(), first],
            before,
        )
    );
}

#[test]
fn refuses_a_lead_giving_a_subtask_up_to_the_agent_that_gave_it_the_work() {
    let f = fixture();
    let worker = f.launched_in("launch-3", "worker");
    let body = json!({ "idempotencyKey": "c", "title": "Fix the build", "brief": "b" });
    let made = create_as(&f, Some(&f.to), &body);
    let task = made.1["taskId"].as_str().unwrap().to_owned();
    granted_id(&assign_as(
        &f,
        Some(&f.to),
        &task,
        "l",
        f.peer.as_str(),
        "lead",
    ));
    let sub = subtask(&delegate_as(
        &f,
        Some(&f.peer),
        &delegating("d", worker.as_str(), "worker", None),
    ));
    done(&f, &sub);
    let before = events(&f);
    let up = reopen_as(
        &f,
        Some(&f.peer),
        &sub,
        "r",
        json!({ "agentId": f.to.as_str() }),
    );
    assert_eq!(
        (refused(&up), events(&f)),
        (
            (
                403,
                format!(
                    "{} gave you this work: delegate down, to an agent below you",
                    f.to
                )
            ),
            before
        )
    );
}

#[test]
fn opens_a_task_once_for_two_that_ask_and_answers_a_repeat_as_it_first_did() {
    let f = fixture();
    let task = made(&f, "c", "b");
    granted_id(&assign_as(&f, None, &task, "a", f.to.as_str(), "worker"));
    done(&f, &task);
    let (mail, given) = (bodies(&f).len(), granted(&f));
    let ask = json!({ "note": "Use the new flag." });
    let first = reopen_as(&f, None, &task, "r1", ask.clone());
    assert_eq!(first.0, 200, "{}", first.1);
    let second = refused(&reopen_as(&f, None, &task, "r2", ask.clone()));
    let again = reopen_as(&f, None, &task, "r1", ask);
    let other = [
        json!({ "note": "Use the old flag." }),
        json!({}),
        json!({ "note": "Use the new flag.", "agentId": f.to.as_str() }),
    ]
    .map(|body| refused(&reopen_as(&f, None, &task, "r1", body)));
    let reused = (
        409,
        "idempotency key r1 was first used for a different request".to_owned(),
    );
    assert_eq!(
        (
            second,
            again,
            other,
            bodies(&f).len() - mail,
            granted(&f) - given
        ),
        (
            (
                409,
                "the task is still open: assign it again, or mark it done first".to_owned()
            ),
            first,
            [reused.clone(), reused.clone(), reused],
            1,
            1
        )
    );
}
