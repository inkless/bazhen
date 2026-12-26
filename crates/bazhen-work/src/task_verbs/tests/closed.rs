//! What the agent that owns a task is told when the agent on it ends before it is done.

use super::subtasks::{led as leads, part_given, subtask};
use super::*;
use crate::task_mail::{Agent, abandoned_mail, completed_mail, finished_mail, owner_told};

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
fn leaves_a_closed_leads_workers_at_work_and_tells_the_lead_after_it_when_each_is_done() {
    let f = fixture();
    let (task, _) = leads(&f, "p", &f.peer);
    let workers = [f.to.clone(), f.launched_in("launch-3", "worker")];
    let parts = ["one", "two"]
        .iter()
        .zip(&workers)
        .map(|(key, worker)| {
            subtask(&part_given(
                &f,
                &f.peer,
                key,
                worker.as_str(),
                "worker",
                None,
            ))
        })
        .collect::<Vec<_>>();
    let before = bodies(&f).len();
    close(&f, &f.peer);
    f.started();
    let on = |part: &String| {
        let on = f.detail(part).assignments;
        on.into_iter()
            .map(|a| (a.agent_id, a.state.as_str()))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        (
            told(&f, before),
            items(&f),
            parts.iter().map(on).collect::<Vec<_>>()
        ),
        (
            vec![],
            vec![],
            workers
                .iter()
                .map(|worker| vec![(worker.clone(), "active")])
                .collect()
        )
    );

    let next = f.launched_in("launch-4", "lead");
    granted_id(&assign_as(&f, None, &task, "n", next.as_str(), "lead"));
    let before = bodies(&f).len();
    let mut mail = Vec::new();
    for (part, worker) in parts.iter().zip(&workers) {
        let done = finishing(part, "done", Some("It is pinned."), false);
        assert_eq!(finish_as(&f, Some(worker), part, &done).0, 200);
        let name = agent_named(&f, worker);
        let from = Agent {
            id: worker,
            name: &name,
        };
        mail.push((
            next.to_string(),
            finished_mail(
                &named(&f, part),
                TaskOutcome::Done,
                Some(from),
                Some("It is pinned."),
            ),
        ));
    }
    assert_eq!(told(&f, before), mail);
}

#[test]
fn tells_the_others_on_a_task_of_a_part_done_once_the_lead_that_gave_it_is_closed() {
    let f = fixture();
    let (task, _) = leads(&f, "p", &f.peer);
    let other = f.launched_in("launch-3", "worker");
    for (key, worker) in [("one", &f.to), ("two", &other)] {
        granted_id(&assign_as(
            &f,
            Some(&f.peer),
            &task,
            key,
            worker.as_str(),
            "worker",
        ));
    }
    close(&f, &f.peer);
    let next = f.launched_in("launch-4", "lead");
    granted_id(&assign_as(&f, None, &task, "n", next.as_str(), "lead"));
    let before = bodies(&f).len();
    let answer = finish_as(&f, Some(&f.to), &task, &finishing("d", "done", None, false));
    assert_eq!(answer.0, 200, "{}", answer.1);
    let name = agent_named(&f, &f.to);
    let done = completed_mail(
        &named(&f, &task),
        Agent {
            id: &f.to,
            name: &name,
        },
        None,
    );
    assert_eq!(
        told(&f, before),
        [&other, &next].map(|agent| (agent.to_string(), done.clone()))
    );
}

#[test]
fn tells_the_lead_alone_that_its_part_is_done_while_another_agent_is_on_its_task() {
    let f = fixture();
    let (task, _) = leads(&f, "p", &f.peer);
    let reviewer = f.launched_in("launch-3", "reviewer");
    granted_id(&assign_as(
        &f,
        None,
        &task,
        "r",
        reviewer.as_str(),
        "reviewer",
    ));
    let part = subtask(&part_given(
        &f,
        &f.peer,
        "one",
        f.to.as_str(),
        "worker",
        None,
    ));
    let before = bodies(&f).len();
    let answer = finish_as(&f, Some(&f.to), &part, &finishing("d", "done", None, false));
    assert_eq!(answer.0, 200, "{}", answer.1);
    let name = agent_named(&f, &f.to);
    let from = Agent {
        id: &f.to,
        name: &name,
    };
    assert_eq!(
        told(&f, before),
        [(
            f.peer.to_string(),
            owner_told(&named(&f, &part), TaskOutcome::Done, Some(from), None)
        )]
    );
}

#[test]
fn finishes_what_a_closed_lead_gave_out_telling_no_one_where_only_the_worker_is_left() {
    let f = fixture();
    let (above, _) = leads(&f, "p", &f.peer);
    let part = subtask(&part_given(
        &f,
        &f.peer,
        "one",
        f.to.as_str(),
        "worker",
        Some(&above),
    ));
    let (task, _) = leads(&f, "q", &f.peer);
    let other = f.launched_in("launch-3", "worker");
    granted_id(&assign_as(
        &f,
        Some(&f.peer),
        &task,
        "w",
        other.as_str(),
        "worker",
    ));
    close(&f, &f.peer);
    let before = bodies(&f).len();
    let finished = [(&part, &f.to), (&task, &other)].map(|(on, by)| {
        let answer = finish_as(&f, Some(by), on, &finishing(on, "done", None, false));
        (answer.0, f.detail(on).state.as_str().to_owned())
    });
    assert_eq!(
        (finished, told(&f, before)),
        ([(200, "done".to_owned()), (200, "done".to_owned())], vec![])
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
