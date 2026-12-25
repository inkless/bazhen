//! A subtask an agent owns, given out under its standing on the task it is part of.

use super::*;

/// Makes "Pin Node" for `by` as part of `from`, or of the one task it leads, and puts `agent` on it
/// in `role`, as a create that starts a new agent does with the one it launches.
pub(super) fn part_given(
    f: &Fixture,
    by: &AgentId,
    key: &str,
    agent: &str,
    role: &str,
    from: Option<&str>,
) -> (u16, Value) {
    let parent = from.map_or_else(|| leads(f, by), str::to_owned);
    let body = json!({
        "idempotencyKey": key,
        "title": "Pin Node",
        "brief": "Pin Node 24 in CI.",
        "parentTaskId": parent,
    });
    let made = create_as(f, Some(by), &body);
    if made.0 != 200 {
        return made;
    }
    let task = made.1["taskId"].as_str().unwrap();
    let mut given = assign_as(f, Some(by), task, &format!("{key}-given"), agent, role);
    given.1["taskId"] = json!(task);
    given
}

/// The task `agent` was put on last, of those it is on.
fn leads(f: &Fixture, agent: &AgentId) -> String {
    let id = agent.as_str().to_owned();
    sql(f, move |db| {
        db.query_row(
            "SELECT task_id FROM assignments WHERE agent_session_id = ? AND state = 'active'
             ORDER BY created_event_id DESC LIMIT 1",
            [id],
            |row| row.get(0),
        )
    })
}

/// The subtask a delegation made.
pub(super) fn subtask(answer: &(u16, Value)) -> String {
    assert_eq!(answer.0, 200, "{}", answer.1);
    answer.1["taskId"].as_str().unwrap().to_owned()
}

/// A task the human made, with `agent` its lead: the task and that assignment.
pub(super) fn led(f: &Fixture, key: &str, agent: &AgentId) -> (String, String) {
    let task = made(f, key, "b");
    let assignment = granted_id(&assign_as(
        f,
        None,
        &task,
        &format!("{key}-c"),
        agent.as_str(),
        "lead",
    ));
    (task, assignment)
}

/// Turns an assignment into one of `role`, as made while Bazhen shipped a coordinator beside lead.
fn stored_as(f: &Fixture, assignment: &str, role: &'static str) {
    let id = assignment.to_owned();
    let changed = sql(f, move |db| {
        db.execute("UPDATE assignments SET role = ? WHERE id = ?", [role, &id])
    });
    assert_eq!(changed, 1);
}

/// A third agent, launched and running.
fn third(f: &Fixture) -> AgentId {
    f.launched_in("launch-3", "worker")
}

/// A task `owner` made, with `lead` as its lead, who delegated a subtask to `worker`:
/// the task, the lead's assignment and the subtask.
fn delegated_by_lead(
    f: &Fixture,
    owner: &AgentId,
    lead: &AgentId,
    worker: &AgentId,
) -> (String, String, String) {
    let body = json!({ "idempotencyKey": "c", "title": "Fix the build", "brief": "b" });
    let (status, made) = create_as(f, Some(owner), &body);
    assert_eq!(status, 200, "{made}");
    let task = made["taskId"].as_str().unwrap().to_owned();
    let leading = granted_id(&assign_as(
        f,
        Some(owner),
        &task,
        "l",
        lead.as_str(),
        "lead",
    ));
    let sub = subtask(&part_given(f, lead, "d", worker.as_str(), "worker", None));
    (task, leading, sub)
}

/// A task's id, owner, parent and the assignment it was delegated from.
pub(super) type TaskRow = (String, Option<String>, Option<String>, Option<String>);

/// Each task, oldest first.
pub(super) fn tasks(f: &Fixture) -> Vec<TaskRow> {
    sql(f, |db| {
        db.prepare(
            "SELECT id, owner_agent_id, parent_task_id, delegated_from FROM tasks
             ORDER BY created_event_id",
        )?
        .query_map((), |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .collect()
    })
}

/// The assignment `assignment` was granted under.
pub(super) fn granted_under(f: &Fixture, assignment: &Value) -> Option<String> {
    let id = assignment.as_str().unwrap().to_owned();
    sql(f, move |db| {
        db.query_row(
            "SELECT parent_assignment_id FROM assignments WHERE id = ?",
            [id],
            |row| row.get(0),
        )
    })
}

#[test]
fn makes_a_subtask_the_delegator_owns_under_its_task_and_mails_the_worker_what_it_is_part_of() {
    let f = fixture();
    let (parent, leading) = led(&f, "p", &f.to);
    let answer = part_given(&f, &f.to, "d", f.peer.as_str(), "worker", None);
    let sub = subtask(&answer);
    let last = bodies(&f).last().unwrap().clone();
    assert_eq!(
        (
            tasks(&f),
            granted_under(&f, &answer.1["assignmentId"]),
            last.contains(&format!("part of task {}", f.called(&parent)))
        ),
        (
            vec![
                (parent.clone(), None, None, None),
                (
                    sub,
                    Some(f.to.as_str().to_owned()),
                    Some(parent),
                    Some(leading.clone())
                ),
            ],
            Some(leading),
            true
        )
    );
}

#[test]
fn delegates_from_a_task_the_agent_owns_holding_no_role_on_it_under_no_assignment() {
    let f = fixture();
    let body = json!({ "idempotencyKey": "c", "title": "Fix the build", "brief": "b" });
    let (status, made) = create_as(&f, Some(&f.to), &body);
    assert_eq!(status, 200, "{made}");
    let owned = made["taskId"].as_str().unwrap().to_owned();
    let answer = part_given(&f, &f.to, "d", f.peer.as_str(), "worker", Some(&owned));
    let sub = subtask(&answer);
    let delegator = Some(f.to.as_str().to_owned());
    assert_eq!(
        (tasks(&f), granted_under(&f, &answer.1["assignmentId"])),
        (
            vec![
                (owned.clone(), delegator.clone(), None, None),
                (sub, delegator, Some(owned), None),
            ],
            None
        )
    );
}

#[test]
fn tells_the_delegator_when_the_worker_finishes_the_subtask() {
    let f = fixture();
    led(&f, "p", &f.to);
    let sub = subtask(&part_given(&f, &f.to, "d", f.peer.as_str(), "worker", None));
    let finished = finish_as(
        &f,
        Some(&f.peer),
        &sub,
        &finishing("f", "done", None, false),
    );
    assert_eq!(finished.0, 200, "{}", finished.1);
    assert!(bodies(&f).last().unwrap().contains(&format!(
        "Task {} (\"Pin Node\") was marked done by",
        f.called(&sub)
    )));
}

#[test]
fn hands_a_part_to_another_lead_who_hands_on_a_part_of_that() {
    let f = fixture();
    let worker = third(&f);
    let (_, leading) = led(&f, "p", &f.to);
    let part = subtask(&part_given(&f, &f.to, "d1", f.peer.as_str(), "lead", None));
    assert_eq!(
        tasks(&f).last().map(|row| (row.0.clone(), row.3.clone())),
        Some((part.clone(), Some(leading)))
    );
    let below = part_given(&f, &f.peer, "d2", worker.as_str(), "worker", Some(&part));
    assert_eq!(below.0, 200, "{}", below.1);
}

#[test]
fn lets_an_agent_that_holds_coordinator_hand_out_a_part_and_finish_as_a_lead_does() {
    let f = fixture();
    let (task, held) = led(&f, "p", &f.to);
    stored_as(&f, &held, "coordinator");
    let leading = part_given(&f, &f.to, "d", f.peer.as_str(), "lead", None);
    let finished = finish_as(&f, Some(&f.to), &task, &finishing("f", "done", None, true));
    assert_eq!((leading.0, finished.0), (200, 200));
    let state: String = sql(&f, move |db| {
        db.query_row("SELECT state FROM tasks WHERE id = ?", [task], |row| {
            row.get(0)
        })
    });
    assert_eq!(state, "done");
}

#[test]
fn counts_a_task_an_agent_holds_as_coordinator_toward_the_most_a_lead_may_hold() {
    let f = fixture();
    f.role_file(
        "lead",
        "---\ntitle: Lead\ngrants: [worker]\nmaxActiveTasks: 1\n---\nLead it.\n",
    );
    let (_, held) = led(&f, "p", &f.to);
    stored_as(&f, &held, "coordinator");
    let second = made(&f, "o", "b");
    assert_eq!(
        refused(&assign_as(&f, None, &second, "a", f.to.as_str(), "lead")),
        (
            409,
            format!(
                "{} already works on 1 task as a lead, the most a lead may at once: finish one \
                 first",
                f.to
            )
        )
    );
}

#[test]
fn assigns_a_person_s_own_coordinator_with_the_grants_its_file_gives() {
    let f = fixture();
    f.role_file(
        "coordinator",
        "---\ntitle: Dispatcher\ngrants: [reviewer]\n---\nDispatch it.\n",
    );
    let task = made(&f, "o", "b");
    granted_id(&assign_as(
        &f,
        None,
        &task,
        "a",
        f.to.as_str(),
        "coordinator",
    ));
    let asked = |key: &str, role: &str| part_given(&f, &f.to, key, f.peer.as_str(), role, None).0;
    assert_eq!([asked("d1", "worker"), asked("d2", "reviewer")], [403, 200]);
}

#[test]
fn moves_a_subtask_up_to_the_parents_owner_when_the_agent_that_owns_it_is_taken_off() {
    let f = fixture();
    let worker = third(&f);
    let (_, leading, sub) = delegated_by_lead(&f, &f.to, &f.peer, &worker);
    taken_off(&f, &leading);
    let owner = tasks(&f).into_iter().find(|t| t.0 == sub).and_then(|t| t.1);
    let now = format!("Task {} (\"Pin Node\") is now yours", f.called(&sub));
    assert_eq!(
        (owner, bodies(&f).iter().any(|body| body.contains(&now))),
        (Some(f.to.as_str().to_owned()), true)
    );
}

/// What the layer's key `key` keeps its request as.
pub(super) fn kept(f: &Fixture, key: &str) -> String {
    let key = format!("layer:work:once:{key}");
    sql(f, move |db| {
        db.query_row(
            "SELECT json_extract(response, '$.request') FROM idempotency_keys WHERE key = ?",
            [key],
            |row| row.get(0),
        )
    })
}
