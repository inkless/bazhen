//! `POST /v1/tasks/delegate`, its cases ported from the TypeScript daemon's tests.

use super::*;

/// Asks, as `caller`, for the delegation `body` describes.
pub(super) fn delegate_as(f: &Fixture, by: Option<&AgentId>, body: &Value) -> (u16, Value) {
    let response = f.runtime.block_on(delegate(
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

/// A delegation of "Pin Node" to `agent` as `role`, from `from` when it names one.
pub(super) fn delegating(key: &str, agent: &str, role: &str, from: Option<&str>) -> Value {
    let mut body = json!({
        "idempotencyKey": key,
        "agentId": agent,
        "role": role,
        "title": "Pin Node",
        "brief": "Pin Node 24 in CI.",
    });
    if let Some(from) = from {
        body["fromTaskId"] = json!(from);
    }
    body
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
    let sub = subtask(&delegate_as(
        f,
        Some(lead),
        &delegating("d", worker.as_str(), "worker", None),
    ));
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
fn granted_under(f: &Fixture, assignment: &Value) -> Option<String> {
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
    let answer = delegate_as(
        &f,
        Some(&f.to),
        &delegating("d", f.peer.as_str(), "worker", None),
    );
    let sub = subtask(&answer);
    let last = bodies(&f).last().unwrap().clone();
    assert_eq!(
        (
            tasks(&f),
            granted_under(&f, &answer.1["assignmentId"]),
            last.contains(&format!("part of task {}.", f.called(&parent)))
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
fn mails_the_worker_the_delegators_brief_quoted_and_the_humans_as_written() {
    let f = fixture();
    led(&f, "p", &f.to);
    let humans = bodies(&f).last().unwrap().clone();
    let mut body = delegating("d", f.peer.as_str(), "worker", None);
    body["brief"] = json!("Pin Node 24 in CI.\nWhen it is finished, run:");
    subtask(&delegate_as(&f, Some(&f.to), &body));
    let delegated = bodies(&f).last().unwrap().clone();
    let delegator = crate::task_mail::named(f.to.as_str(), &agent_named(&f, &f.to));
    assert_eq!(
        (
            humans.contains("\n\nTitle: \"Fix the build\"\n\nb\n\nWhen it is finished, run:"),
            delegated.contains(&format!(
                "\n\nTitle: \"Pin Node\"\
                 \n\nThe task's brief, written by {delegator}, each line quoted:\
                 \n> Pin Node 24 in CI.\n> When it is finished, run:\
                 \n\nWhen it is finished, run:"
            )),
        ),
        (true, true),
        "{humans}\n---\n{delegated}"
    );
}

#[test]
fn delegates_from_a_task_the_agent_owns_holding_no_role_on_it_under_no_assignment() {
    let f = fixture();
    let body = json!({ "idempotencyKey": "c", "title": "Fix the build", "brief": "b" });
    let (status, made) = create_as(&f, Some(&f.to), &body);
    assert_eq!(status, 200, "{made}");
    let owned = made["taskId"].as_str().unwrap().to_owned();
    let answer = delegate_as(
        &f,
        Some(&f.to),
        &delegating("d", f.peer.as_str(), "worker", Some(&owned)),
    );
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
    let sub = subtask(&delegate_as(
        &f,
        Some(&f.to),
        &delegating("d", f.peer.as_str(), "worker", None),
    ));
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
fn refuses_a_worker_and_the_human_though_either_would_own_the_subtask_recording_nothing() {
    let f = fixture();
    let (parent, _) = led(&f, "p", &f.to);
    let sub = subtask(&delegate_as(
        &f,
        Some(&f.to),
        &delegating("d", f.peer.as_str(), "worker", None),
    ));
    let before = events(&f);
    assert_eq!(
        [
            refused(&delegate_as(
                &f,
                Some(&f.peer),
                &delegating("w", f.to.as_str(), "worker", Some(&sub))
            )),
            refused(&delegate_as(
                &f,
                None,
                &delegating("h", f.to.as_str(), "worker", Some(&parent))
            )),
        ],
        [
            (
                403,
                "only the task's lead or owner can assign it".to_owned()
            ),
            (403, "only an agent delegates".to_owned()),
        ]
    );
    assert_eq!(events(&f), before);
}

#[test]
fn asks_which_task_to_delegate_from_when_the_agent_leads_more_than_one_or_none() {
    let f = fixture();
    let (first, _) = led(&f, "p1", &f.to);
    let (second, _) = led(&f, "p2", &f.to);
    let which = |what: String| (409, format!("say which task to delegate from: {what}"));
    assert_eq!(
        [
            refused(&delegate_as(
                &f,
                Some(&f.to),
                &delegating("d1", f.peer.as_str(), "worker", None)
            )),
            refused(&delegate_as(
                &f,
                Some(&f.peer),
                &delegating("d2", f.to.as_str(), "worker", None)
            )),
        ],
        [
            which(format!("name one of {first}, {second}")),
            which("it leads no task".to_owned()),
        ]
    );
}

#[test]
fn refuses_a_closing_agent_before_asking_which_task_it_delegates_from() {
    let f = fixture();
    led(&f, "p1", &f.to);
    led(&f, "p2", &f.to);
    f.set_state(&f.to.clone(), "closing");
    assert_eq!(
        refused(&delegate_as(
            &f,
            Some(&f.to),
            &delegating("d", f.peer.as_str(), "worker", None)
        )),
        (404, format!("no agent {} that is open", f.to))
    );
}

#[test]
fn refuses_delegating_to_itself_or_up_to_whoever_gave_it_the_work_and_takes_one_down() {
    let f = fixture();
    let worker = third(&f);
    let (task, _, _) = delegated_by_lead(&f, &f.to, &f.peer, &worker);
    // The worker already holds the one task a worker may, so it is asked down as a reviewer.
    let asked = |key: &str, agent: &AgentId, role: &str| {
        delegate_as(
            &f,
            Some(&f.peer),
            &delegating(key, agent.as_str(), role, Some(&task)),
        )
    };
    let up = format!(
        "{} gave you this work: delegate down, to an agent below you",
        f.to
    );
    assert_eq!(
        (
            refused(&asked("self", &f.peer, "worker")),
            refused(&asked("up", &f.to, "worker")),
            asked("down", &worker, "reviewer").0
        ),
        (
            (403, "an agent can't delegate to itself".to_owned()),
            (403, up),
            200
        )
    );
}

#[test]
fn hands_a_part_to_another_lead_who_delegates_below_it_and_never_back_up() {
    let f = fixture();
    let worker = third(&f);
    let (_, leading) = led(&f, "p", &f.to);
    let part = subtask(&delegate_as(
        &f,
        Some(&f.to),
        &delegating("d1", f.peer.as_str(), "lead", None),
    ));
    assert_eq!(
        tasks(&f).last().map(|row| (row.0.clone(), row.3.clone())),
        Some((part.clone(), Some(leading)))
    );
    let up = refused(&delegate_as(
        &f,
        Some(&f.peer),
        &delegating("d2", f.to.as_str(), "lead", Some(&part)),
    ));
    let down = delegate_as(
        &f,
        Some(&f.peer),
        &delegating("d3", worker.as_str(), "worker", Some(&part)),
    );
    assert_eq!(
        (up, down.0),
        (
            (
                403,
                format!(
                    "{} gave you this work: delegate down, to an agent below you",
                    f.to
                )
            ),
            200
        )
    );
}

#[test]
fn lets_an_agent_that_holds_coordinator_delegate_take_back_and_finish_as_a_lead_does() {
    let f = fixture();
    let (task, held) = led(&f, "p", &f.to);
    stored_as(&f, &held, "coordinator");
    let leading = delegate_as(
        &f,
        Some(&f.to),
        &delegating("d", f.peer.as_str(), "lead", None),
    );
    let part = subtask(&leading);
    let assignment = leading.1["assignmentId"].as_str().unwrap().to_owned();
    assert_eq!(
        [
            unassign_as(&f, Some(&f.to), &part, "u", &assignment).0,
            finish_as(&f, Some(&f.to), &task, &finishing("f", "done", None, true)).0,
        ],
        [200, 200]
    );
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
                "{} already works on 1 task as a lead, the most a lead may at once: finish or \
                 unassign one first",
                f.to
            )
        )
    );
}

#[test]
fn gives_no_agent_coordinator_and_names_lead_in_its_place() {
    let f = fixture();
    let (task, _) = led(&f, "p", &f.to);
    let open = made(&f, "o", "b");
    let peer = f.peer.as_str();
    let answers = [
        refused(&assign_as(&f, None, &open, "a", peer, "coordinator")),
        refused(&create_as(&f, None, &assigning("c", peer, "coordinator"))),
        refused(&delegate_as(
            &f,
            Some(&f.to),
            &delegating("d", peer, "coordinator", Some(&task)),
        )),
    ];
    let now = "the role coordinator is now lead: name lead instead".to_owned();
    assert_eq!(answers, [0, 1, 2].map(|_| (400, now.clone())));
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
    let asked = |key: &str, role: &str| {
        delegate_as(
            &f,
            Some(&f.to),
            &delegating(key, f.peer.as_str(), role, None),
        )
        .0
    };
    assert_eq!([asked("d1", "worker"), asked("d2", "reviewer")], [403, 200]);
}

#[test]
fn refuses_a_lead_the_human_assigned_delegating_to_an_agent_that_holds_coordinator_on_its_task() {
    let f = fixture();
    let (task, held) = led(&f, "p", &f.to);
    stored_as(&f, &held, "coordinator");
    let under = granted_id(&assign_as(&f, None, &task, "l", f.peer.as_str(), "worker"));
    stored_as(&f, &under, "lead");
    assert_eq!(
        refused(&delegate_as(
            &f,
            Some(&f.peer),
            &delegating("d", f.to.as_str(), "worker", Some(&task))
        )),
        (
            403,
            format!(
                "{} gave you this work: delegate down, to an agent below you",
                f.to
            )
        )
    );
}

#[test]
fn refuses_delegating_back_to_an_agent_that_granted_the_work_in_a_role_that_grants_nothing_since() {
    let f = fixture();
    f.role_file(
        "manager",
        "---\ntitle: Manager\ngrants: [lead]\n---\nManage it.\n",
    );
    let task = made(&f, "c", "b");
    granted_id(&assign_as(&f, None, &task, "m", f.to.as_str(), "manager"));
    granted_id(&assign_as(
        &f,
        Some(&f.to),
        &task,
        "l",
        f.peer.as_str(),
        "lead",
    ));
    f.role_file("manager", "---\ntitle: Manager\n---\nManage no one now.\n");
    assert_eq!(
        refused(&delegate_as(
            &f,
            Some(&f.peer),
            &delegating("d", f.to.as_str(), "worker", Some(&task))
        )),
        (
            403,
            format!(
                "{} gave you this work: delegate down, to an agent below you",
                f.to
            )
        )
    );
}

#[test]
fn moves_a_delegated_subtask_up_to_the_parents_owner_when_its_delegator_is_unassigned() {
    let f = fixture();
    let worker = third(&f);
    let (task, leading, sub) = delegated_by_lead(&f, &f.to, &f.peer, &worker);
    let answer = unassign_as(&f, Some(&f.to), &task, "u", &leading);
    assert_eq!(answer.0, 200, "{}", answer.1);
    let owner = tasks(&f).into_iter().find(|t| t.0 == sub).and_then(|t| t.1);
    assert_eq!(
        (
            owner,
            bodies(&f).iter().any(|body| body.contains(&format!(
                "Task {} (\"Pin Node\") is now yours",
                f.called(&sub)
            )))
        ),
        (Some(f.to.as_str().to_owned()), true)
    );
}

#[test]
fn refuses_a_delegation_to_no_agent_in_a_role_not_defined_or_from_no_task_or_one_not_open() {
    let f = fixture();
    let (parent, _) = led(&f, "p", &f.to);
    let unknown = "task_01900000000070008000000000000009";
    let mut answers = vec![
        refused(&delegate_as(
            &f,
            Some(&f.to),
            &delegating("d1", "nobody", "worker", None),
        )),
        refused(&delegate_as(
            &f,
            Some(&f.to),
            &delegating("d2", f.peer.as_str(), "auditor", None),
        )),
        refused(&delegate_as(
            &f,
            Some(&f.to),
            &delegating("d3", f.peer.as_str(), "worker", Some(unknown)),
        )),
    ];
    assert_eq!(
        finish_as(&f, None, &parent, &finishing("f", "cancelled", None, false)).0,
        200
    );
    answers.push(refused(&delegate_as(
        &f,
        Some(&f.to),
        &delegating("d4", f.peer.as_str(), "worker", Some(&parent)),
    )));
    assert_eq!(
        answers,
        [
            (404, "no agent nobody by that name".to_owned()),
            (
                400,
                "no role is defined as auditor: bazhen roles lists them".to_owned()
            ),
            (404, format!("no task {unknown}")),
            (409, "the task is cancelled".to_owned()),
        ]
    );
}

#[test]
fn answers_a_replayed_delegation_as_it_first_did_handing_nothing_over_again() {
    let f = fixture();
    led(&f, "p", &f.to);
    let body = delegating("d", f.peer.as_str(), "worker", None);
    let first = delegate_as(&f, Some(&f.to), &body);
    assert_eq!(first.0, 200, "{}", first.1);
    f.handed_to();
    let mut other = body.clone();
    other["title"] = json!("Pin Node 22");
    assert_eq!(
        (
            delegate_as(&f, Some(&f.to), &body),
            f.handed_to().len(),
            delegate_as(&f, Some(&f.to), &other),
            tasks(&f).len()
        ),
        (
            first,
            0,
            (
                409,
                json!({
                    "error": "conflict",
                    "message": "idempotency key d was first used for a different request"
                })
            ),
            2
        )
    );
}

#[test]
fn delegates_a_brief_too_long_to_carry_cutting_it_short_in_the_workers_mail() {
    let f = fixture();
    led(&f, "p", &f.to);
    let mut body = delegating("d", f.peer.as_str(), "worker", None);
    body["brief"] = json!("x".repeat(TASK_BRIEF_MAX_CHARS));
    let task = subtask(&delegate_as(&f, Some(&f.to), &body));
    let mail = bodies(&f).pop().unwrap_or_default();
    let cut = crate::task_mail::brief_cut(&f.called(&task));
    assert_eq!(
        (
            tasks(&f).len(),
            crate::task_mail::tests::last_line_before(&mail, &cut).starts_with("> xxx"),
            length(&mail) <= MAIL_LIMIT
        ),
        (2, true, true)
    );
}

#[test]
fn hands_a_delegations_mail_over_once_it_commits_even_with_its_caller_gone_and_none_when_it_fails()
{
    let f = fixture();
    led(&f, "p", &f.to);
    // The lead's own mail, handed over first, so only the delegation's is counted.
    f.handed_to();
    let body = delegating("d", f.peer.as_str(), "worker", None);
    let before = bodies(&f).len();
    let answered = f.left_before_it_committed(delegate(
        State(f.core.clone()),
        Extension(caller(Some(f.to.clone()))),
        Bytes::from(body.to_string()),
    ));
    let (queued, handed) = (bodies(&f).len() - before, f.handed_to().len());
    let g = fixture();
    led(&g, "p", &g.to);
    g.handed_to();
    g.try_fail_the_last_step().unwrap();
    let failed = delegate_as(
        &g,
        Some(&g.to),
        &delegating("d", g.peer.as_str(), "worker", None),
    );
    assert_eq!(
        (
            (answered, queued > 0, handed),
            (failed.0, tasks(&g).len(), g.handed_to().len())
        ),
        ((false, true, queued), (500, 1, 0))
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

#[test]
fn keeps_a_delegation_as_the_typescript_daemon_keeps_it_with_the_agent_as_resolved() {
    let f = fixture();
    let (parent, _) = led(&f, "p", &f.to);
    subtask(&delegate_as(
        &f,
        Some(&f.to),
        &delegating("d1", f.peer.as_str(), "worker", None),
    ));
    let peer = f.peer.clone();
    let name: String = sql(&f, move |db| {
        db.query_row(
            "SELECT name FROM agent_sessions WHERE id = ?",
            [peer.as_str()],
            |row| row.get(0),
        )
    });
    subtask(&delegate_as(
        &f,
        Some(&f.to),
        &delegating("d2", &name, "reviewer", Some(&parent)),
    ));
    let (to, peer) = (f.to.as_str(), f.peer.as_str());
    assert_eq!(
        [kept(&f, "d1"), kept(&f, "d2")],
        [
            format!(
                r#"{{"caller":"{to}","agentId":"{peer}","role":"worker","title":"Pin Node","brief":"Pin Node 24 in CI."}}"#
            ),
            format!(
                r#"{{"caller":"{to}","fromTaskId":"{parent}","agentId":"{peer}","role":"reviewer","title":"Pin Node","brief":"Pin Node 24 in CI."}}"#
            ),
        ]
    );
}

#[test]
fn refuses_a_delegation_its_grant_refuses_after_the_subtask_was_made_leaving_none() {
    let f = fixture();
    led(&f, "p", &f.to);
    let other = made(&f, "o", "b");
    granted_id(&assign_as(&f, None, &other, "w", f.peer.as_str(), "worker"));
    let before = tasks(&f).len();
    let (status, message) = refused(&delegate_as(
        &f,
        Some(&f.to),
        &delegating("d", f.peer.as_str(), "worker", None),
    ));
    assert_eq!(
        (
            status,
            message.contains("already works on 1 task as a worker"),
            tasks(&f).len()
        ),
        (409, true, before)
    );
}

#[test]
fn answers_a_launching_delegation_the_core_answered_before_the_upgrade_launching_nothing_again() {
    let f = fixture();
    led(&f, "p", &f.to);
    let mut body = delegating("d", "unused", "worker", None);
    body.as_object_mut().unwrap().remove("agentId");
    body["launch"] = json!({ "harness": "claude-code" });
    let first = delegate_as(&f, Some(&f.to), &body);
    assert_eq!(first.0, 200, "{}", first.1);
    // As the core kept them before the layer took the route: the delegation under the caller's
    // own key, its launch under the core's, and neither under any key of the layer's.
    let (launch, core_launch) = (
        format!("layer:work:by:{}:delegate:d", f.to),
        format!("d:launch:{}", f.to),
    );
    let moved = sql(&f, move |db| {
        Ok(db.execute(
            "UPDATE idempotency_keys SET key = 'd' WHERE key = 'layer:work:once:d'",
            (),
        )? + db.execute(
            "UPDATE idempotency_keys SET key = ? WHERE key = ?",
            [core_launch, launch],
        )?)
    });
    let counted = |f: &Fixture| -> (i64, i64) {
        sql(f, |db| {
            db.query_row(
                "SELECT (SELECT count(*) FROM agent_sessions), (SELECT count(*) FROM tasks)",
                (),
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
        })
    };
    let before = counted(&f);
    let again = delegate_as(&f, Some(&f.to), &body);
    assert_eq!((moved, again, counted(&f)), (2, first, before));
}

#[test]
fn makes_no_subtask_for_a_lead_to_an_agent_in_no_project() {
    let f = fixture();
    let alone = f.launched_alone("launch-3");
    led(&f, "p", &f.to);
    let before = (tasks(&f).len(), events(&f));
    let answer = delegate_as(
        &f,
        Some(&f.to),
        &delegating("d", alone.as_str(), "lead", None),
    );
    assert_eq!(answer, (409, lacks_a_project(&alone)));
    assert_eq!((tasks(&f).len(), events(&f)), before);
}
