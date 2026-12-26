//! `POST /v1/tasks/:id/reopen`: a finished task opened again, and given back to its own agent.

use super::subtasks::{TaskRow, led, part_given, subtask, tasks};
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

/// What opening a task `agent` is on is refused with.
fn held_by(agent: &AgentId) -> String {
    format!("the task is open, and {agent} is on it")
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
pub(super) fn on(f: &Fixture, task: &str) -> Vec<(AgentId, String, Option<String>)> {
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
    let sub = subtask(&part_given(f, &f.to, "d", f.peer.as_str(), "worker", None));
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
            Opened {
                finished: true,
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
fn leaves_a_lead_the_subtask_the_human_opens_and_tells_it_so_once_it_leads_no_more_too() {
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
                Some(Agent {
                    id: &f.peer,
                    name: &to_name
                })
            ))
        )
    );

    done(&f, &sub);
    taken_off(&f, &leading);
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
            (sub.clone(), Some(f.to.to_string()), Some(parent), None),
            vec![(f.peer.clone(), "worker".to_owned(), None)],
            2,
            Vec::new()
        )
    );
}

#[test]
fn opens_a_subtask_again_as_soon_as_its_worker_is_done_and_gives_it_back_to_it() {
    let f = fixture();
    let (_, leading) = led(&f, "p", &f.to);
    let sub = subtask(&part_given(&f, &f.to, "d", f.peer.as_str(), "worker", None));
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
    let kept = reopen_as(&f, None, &first, "r1", json!({}));
    done(&f, &first);
    f.set_state(&f.to.clone(), "closed");
    let taken = reopen_as(&f, None, &second, "r2", json!({}));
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
    granted_id(&assign_as(&f, None, &task, "a", f.to.as_str(), "worker"));
    done(&f, &task);
    let before = bodies(&f).len();
    let answer = reopen_as(&f, None, &task, "r", json!({}));
    assert_eq!(answer.0, 200, "{}", answer.1);
    let mail = bodies(&f)[before..].to_vec();
    assert!(
        !mail.iter().any(|body| body.contains("is open again")) && !mail.is_empty(),
        "{mail:?}"
    );
}

#[test]
fn gives_it_to_the_last_agent_on_it_in_the_role_that_one_last_had() {
    let f = fixture();
    let task = made(&f, "c", "b");
    granted_id(&assign_as(&f, None, &task, "a1", f.to.as_str(), "worker"));
    done(&f, &task);
    let first = reopen_as(&f, None, &task, "r1", json!({}));
    done(&f, &task);
    assert_eq!(first.1["role"], "worker", "{}", first.1);
    let (other, _) = led(&f, "p", &f.peer);
    done(&f, &other);
    let second = reopen_as(&f, None, &other, "r2", json!({}));
    assert_eq!(second.1["role"], "lead", "{}", second.1);
    assert_eq!(
        (on(&f, &task), on(&f, &other)),
        (Vec::new(), vec![(f.peer.clone(), "lead".to_owned(), None)])
    );
}

/// Records `agent` as closed.
fn gone(f: &Fixture, agent: &AgentId) {
    f.set_state(agent, "closed");
}

#[test]
fn opens_a_task_whose_agent_is_gone_or_never_was_with_nobody_on_it_keeping_what_to_change() {
    let f = fixture();
    let (task, never) = (made(&f, "c", "b"), made(&f, "n", "b"));
    granted_id(&assign_as(&f, None, &task, "a", f.to.as_str(), "worker"));
    done(&f, &task);
    done(&f, &never);
    gone(&f, &f.to);
    let before = bodies(&f).len();
    let opened = [&task, &never].map(|task| {
        let ask = json!({ "note": "Use the new flag." });
        let answer = reopen_as(&f, None, task, &format!("r-{task}"), ask);
        let detail = f.detail(task);
        let notes: Vec<String> = detail.notes.into_iter().map(|note| note.text).collect();
        (
            answer.0,
            answer.1.get("assignmentId").cloned(),
            answer.1.get("role").cloned(),
            detail.state,
            on(&f, task).len(),
            notes,
        )
    });
    let nobody = (
        200,
        None,
        None,
        TaskState::Open,
        0,
        vec!["Use the new flag.".to_owned()],
    );
    assert_eq!(
        (opened, bodies(&f).len()),
        ([nobody.clone(), nobody], before)
    );
}

#[test]
fn tells_the_owner_of_a_task_the_human_opens_that_nobody_is_on_it() {
    let f = fixture();
    let (_, _, sub) = done_under_a_lead(&f);
    gone(&f, &f.peer);
    let before = bodies(&f).len();
    let answer = reopen_as(&f, None, &sub, "r", json!({}));
    assert_eq!(answer.0, 200, "{}", answer.1);
    assert_eq!(
        (bodies(&f)[before..].to_vec(), row(&f, &sub).1),
        (
            vec![owner_opened_mail(&named(&f, &sub), None)],
            Some(f.to.as_str().to_owned())
        )
    );
}

#[test]
fn gives_an_open_task_nobody_is_on_back_to_its_agent_and_says_how_to_start_one_when_it_is_gone() {
    let f = fixture();
    let task = made(&f, "c", "b");
    let held = granted_id(&assign_as(&f, None, &task, "a", f.to.as_str(), "worker"));
    taken_off(&f, &held);
    let ask = json!({ "note": "Go on." });
    let back = reopen_as(&f, None, &task, "r1", ask.clone());
    let now = on(&f, &task);
    taken_off(&f, back.1["assignmentId"].as_str().unwrap());
    gone(&f, &f.to);
    let before = events(&f);
    let left = refused(&reopen_as(&f, None, &task, "r2", ask));
    let task = f.called(&task);
    assert_eq!(
        (back.0, now, left, events(&f)),
        (
            200,
            vec![(f.to.clone(), "worker".to_owned(), None)],
            (
                409,
                format!(
                    "task {task} is open already, with nobody on it: start a new agent on it with \
                     bazhen tasks start {task} --launch <claude-code or codex>"
                )
            ),
            before
        )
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
    let reopen = |note: &str| json!({ "idempotencyKey": "k", "note": note });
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
        json!(["k", "note"]),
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
fn gives_a_task_held_in_a_role_nothing_defines_now_as_a_worker_s_and_answers_so() {
    let f = fixture();
    let task = made(&f, "c", "b");
    let id = granted_id(&assign_as(&f, None, &task, "a", f.to.as_str(), "lead"));
    let changed = sql(&f, move |db| {
        db.execute("UPDATE assignments SET role = 'scribe' WHERE id = ?", [&id])
    });
    assert_eq!(changed, 1);
    done(&f, &task);
    let answer = reopen_as(&f, None, &task, "r", json!({}));
    assert_eq!(
        (answer.0, &answer.1["role"], on(&f, &task)),
        (
            200,
            &json!("worker"),
            vec![(f.to.clone(), "worker".to_owned(), None)]
        )
    );
}

#[test]
fn opens_a_task_with_nobody_on_it_when_the_agent_last_on_it_has_another() {
    let f = fixture();
    let (task, other) = (made(&f, "c", "b"), made(&f, "o", "b"));
    granted_id(&assign_as(&f, None, &task, "a1", f.to.as_str(), "reviewer"));
    done(&f, &task);
    granted_id(&assign_as(&f, None, &other, "a2", f.to.as_str(), "worker"));
    let answer = reopen_as(&f, None, &task, "r", json!({}));
    assert_eq!(
        (
            answer.0,
            answer.1.get("assignmentId"),
            f.detail(&task).state,
            on(&f, &task),
            on(&f, &other).len()
        ),
        (200, None, TaskState::Open, Vec::new(), 1)
    );
}

#[test]
fn opens_a_task_with_nobody_on_it_when_its_agent_lacks_what_its_role_needs_now() {
    let f = fixture();
    let task = made(&f, "c", "b");
    granted_id(&assign_as(&f, None, &task, "a", f.to.as_str(), "lead"));
    done(&f, &task);
    let id = f.to.as_str().to_owned();
    sql(&f, move |db| {
        db.execute("UPDATE agent_sessions SET project = '' WHERE id = ?", [&id])
    });
    let answer = reopen_as(&f, None, &task, "r", json!({}));
    assert_eq!(
        (answer.0, f.detail(&task).state, on(&f, &task)),
        (200, TaskState::Open, Vec::new())
    );
}

#[test]
fn refuses_to_open_a_task_for_an_agent_the_request_names_leaving_it_done() {
    let f = fixture();
    let task = made(&f, "c", "b");
    granted_id(&assign_as(&f, None, &task, "a", f.to.as_str(), "worker"));
    done(&f, &task);
    let named = json!({ "agentId": f.peer.as_str() });
    let (status, why) = refused(&reopen_as(&f, None, &task, "r", named));
    assert!(
        why.starts_with("agentId names an agent, and a task is only started on a new one"),
        "{why}"
    );
    assert_eq!((status, f.detail(&task).state), (400, TaskState::Done));
}

#[test]
fn refuses_a_task_somebody_holds_and_one_that_is_none_leaving_them_as_they_were() {
    let f = fixture();
    let busy = made(&f, "o", "b");
    granted_id(&assign_as(&f, None, &busy, "a2", f.to.as_str(), "worker"));
    let unknown = "task_0190a1b2c3d47abc8def0123456789ff";
    let before = events(&f);
    let answers = [unknown, "nonsense", &busy]
        .map(|task| refused(&reopen_as(&f, None, task, &format!("r-{task}"), json!({}))));
    assert_eq!(
        answers,
        [
            (404, format!("no task {unknown}")),
            (404, "no task nonsense".to_owned()),
            (409, held_by(&f.to)),
        ]
    );
    assert_eq!(events(&f), before);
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
    assert_eq!(statuses, vec![400; 4]);
    assert_eq!(
        (events(&f), f.detail(&task).state),
        (before, TaskState::Done)
    );
}

#[test]
fn refuses_to_open_a_part_of_a_finished_task_whoever_asks() {
    let f = fixture();
    let (parent, _, sub) = done_under_a_lead(&f);
    done(&f, &parent);
    let before = events(&f);
    let closed = [
        refused(&reopen_as(&f, Some(&f.to), &sub, "r4", json!({}))),
        refused(&reopen_as(&f, None, &sub, "r5", json!({}))),
    ];
    let first = (
        409,
        format!(
            "it is part of task {}, which is done: open that one again first",
            f.called(&parent)
        ),
    );
    assert_eq!((closed, events(&f)), ([first.clone(), first], before));
}

#[test]
fn gives_a_gone_agent_s_part_to_the_agent_that_opens_it_and_a_running_one_s_and_the_human_s_not() {
    let f = fixture();
    let (_, _, sub) = done_under_a_lead(&f);
    let next = f.launched_alone("next");
    let human = made(&f, "h", "b");
    done(&f, &human);
    let mut owners = Vec::new();
    for (key, task) in [("r1", &sub), ("r2", &human)] {
        let answer = reopen_as(&f, Some(&next), task, key, json!({}));
        assert_eq!(answer.0, 200, "{}", answer.1);
        owners.push(row(&f, task).1);
    }
    done(&f, &sub);
    f.set_state(&f.to.clone(), "closed");
    let answer = reopen_as(&f, Some(&next), &sub, "r3", json!({}));
    assert_eq!(answer.0, 200, "{}", answer.1);
    owners.push(row(&f, &sub).1);
    assert_eq!(
        owners,
        [Some(f.to.to_string()), None, Some(next.to_string())]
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
    let other = [json!({ "note": "Use the old flag." }), json!({})]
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
        ((409, held_by(&f.to)), first, [reused.clone(), reused], 1, 1)
    );
}
