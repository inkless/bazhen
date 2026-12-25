//! What the agent that owns a task is told when the agent on it ends before it is done.

use super::questions::{close, led};
use super::*;
use crate::task_mail::{Agent, abandoned_mail};

/// Records that `by` asked for `agent`'s close, or the human when it names none.
fn asked_to_close(f: &Fixture, agent: &AgentId, by: Option<&AgentId>) {
    let agent = agent.to_string();
    let by = by.map_or_else(|| "user".to_owned(), ToString::to_string);
    sql(f, move |db| {
        db.execute(
            "INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
             SELECT id, '2026-12-24T00:00:00.000Z', 'agent.closing', 'agent', ?, ?, '{}' FROM host",
            (agent, by),
        )
    });
}

/// Each mail queued after the first `before`, by whom it is to and what it says.
fn told(f: &Fixture, before: usize) -> Vec<(String, String)> {
    let text = |payload: &Value, key: &str| payload[key].as_str().unwrap().to_owned();
    f.mail()
        .iter()
        .filter(|(kind, _)| kind == "mailbox.queued")
        .skip(before)
        .map(|(_, payload)| (text(payload, "agentId"), text(payload, "body")))
        .collect()
}

/// The mail that tells `owner` `agent` left `task`, `failed` to start or closed.
fn left(
    f: &Fixture,
    owner: &AgentId,
    agent: &AgentId,
    task: &str,
    failed: bool,
) -> (String, String) {
    let id = agent.to_string();
    let name: String = sql(f, move |db| {
        db.query_row(
            "SELECT name FROM agent_sessions WHERE id = ?",
            [id],
            |row| row.get(0),
        )
    });
    let agent = Agent {
        id: agent,
        name: &name,
    };
    (
        owner.to_string(),
        abandoned_mail(&named(f, task), agent, failed),
    )
}

#[test]
fn tells_the_owner_of_a_task_once_that_the_agent_on_it_was_closed_a_restart_after_it_included() {
    let f = fixture();
    let (sub, ..) = led(&f);
    let before = bodies(&f).len();
    asked_to_close(&f, &f.to, None);
    close(&f, &f.to);
    let at_close = told(&f, before);
    f.started();
    assert_eq!(
        (at_close, told(&f, before).len()),
        (vec![left(&f, &f.peer, &f.to, &sub, false)], 1)
    );
}

#[test]
fn tells_an_owner_that_closed_the_agent_itself_nothing() {
    let f = fixture();
    led(&f);
    let before = bodies(&f).len();
    asked_to_close(&f, &f.to, Some(&f.peer));
    close(&f, &f.to);
    f.started();
    assert_eq!(told(&f, before), []);
}

#[test]
fn tells_no_one_of_a_close_that_leaves_another_agent_on_the_task_or_the_humans_task_empty() {
    let f = fixture();
    let (sub, ..) = led(&f);
    let other = f.launched_in("other", "worker");
    granted_id(&assign_as(
        &f,
        Some(&f.peer),
        &sub,
        "o",
        other.as_str(),
        "worker",
    ));
    let own = made(&f, "own", "b");
    granted_id(&assign_as(&f, None, &own, "own-w", f.to.as_str(), "worker"));
    let before = bodies(&f).len();
    asked_to_close(&f, &f.to, None);
    close(&f, &f.to);
    assert_eq!((told(&f, before), items(&f)), (vec![], vec![]));
}

#[test]
fn tells_the_owner_of_a_task_that_the_agent_launched_for_it_failed_to_start() {
    let f = fixture();
    let (task, ..) = led(&f);
    f.refuse_creates();
    let before = bodies(&f).len();
    let answer = create_as(
        &f,
        Some(&f.to),
        &json!({
            "idempotencyKey": "d", "title": "Pin Node", "brief": "b", "parentTaskId": task,
            "launch": { "harness": "claude-code", "role": "worker" },
        }),
    );
    let (sub, failed): (String, String) = sql(&f, |db| {
        db.query_row(
            "SELECT task_id, agent_session_id FROM assignments
             ORDER BY created_event_id DESC LIMIT 1",
            (),
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
    });
    let failed = AgentId::parse(&failed).unwrap();
    // The brief queued for the agent that never started is its own.
    let mut told = told(&f, before);
    told.retain(|(to, _)| to != failed.as_str());
    let (_, verdict, _) = super::wait::waited(&f, &sub, false);
    assert_eq!(
        (answer.0, told, verdict.as_str()),
        (502, vec![left(&f, &f.to, &failed, &sub, true)], "never")
    );
}

#[test]
fn tells_an_owner_at_start_once_of_an_agent_whose_close_ended_nothing_it_held() {
    let f = fixture();
    let (sub, ..) = led(&f);
    let before = bodies(&f).len();
    // The close was recorded, and the hook that would have ended its work wasn't.
    asked_to_close(&f, &f.to, None);
    f.set_state(&f.to, "closed");
    f.started();
    f.started();
    assert_eq!(told(&f, before), [left(&f, &f.peer, &f.to, &sub, false)]);
}

#[test]
fn tells_an_owner_at_start_of_an_agent_that_failed_to_start_as_one_that_did() {
    let f = fixture();
    let (sub, ..) = led(&f);
    let before = bodies(&f).len();
    f.set_state(&f.to, "failed");
    f.started();
    assert_eq!(told(&f, before), [left(&f, &f.peer, &f.to, &sub, true)]);
}

/// A lead and its worker both closed with their hooks failed: the lead's subtask goes up to the
/// owner above it, which is the one to hear that the worker is gone.
#[test]
fn tells_the_owner_a_task_is_lifted_to_and_not_the_one_that_ended_with_the_agent_on_it() {
    let f = fixture();
    let (task, ..) = led(&f);
    let worker = f.launched_in("below", "worker");
    let (status, below) = create_as(&f, Some(&f.to), &under("below", &task));
    assert_eq!(status, 200, "{below}");
    let below = below["taskId"].as_str().unwrap().to_owned();
    granted_id(&assign_as(
        &f,
        Some(&f.to),
        &below,
        "below-w",
        worker.as_str(),
        "worker",
    ));
    let before = bodies(&f).len();
    for agent in [&f.to, &worker] {
        asked_to_close(&f, agent, None);
        f.set_state(agent, "closed");
    }
    f.started();
    let told = told(&f, before);
    let expected = left(&f, &f.peer, &worker, &below, false);
    assert!(told.contains(&expected), "{expected:?} isn't in {told:?}");
}

#[test]
fn tells_no_owner_at_start_of_an_agent_a_daemon_that_told_no_one_closed() {
    let f = fixture();
    led(&f);
    let before = bodies(&f).len();
    asked_to_close(&f, &f.to, None);
    f.set_state(&f.to, "closed");
    let agent = f.to.to_string();
    sql(&f, move |db| {
        db.execute(
            "UPDATE assignments SET state = 'ended', end_reason = 'agent_closed'
             WHERE agent_session_id = ?",
            [agent],
        )
    });
    f.started();
    assert_eq!(told(&f, before), []);
}
