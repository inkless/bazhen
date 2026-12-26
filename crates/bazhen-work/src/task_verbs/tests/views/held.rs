//! The `work.assignments` view asked for one agent: what it holds, or what it worked on last.

use super::super::reopen::reopen_as;
use super::*;

/// The view of `agent`'s assignments.
fn of(f: &Fixture, agent: &AgentId) -> Value {
    let path = format!("/v1/views/work.assignments?agent={}", agent.as_str());
    let (status, view) = send(f, &router(f, true), "GET", &path, None);
    assert_eq!(status, 200, "{view}");
    view["body"].clone()
}

/// The task the view says `agent` worked on last.
fn last_of(f: &Fixture, agent: &AgentId) -> Value {
    of(f, agent)["fields"]["last"]["taskId"].clone()
}

fn done_by(f: &Fixture, by: Option<&AgentId>, task: &str, key: &str) {
    let answer = finish_as(f, by, task, &finishing(key, "done", None, false));
    assert_eq!(answer.0, 200, "{}", answer.1);
}

fn worker_on(f: &Fixture, task: &str, key: &str, agent: &AgentId) -> String {
    granted_id(&assign_as(f, None, task, key, agent.as_str(), "worker"))
}

#[test]
fn shows_only_what_the_agent_asked_for_holds() {
    let f = fixture();
    let (fix, ship) = (made(&f, "a", "b"), made_titled(&f, "b", "Ship it", "b"));
    worker_on(&f, &fix, "c", &f.peer);
    let held = worker_on(&f, &ship, "d", &f.to);
    let row = json!({
        "id": held, "agentId": f.to.as_str(), "taskId": ship, "shortId": f.called(&ship),
        "title": "Ship it", "preset": "worker",
    });
    assert_eq!(
        of(&f, &f.to),
        json!({
            "fields": { "openTasks": 2, "assignmentCount": 1 },
            "lists": { "assignments": [row] },
        })
    );
}

#[test]
fn names_the_task_an_agent_worked_on_last_once_it_is_finished() {
    let f = fixture();
    let (first, second) = (made(&f, "a", "b"), made_titled(&f, "b", "Ship it", "b"));
    let ended = worker_on(&f, &second, "c", &f.to);
    let leading = assign_as(&f, None, &first, "d", f.to.as_str(), "lead");
    assert_eq!(leading.0, 200, "{}", leading.1);
    done_by(&f, None, &first, "e");
    done_by(&f, None, &second, "f");
    let row = json!({
        "id": ended, "agentId": f.to.as_str(), "taskId": second, "shortId": f.called(&second),
        "title": "Ship it", "preset": "worker",
    });
    assert_eq!(
        of(&f, &f.to),
        json!({
            "fields": { "openTasks": 0, "assignmentCount": 0, "last": row },
            "lists": { "assignments": [] },
        })
    );
}

#[test]
fn names_the_task_whose_part_an_agent_finished_while_another_goes_on_with_it() {
    let f = fixture();
    let task = made(&f, "a", "b");
    let lead = assign_as(&f, None, &task, "c", f.peer.as_str(), "lead");
    assert_eq!(lead.0, 200, "{}", lead.1);
    let part = assign_as(&f, Some(&f.peer), &task, "d", f.to.as_str(), "worker");
    assert_eq!(part.0, 200, "{}", part.1);
    done_by(&f, Some(&f.to), &task, "e");
    let opened = reopen_as(&f, None, &task, "f", json!({}));
    assert_eq!(opened.0, 200, "{}", opened.1);
    assert_eq!(
        (last_of(&f, &f.to), last_of(&f, &f.peer)),
        (json!(task), Value::Null)
    );
}

#[test]
fn names_no_last_task_of_an_agent_given_it_back() {
    let f = fixture();
    let task = made(&f, "a", "b");
    worker_on(&f, &task, "c", &f.to);
    done_by(&f, None, &task, "d");
    let before = last_of(&f, &f.to);
    let opened = reopen_as(&f, None, &task, "e", json!({}));
    assert_eq!(opened.0, 200, "{}", opened.1);
    let view = of(&f, &f.to);
    assert_eq!(
        (
            before,
            &view["fields"]["last"],
            &view["lists"]["assignments"][0]["taskId"]
        ),
        (json!(task), &Value::Null, &json!(task))
    );
}

#[test]
fn names_no_last_task_of_an_agent_taken_off_one_since() {
    let f = fixture();
    let (done, taken) = (made(&f, "a", "b"), made_titled(&f, "b", "Ship it", "b"));
    worker_on(&f, &done, "c", &f.to);
    done_by(&f, None, &done, "d");
    let before = last_of(&f, &f.to);
    taken_off(&f, &worker_on(&f, &taken, "e", &f.to));
    assert_eq!((before, last_of(&f, &f.to)), (json!(done), Value::Null));
}

#[test]
fn says_nothing_of_a_last_task_when_asked_for_every_agents() {
    let f = fixture();
    let task = made(&f, "a", "b");
    worker_on(&f, &task, "c", &f.to);
    done_by(&f, None, &task, "d");
    let (status, view) = super::assignments(&f);
    assert_eq!(
        (status, &view["body"], last_of(&f, &f.to)),
        (
            200,
            &json!({
                "fields": { "openTasks": 0, "assignmentCount": 0 },
                "lists": { "assignments": [] },
            }),
            json!(task)
        )
    );
}
