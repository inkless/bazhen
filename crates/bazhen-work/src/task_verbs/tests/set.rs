//! `POST /v1/tasks/:id/set`, and the project a task takes.

use bazhen_protocol::edge::EdgeCheck;

use super::delegate::{delegate_as, delegating, led, subtask};
use super::*;
use crate::{SetTaskRequest, WAITS_ON_MAX};

/// Asks, as `by`, that `task` be set as `body` says, over the key `key`.
pub(super) fn set_as(
    f: &Fixture,
    by: Option<&AgentId>,
    task: &str,
    key: &str,
    body: Value,
) -> (u16, Value) {
    let mut body = body;
    body["idempotencyKey"] = json!(key);
    f.answer(set(
        State(f.core.clone()),
        Extension(caller(by.cloned())),
        PathId(task.to_owned()),
        Bytes::from(body.to_string()),
    ))
}

/// What `task` waits for, by id, and whether it is put off.
fn stands(f: &Fixture, task: &str) -> (Vec<String>, bool) {
    let detail = f.detail(task);
    let on = detail.waits_on.iter().map(|t| t.id.as_str().to_owned());
    (on.collect(), detail.put_off)
}

/// An agent running in the project `name`, or in none.
fn in_project(f: &Fixture, key: &str, name: Option<&str>) -> AgentId {
    let project = name.map_or(NameOrNone::None, |n| NameOrNone::Name(n.to_owned()));
    f.launched(key, "worker", "~/repo", Some(project))
}

/// A task `by` makes, a subtask of `parent` if given; the project it is then in.
fn made_by(f: &Fixture, by: Option<&AgentId>, key: &str, parent: Option<&str>) -> String {
    let mut body = json!({ "idempotencyKey": key, "title": "T", "brief": "b" });
    if let Some(parent) = parent {
        body["parentTaskId"] = json!(parent);
    }
    let answer = f.answer(crate::tasks::create_task(
        State(f.core.clone()),
        Extension(caller(by.cloned())),
        Bytes::from(body.to_string()),
    ));
    assert_eq!(answer.0, 200, "{}", answer.1);
    answer.1["taskId"].as_str().unwrap().to_owned()
}

fn project(f: &Fixture, task: &str) -> Option<String> {
    f.detail(task).project
}

#[test]
fn sets_what_a_task_waits_for_or_whether_it_is_put_off_and_leaves_the_other_as_it_was() {
    let f = fixture();
    let [task, one, two] = ["a", "b", "c"].map(|key| made(&f, key, "b"));
    let mut seen = Vec::new();
    for (key, body) in [
        ("1", json!({ "waitsOn": [two, one, two] })),
        ("2", json!({ "putOff": true })),
        ("3", json!({ "waitsOn": [one] })),
        ("4", json!({ "putOff": false, "waitsOn": [] })),
    ] {
        let answer = set_as(&f, None, &task, key, body);
        assert_eq!(answer.0, 200, "{}", answer.1);
        seen.push(stands(&f, &task));
    }
    assert_eq!(
        seen,
        [
            (vec![two.clone(), one.clone()], false),
            (vec![two, one.clone()], true),
            (vec![one], true),
            (vec![], false),
        ]
    );
}

#[test]
fn records_how_a_set_task_stands_as_one_event_once_a_key() {
    let f = fixture();
    let [task, on] = ["a", "b"].map(|key| made(&f, key, "b"));
    let body = json!({ "waitsOn": [on], "putOff": true });
    let first = set_as(&f, None, &task, "k", body.clone());
    let again = set_as(&f, None, &task, "k", body);
    let other = set_as(&f, None, &task, "k", json!({ "putOff": false }));
    let recorded: Vec<(u64, Value)> = on_store(&f, |store| {
        let events = store.reads().events(0, 1000).unwrap();
        let set = events.into_iter().filter(|e| e.kind == "task.set");
        set.map(|e| (e.id, serde_json::from_str(&e.payload).unwrap()))
            .collect()
    });
    assert_eq!((first.0, &again, other.0), (200, &first, 409));
    assert_eq!(
        recorded,
        [(
            first.1["eventIds"][0].as_u64().unwrap(),
            json!({ "waitsOn": [on], "putOff": true })
        )]
    );
}

#[test]
fn lets_whoever_may_assign_a_task_set_it_and_no_other_agent() {
    let f = fixture();
    let (task, _) = led(&f, "p", &f.to);
    let sub = subtask(&delegate_as(
        &f,
        Some(&f.to),
        &delegating("d", f.peer.as_str(), "worker", None),
    ));
    let stranger = f.launched_alone("stranger");
    let on = made(&f, "on", "b");
    let asks = [
        ("human", None, &task),
        ("lead", Some(&f.to), &task),
        ("owner", Some(&f.to), &sub),
        ("worker", Some(&f.peer), &sub),
        ("under", Some(&f.peer), &task),
        ("stranger", Some(&stranger), &task),
    ]
    .map(|(key, by, task)| {
        let answer = set_as(&f, by, task, key, json!({ "waitsOn": [on] }));
        (key, answer.0, refused(&answer).1)
    });
    let no = "only the task's lead or owner can set it".to_owned();
    assert_eq!(
        asks,
        [
            ("human", 200, String::new()),
            ("lead", 200, String::new()),
            ("owner", 200, String::new()),
            ("worker", 403, no.clone()),
            ("under", 403, no.clone()),
            ("stranger", 403, no),
        ]
    );
}

#[test]
fn refuses_what_a_task_cant_be_set_to_and_records_nothing() {
    let f = fixture();
    let [task, held, done] = ["a", "b", "c"].map(|key| made(&f, key, "b"));
    granted_id(&assign_as(&f, None, &held, "h", f.to.as_str(), "worker"));
    let finished = finish_as(&f, None, &done, &finishing("f", "done", None, false));
    assert_eq!(finished.0, 200, "{}", finished.1);
    let unknown = "task_0190a1b2c3d47abc8def0123456789ff";
    let before = events(&f);
    let answers = [
        (&task, json!({ "waitsOn": [task] })),
        (&task, json!({ "waitsOn": [unknown] })),
        (&held, json!({ "putOff": true })),
        (&done, json!({ "waitsOn": [task] })),
        (&unknown.to_owned(), json!({ "putOff": true })),
        (&task, json!({})),
    ]
    .iter()
    .enumerate()
    .map(|(n, (task, body))| refused(&set_as(&f, None, task, &format!("k{n}"), body.clone())))
    .collect::<Vec<_>>();
    assert_eq!(
        (answers, events(&f)),
        (
            vec![
                (409, "a task can't wait for itself".to_owned()),
                (404, format!("no task {unknown}")),
                (
                    409,
                    format!(
                        "an agent is on task {}: only a task nobody is on can be put off",
                        f.called(&held)
                    )
                ),
                (409, "the task is done".to_owned()),
                (404, format!("no task {unknown}")),
                (
                    400,
                    "say what the task waits for, whether it is put off, or both".to_owned()
                ),
            ],
            before
        )
    );
}

#[test]
fn takes_as_many_tasks_to_wait_for_as_one_may_and_refuses_one_more() {
    let asked = |n: usize| SetTaskRequest {
        idempotency_key: "k".to_owned(),
        waits_on: Some(
            (0..n)
                .map(|n| Named::Long(TaskId::mint(1, [u8::try_from(n).unwrap(); 16])))
                .collect(),
        ),
        put_off: None,
    };
    let most = asked(WAITS_ON_MAX);
    assert_eq!(most.clone().checked().ok(), Some(most));
    assert_eq!(
        asked(WAITS_ON_MAX + 1).checked().err().map(|r| r.0),
        Some("a task waits for 20 others at most".to_owned())
    );
}

#[test]
fn takes_a_task_put_off_up_again_when_it_is_given_to_an_agent_still_waiting_as_it_was() {
    let f = fixture();
    let [task, on] = ["a", "b"].map(|key| made(&f, key, "b"));
    let body = json!({ "waitsOn": [on], "putOff": true });
    assert_eq!(set_as(&f, None, &task, "k", body).0, 200);
    let gave = assign_as(&f, None, &task, "g", f.to.as_str(), "worker");
    assert_eq!(gave.0, 200, "{}", gave.1);
    assert_eq!(stands(&f, &task), (vec![on], false));
}

#[test]
fn puts_a_task_in_the_project_of_the_agent_that_made_it_else_in_its_parents() {
    let f = fixture();
    let lark = in_project(&f, "lark", Some("lark"));
    let fern = in_project(&f, "fern", Some("fern"));
    let none = in_project(&f, "none", None);
    let agents = made_by(&f, Some(&lark), "a", None);
    let humans = made_by(&f, None, "b", Some(&agents));
    let below = made_by(&f, None, "c", Some(&humans));
    let alone = made_by(&f, Some(&none), "g", None);
    let before = project(&f, &alone);
    for (key, task, agent, role) in [
        ("1", &agents, &fern, "lead"),
        ("2", &alone, &lark, "worker"),
    ] {
        let gave = assign_as(&f, None, task, key, agent.as_str(), role);
        assert_eq!(gave.0, 200, "{}", gave.1);
    }
    let own = made_by(&f, Some(&fern), "d", Some(&agents));
    let of_none = made_by(&f, Some(&none), "e", Some(&alone));
    let free = made_by(&f, None, "h", None);
    let lark = Some("lark".to_owned());
    assert_eq!(
        (
            before,
            [agents, humans, below, own, of_none, free].map(|task| project(&f, &task))
        ),
        (
            None,
            [
                lark.clone(),
                lark.clone(),
                lark.clone(),
                Some("fern".to_owned()),
                lark,
                None,
            ]
        )
    );
}

#[test]
fn puts_a_task_in_no_project_in_that_of_the_first_agent_given_it_that_is_in_one_for_good() {
    let f = fixture();
    let task = made(&f, "a", "b");
    let mut seen = Vec::new();
    for (key, name) in [("n", None), ("l", Some("lark")), ("f", Some("fern"))] {
        let agent = in_project(&f, key, name);
        let gave = assign_as(&f, None, &task, key, agent.as_str(), "worker");
        assert_eq!(gave.0, 200, "{}", gave.1);
        seen.push(project(&f, &task));
    }
    let lark = Some("lark".to_owned());
    assert_eq!(seen, [None, lark.clone(), lark]);
}

/// The event that last changed `task`.
fn last_change(f: &Fixture, task: &str) -> i64 {
    let task = task.to_owned();
    sql(f, move |db| {
        db.query_row(
            "SELECT updated_event_id FROM tasks WHERE id = ?",
            [task],
            |row| row.get(0),
        )
    })
}

#[test]
fn puts_the_subtasks_in_no_project_in_the_one_their_parent_is_given_and_no_others() {
    let f = fixture();
    let lark = in_project(&f, "lark", Some("lark"));
    let fern = in_project(&f, "fern", Some("fern"));
    let top = made_by(&f, None, "a", None);
    let below = made_by(&f, None, "b", Some(&top));
    let deep = made_by(&f, None, "c", Some(&below));
    let ferns = made_by(&f, None, "d", Some(&top));
    let gave = assign_as(&f, None, &ferns, "h", fern.as_str(), "worker");
    assert_eq!(gave.0, 200, "{}", gave.1);
    let beside = made_by(&f, None, "e", None);
    let done = finish_as(&f, None, &deep, &finishing("f", "done", None, false));
    assert_eq!(done.0, 200, "{}", done.1);
    let finish = last_change(&f, &deep);
    let gave = assign_as(&f, None, &top, "g", lark.as_str(), "worker");
    assert_eq!(gave.0, 200, "{}", gave.1);
    let named = |name: &str| Some(name.to_owned());
    assert_eq!(
        (
            [&top, &below, &deep, &ferns, &beside].map(|task| project(&f, task)),
            last_change(&f, &deep)
        ),
        (
            [
                named("lark"),
                named("lark"),
                named("lark"),
                named("fern"),
                None
            ],
            finish
        ),
        "and the finished one's last change is still its finish"
    );
}

#[test]
fn no_longer_has_a_task_put_off_once_it_is_finished() {
    let f = fixture();
    let task = made(&f, "a", "b");
    let off = set_as(&f, None, &task, "o", json!({ "putOff": true }));
    assert_eq!(off.0, 200, "{}", off.1);
    let before = stands(&f, &task).1;
    let ended = finish_as(&f, None, &task, &finishing("f", "cancelled", None, false));
    assert_eq!(ended.0, 200, "{}", ended.1);
    assert_eq!((before, stands(&f, &task).1), (true, false));
}
