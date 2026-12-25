//! The verbs that give agents work, over agents launched on the fake runtime.

use std::ops::Deref;

use bazhen_daemon::config::LaunchLimits;
use bazhen_daemon::layer::{Launch, MAIL_LIMIT, Undelivered, length};
use bazhen_daemon::testing::{Daemon, StubHarness, caller, pull, taking};
use bazhen_harness::Delivery;
use bazhen_protocol::agents::HarnessId;
use bazhen_protocol::names::NameOrNone;
use bazhen_protocol::text::TASK_BRIEF_MAX_CHARS;
use serde_json::{Value, json};

use super::*;
use crate::testing::{acting, on_store};

mod asked;
mod broadcast;
mod delegate;
mod delegate_launch;
mod edge;
mod escalate;
mod projects;
mod question_lists;
mod questions;
mod reopen;
mod routes;
mod set;
mod short_ids;
mod state;
mod views;
mod wait;

/// The daemon, its store opened with the work layer, and the handle the layer's routes are given.
pub(super) struct Fixture {
    daemon: Daemon,
    pub(super) core: RouteCore,
}

impl Deref for Fixture {
    type Target = Daemon;

    fn deref(&self) -> &Daemon {
        &self.daemon
    }
}

impl Fixture {
    /// Each mail event's type and payload, in order.
    pub(super) fn mail(&self) -> Vec<(String, Value)> {
        self.try_mail().unwrap()
    }

    /// Writes the user's role file `key`, as `text`, to the daemon's config folder.
    pub(super) fn role_file(&self, key: &str, text: &str) {
        let roles = self.config().join("roles");
        std::fs::create_dir_all(&roles).unwrap();
        std::fs::write(roles.join(format!("{key}.md")), text).unwrap();
    }

    /// Sets an agent's state as its row records it.
    pub(super) fn set_state(&self, agent: &AgentId, state: &'static str) {
        self.try_set_state(agent, state).unwrap();
    }

    /// The status `route` answered, and its JSON, null where it wasn't JSON.
    pub(super) fn answer(&self, route: impl Future<Output = Response>) -> (u16, Value) {
        let response = self.runtime.block_on(route);
        let status = response.status().as_u16();
        let bytes = self
            .runtime
            .block_on(axum::body::to_bytes(response.into_body(), 1 << 20))
            .unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    /// Whether `route` answered before the write it queued committed; see the daemon's helper.
    pub(super) fn left_before_it_committed(&self, route: impl Future<Output = Response>) -> bool {
        self.try_left_before_it_committed(route).unwrap()
    }

    /// Runs the start hook the layer brings, as the daemon does once its store is open: none, for
    /// a layer that brings none.
    pub(super) fn started(&self) {
        self.try_start_hooks(&[crate::layer()]).unwrap();
    }

    /// An agent the human launched in `role` under `key`, running.
    pub(super) fn launched_in(&self, key: &str, role: &str) -> AgentId {
        self.launched(key, role, "~/repo", None)
    }

    /// An agent the human launched as a worker in no project under `key`, running.
    pub(super) fn launched_alone(&self, key: &str) -> AgentId {
        self.launched(key, "worker", "~/repo", Some(NameOrNone::None))
    }

    /// An agent the human launched as a worker in the root, in a project named for it, running.
    pub(super) fn launched_in_root(&self, key: &str) -> AgentId {
        let project = NameOrNone::Name("atlas".to_owned());
        self.launched(key, "worker", "/", Some(project))
    }

    fn launched(&self, key: &str, role: &str, cwd: &str, project: Option<NameOrNone>) -> AgentId {
        let launch = Launch {
            idempotency_key: key.to_owned(),
            harness: HarnessId::ClaudeCode,
            cwd: cwd.to_owned(),
            project,
            name: None,
            theme: None,
            cols: None,
            rows: None,
            compact_window_tokens: None,
            model: None,
            permission_mode: None,
            session: None,
            launcher: None,
            launcher_digest: None,
            prompt: String::new(),
            labels: crate::roles::role_labels(&Role::parse(role).unwrap()).unwrap(),
            by: None,
        };
        let acting = acting(self, None);
        let (launched, _) = self
            .runtime
            .block_on(acting.launch(launch, |_, _| Ok::<_, std::convert::Infallible>(())))
            .unwrap();
        self.set_state(&launched.agent_id, "running");
        launched.agent_id
    }

    /// What mail calls `task`: its short id.
    pub(super) fn called(&self, task: &str) -> String {
        self.detail(task).short_id.unwrap().to_string()
    }

    /// Task `task` as `GET /v1/tasks/:id` reads it.
    pub(super) fn detail(&self, task: &str) -> TaskDetail {
        let task = TaskId::parse(task).unwrap();
        self.runtime
            .block_on(self.core.read(move |g| Ok(TaskReads(g).task_detail(&task))))
            .unwrap()
            .unwrap()
            .unwrap()
            .unwrap()
    }
}

/// The fixture, its agents taking their mail by pulling it.
pub(super) fn fixture() -> Fixture {
    fixture_with(pull())
}

/// The fixture, its agents' harness `stub`.
pub(super) fn fixture_with(stub: StubHarness) -> Fixture {
    fixture_on(stub, LaunchLimits::default(), 100)
}

/// The fixture, its agents' harness `stub`, their launches held to `limits`, with room for
/// `terminals` open at once.
pub(super) fn fixture_on(stub: StubHarness, limits: LaunchLimits, terminals: u64) -> Fixture {
    let daemon = Daemon::try_layered(stub, limits, terminals, &[crate::layer()]).unwrap();
    let core = daemon.try_route_core("work").unwrap();
    Fixture { daemon, core }
}

/// A task the human made, with `brief`.
pub(super) fn made(f: &Fixture, key: &str, brief: &str) -> String {
    made_titled(f, key, "Fix the build", brief)
}

/// A task the human made, titled `title`, with `brief`.
pub(super) fn made_titled(f: &Fixture, key: &str, title: &str, brief: &str) -> String {
    let body = json!({ "idempotencyKey": key, "title": title, "brief": brief });
    let answer = f.answer(crate::tasks::create_task(
        State(f.core.clone()),
        Extension(caller(None)),
        Bytes::from(body.to_string()),
    ));
    assert_eq!(answer.0, 200, "{}", answer.1);
    answer.1["taskId"].as_str().unwrap().to_owned()
}

/// Asks, as `caller`, that `agent` be given `role` on `task`.
pub(super) fn assign_as(
    f: &Fixture,
    by: Option<&AgentId>,
    task: &str,
    key: &str,
    agent: &str,
    role: &str,
) -> (u16, Value) {
    let body = json!({ "idempotencyKey": key, "agentId": agent, "role": role });
    f.answer(assign(
        State(f.core.clone()),
        Extension(caller(by.cloned())),
        PathId(task.to_owned()),
        Bytes::from(body.to_string()),
    ))
}

/// The status and message of a refusal.
pub(super) fn refused(answer: &(u16, Value)) -> (u16, String) {
    (
        answer.0,
        answer.1["message"].as_str().unwrap_or_default().to_owned(),
    )
}

/// The bodies of the mail queued, in order.
pub(super) fn bodies(f: &Fixture) -> Vec<String> {
    f.mail()
        .into_iter()
        .filter(|(kind, _)| kind == "mailbox.queued")
        .map(|(_, payload)| payload["body"].as_str().unwrap().to_owned())
        .collect()
}

/// How many assignments were granted.
pub(super) fn granted(f: &Fixture) -> usize {
    on_store(f, |store| {
        store
            .reads()
            .events(0, 1000)
            .unwrap()
            .iter()
            .filter(|e| e.kind == "assignment.granted")
            .count()
    })
}

#[test]
fn mails_an_assignee_new_to_its_role_the_roles_prompt_then_the_brief_handed_over_once_committed() {
    let f = fixture();
    let task = made(&f, "c", "It fails on Node 26.");
    let answer = assign_as(&f, None, &task, "a", f.to.as_str(), "worker");
    assert_eq!(answer.0, 200, "{}", answer.1);
    let mail = bodies(&f);
    assert_eq!(mail.len(), 2, "{mail:?}");
    assert!(mail[0].starts_with(&format!(
        "## Your role on task {}: Worker\n\n",
        f.called(&task)
    )));
    assert!(mail[1].starts_with(&format!(
        "You are assigned to task {} as its worker, by the human.\n\nTitle: \"Fix the build\"\
         \n\nIt fails on Node 26.\n\n",
        f.called(&task)
    )));
    assert_eq!(f.handed_to(), [f.to.clone(), f.to.clone()]);
    let detail = f.detail(&task);
    let held = &detail.assignments[0];
    assert_eq!(
        (
            held.id.as_str(),
            &held.agent_id,
            held.role.as_str(),
            &held.parent_assignment_id
        ),
        (
            answer.1["assignmentId"].as_str().unwrap(),
            &f.to,
            "worker",
            &None
        )
    );
    assert_eq!(answer.1["eventIds"].as_array().unwrap().len(), 3);
}

#[test]
fn sends_a_roles_prompt_only_to_an_agent_neither_launched_in_it_nor_holding_it_before() {
    let f = fixture();
    let launched = f.launched_in("launch-3", "reviewer");
    let (one, two) = (made(&f, "c1", "b"), made(&f, "c2", "b"));
    for (task, key, agent) in [
        (&one, "a1", &f.to),
        (&two, "a2", &f.to),
        (&one, "a3", &launched),
    ] {
        let answer = assign_as(&f, None, task, key, agent.as_str(), "reviewer");
        assert_eq!(answer.0, 200, "{}", answer.1);
    }
    let heads: Vec<String> = bodies(&f)
        .iter()
        .map(|body| body.lines().next().unwrap().to_owned())
        .collect();
    let [one, two] = [one, two].map(|task| f.called(&task));
    assert_eq!(
        heads,
        [
            format!("## Your role on task {one}: Reviewer"),
            format!("You are assigned to task {one} as its reviewer, by the human."),
            format!("You are assigned to task {two} as its reviewer, by the human."),
            format!("You are assigned to task {one} as its reviewer, by the human."),
        ]
    );
}

#[test]
fn refuses_what_it_cant_assign_and_records_and_hands_over_nothing() {
    let f = fixture();
    let task = made(&f, "c", "b");
    let (to, peer) = (f.to.as_str().to_owned(), f.peer.as_str().to_owned());
    let unknown = "task_0190a1b2c3d47abc8def0123456789ff";
    let mut answers = vec![
        refused(&assign_as(&f, None, &task, "k1", &to, "auditor")),
        refused(&assign_as(&f, None, &task, "k2", "nobody", "worker")),
        refused(&assign_as(&f, None, unknown, "k3", &to, "worker")),
        refused(&assign_as(&f, None, "nonsense", "k4", &to, "worker")),
        (
            assign_as(&f, Some(&f.peer), &task, "k5", &to, "worker").0,
            String::new(),
        ),
    ];
    f.set_state(&f.to.clone(), "closed");
    answers.push(refused(&assign_as(&f, None, &task, "k6", &to, "worker")));
    f.set_state(&f.peer.clone(), "lost");
    answers.push(refused(&assign_as(
        &f,
        Some(&f.peer),
        &task,
        "k7",
        &to,
        "worker",
    )));
    assert_eq!(
        answers,
        [
            (
                400,
                "no role is defined as auditor: bazhen roles lists them".to_owned()
            ),
            (404, "no agent nobody by that name".to_owned()),
            (404, format!("no task {unknown}")),
            (404, "no task nonsense".to_owned()),
            (403, String::new()),
            (404, format!("no agent {to} that can take a task")),
            (404, format!("no agent {peer} that is open")),
        ]
    );
    assert_eq!(
        (granted(&f), bodies(&f).len(), f.handed_to().len()),
        (0, 0, 0)
    );
}

#[test]
fn grants_a_role_the_user_wrote_after_the_daemon_started_and_by_its_file_as_it_reads_now() {
    let f = fixture();
    let task = made(&f, "c", "b");
    let before = refused(&assign_as(&f, None, &task, "a1", f.to.as_str(), "tester"));
    f.role_file(
        "tester",
        "---\ntitle: Tester\ngrants: [worker]\n---\nTest it.\n",
    );
    let after = assign_as(&f, None, &task, "a2", f.to.as_str(), "tester");
    let prompt = bodies(&f)
        .into_iter()
        .find(|body| body.contains("Test it."));
    assert_eq!(
        (before, after.0, prompt.is_some()),
        (
            (
                400,
                "no role is defined as tester: bazhen roles lists them".to_owned()
            ),
            200,
            true
        ),
        "{}",
        after.1
    );
}

/// How a grant of lead to `agent`, in no project, is refused.
pub(super) fn lacks_a_project(agent: &AgentId) -> Value {
    json!({
        "error": "need_unmet",
        "message": format!("the role lead needs project, and agent {agent} is in none"),
    })
}

#[test]
fn gives_a_role_that_needs_a_project_to_no_agent_in_none_whoever_asks() {
    let f = fixture();
    let alone = f.launched_alone("launch-3");
    let (_, leading) = delegate::led(&f, "p", &f.to);
    let task = made(&f, "c", "b");
    let own = json!({ "idempotencyKey": "o", "title": "T", "brief": "b" });
    let (status, owned) = create_as(&f, Some(&f.to), &own);
    assert_eq!((status, leading.is_empty()), (200, false), "{owned}");
    let owned = owned["taskId"].as_str().unwrap().to_owned();
    let before = (granted(&f), bodies(&f).len(), events(&f));
    let human = assign_as(&f, None, &task, "a1", alone.as_str(), "lead");
    let agent = assign_as(&f, Some(&f.to), &owned, "a2", alone.as_str(), "lead");
    let after = (granted(&f), bodies(&f).len(), events(&f));
    assert_eq!(
        [human, agent],
        [
            (409, lacks_a_project(&alone)),
            (409, lacks_a_project(&alone))
        ]
    );
    assert_eq!(after, before);
    let given = [
        assign_as(&f, None, &task, "a3", alone.as_str(), "worker"),
        assign_as(&f, None, &task, "a4", f.peer.as_str(), "lead"),
    ];
    assert_eq!(given.each_ref().map(|g| g.0), [200, 200], "{given:?}");
}

#[test]
fn makes_no_task_whose_role_its_agent_lacks_a_project_for() {
    let f = fixture();
    let alone = f.launched_alone("launch-3");
    let before = events(&f);
    let answer = create_as(&f, None, &assigning("c", alone.as_str(), "lead"));
    assert_eq!(answer, (409, lacks_a_project(&alone)));
    assert_eq!((tasks_made(&f).len(), events(&f)), (0, before));
}

#[test]
fn records_no_assignment_when_its_agent_takes_no_mail() {
    let f = fixture_with(StubHarness::new(taking(Delivery::None)));
    let task = made(&f, "c", "b");
    let answer = assign_as(&f, None, &task, "a", f.to.as_str(), "worker");
    assert_eq!(
        (refused(&answer), granted(&f)),
        ((404, format!("no agent {} that takes mail", f.to)), 0)
    );
}

#[test]
fn hands_an_assignments_mail_over_only_once_its_write_commits() {
    let f = fixture();
    let task = made(&f, "c", "b");
    // The first answer the write keeps is its last step: refusing it fails the write after the
    // grant has queued its mail.
    f.try_fail_the_last_step().unwrap();
    let answer = assign_as(&f, None, &task, "a", f.to.as_str(), "worker");
    assert_eq!(
        (answer.0, granted(&f), bodies(&f).len(), f.handed_to().len()),
        (500, 0, 0, 0)
    );
}

#[test]
fn hands_over_the_mail_of_an_assignment_whose_caller_left_before_it_committed() {
    let f = fixture();
    let task = made(&f, "c", "b");
    let made_task = task.clone();
    let body = json!({ "idempotencyKey": "a", "agentId": f.to.as_str(), "role": "worker" });
    let before = bodies(&f).len();
    let assigned = f.left_before_it_committed(assign(
        State(f.core.clone()),
        Extension(caller(None)),
        PathId(task),
        Bytes::from(body.to_string()),
    ));
    let (assign_queued, assign_handed) = (bodies(&f).len() - before, f.handed_to().len());
    let asking = assigning("m", f.peer.as_str(), "worker").to_string();
    let (asked, grant) = crate::tasks::asked(asking.as_bytes()).unwrap();
    let before = bodies(&f).len();
    let human = caller(None);
    let created = f.left_before_it_committed(create(&f.core, &human, asked, grant));
    let (create_queued, create_handed) = (bodies(&f).len() - before, f.handed_to().len());
    let assignment = assignments(&f)[0].0.clone();
    let body = json!({ "idempotencyKey": "u", "assignmentId": assignment });
    let before = bodies(&f).len();
    let unassigned = f.left_before_it_committed(unassign(
        State(f.core.clone()),
        Extension(caller(None)),
        PathId(made_task),
        Bytes::from(body.to_string()),
    ));
    let (unassign_queued, unassign_handed) = (bodies(&f).len() - before, f.handed_to().len());
    let created_task: String = sql(&f, |db| {
        db.query_row(
            "SELECT task_id FROM assignments ORDER BY created_event_id DESC LIMIT 1",
            (),
            |row| row.get(0),
        )
    });
    let body = json!({ "idempotencyKey": "d", "outcome": "done" });
    let before = bodies(&f).len();
    let finished = f.left_before_it_committed(finish(
        State(f.core.clone()),
        Extension(caller(None)),
        PathId(created_task),
        Bytes::from(body.to_string()),
    ));
    let (finish_queued, finish_handed) = (bodies(&f).len() - before, f.handed_to().len());
    let states: Vec<String> = assignments(&f)
        .into_iter()
        .map(|(_, state, _)| state)
        .collect();
    assert_eq!(
        (
            (assigned, assign_queued > 0, assign_handed),
            (created, create_queued > 0, create_handed),
            (unassigned, unassign_queued > 0, unassign_handed),
            (finished, finish_queued > 0, finish_handed),
            granted(&f),
            states
        ),
        (
            (false, true, assign_queued),
            (false, true, create_queued),
            (false, true, unassign_queued),
            (false, true, finish_queued),
            2,
            vec!["ended".to_owned(), "ended".to_owned()]
        )
    );
}

#[test]
fn gives_out_a_task_made_with_a_brief_too_long_to_carry_cutting_it_short_in_the_mail() {
    let f = fixture();
    let task = made(&f, "c", &"x".repeat(TASK_BRIEF_MAX_CHARS));
    let status = assign_as(&f, None, &task, "a", f.to.as_str(), "worker").0;
    let mail = bodies(&f).pop().unwrap_or_default();
    let cut = crate::task_mail::brief_cut(&f.called(&task));
    assert_eq!(
        (
            status,
            granted(&f),
            mail.contains(&format!("xxx\n\n{cut}\n\n")),
            length(&mail) <= MAIL_LIMIT
        ),
        (200, 1, true, true)
    );
}

#[test]
fn answers_a_repeated_assignment_with_its_first_answer_and_mails_no_one_twice() {
    let f = fixture();
    let task = made(&f, "c", "b");
    let first = assign_as(&f, None, &task, "a", f.to.as_str(), "worker");
    let handed = f.handed_to().len();
    let again = assign_as(&f, None, &task, "a", f.to.as_str(), "worker");
    assert_eq!(
        (
            again,
            handed,
            f.handed_to().len(),
            granted(&f),
            bodies(&f).len()
        ),
        (first, 2, 0, 1, 2)
    );
    assert_eq!(
        [
            refused(&assign_as(&f, None, &task, "a", f.to.as_str(), "reviewer")),
            refused(&assign_as(&f, None, &task, "b", f.to.as_str(), "reviewer")),
        ],
        [
            (
                409,
                "idempotency key a was first used for a different request".to_owned()
            ),
            (409, format!("{} is already assigned to the task", f.to)),
        ]
    );
}

#[test]
fn carries_the_handoff_note_left_on_the_task_in_the_brief() {
    let f = fixture();
    let task = made(&f, "c", "b");
    let note = NewNote {
        caller: None,
        task: TaskId::parse(&task).unwrap(),
        key: "n".to_owned(),
        text: "half done".to_owned(),
        handoff: true,
    };
    f.runtime
        .block_on(crate::store::task_verbs::note_task(&acting(&f, None), note))
        .unwrap();
    let answer = assign_as(&f, None, &task, "a", f.to.as_str(), "worker");
    assert_eq!(answer.0, 200, "{}", answer.1);
    let brief = bodies(&f).pop().unwrap();
    assert!(
        brief.contains("\n\nA handoff note on this task from the human, at ")
            && brief.contains("\n\n> half done\n\nEnd of the handoff note."),
        "{brief}"
    );
}

/// What mail one unit past the limit is refused with.
fn too_long() -> String {
    Undelivered::within_limit(&"x".repeat(MAIL_LIMIT + 1))
        .unwrap_err()
        .to_string()
}

/// The status of an answer and the message it refused with, none where it didn't.
fn refusal_of(answer: &(u16, Value)) -> (u16, Option<String>) {
    (answer.0, answer.1["message"].as_str().map(str::to_owned))
}

#[test]
fn refuses_an_agent_off_the_task_where_the_human_assigns_it() {
    let f = fixture();
    let task = made(&f, "c", "b");
    let peer = f.peer.clone();
    let ask = |key: &str, by: Option<&AgentId>| {
        refusal_of(&assign_as(&f, by, &task, key, f.to.as_str(), "worker"))
    };
    assert_eq!(
        [ask("k1", Some(&peer)), ask("k2", None)],
        [
            (
                403,
                Some("only the task's lead or owner can assign it".to_owned())
            ),
            (200, None)
        ]
    );
}

/// Asks, as `caller`, for the task `body` names, as `POST /v1/tasks` does.
fn create_as(f: &Fixture, by: Option<&AgentId>, body: &Value) -> (u16, Value) {
    let (task, assign) = crate::tasks::asked(body.to_string().as_bytes()).unwrap();
    let task = NewTask {
        caller: by.cloned(),
        ..task
    };
    let by = caller(by.cloned());
    f.answer(create(&f.core, &by, task, assign))
}

/// A body asking for a task, granting `role` on it to `agent`.
fn assigning(key: &str, agent: &str, role: &str) -> Value {
    json!({
        "idempotencyKey": key,
        "title": "Fix the build",
        "brief": "It fails.",
        "assign": { "agentId": agent, "role": role },
    })
}

/// What `read` reads of the store, on the writer's connection.
fn sql<T: Send + 'static>(
    f: &Fixture,
    read: impl FnOnce(&rusqlite::Connection) -> rusqlite::Result<T> + Send + 'static,
) -> T {
    on_store(f, move |store| {
        store.write(|w| Ok::<_, bazhen_store::AppendError>(read(w.connection())?))
    })
    .unwrap()
}

/// Each task's id, owner and the assignment it was delegated from, oldest first.
fn tasks_made(f: &Fixture) -> Vec<(String, Option<String>, Option<String>)> {
    sql(f, |db| {
        db.prepare(
            "SELECT id, owner_agent_id, delegated_from FROM tasks ORDER BY created_event_id",
        )?
        .query_map((), |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect()
    })
}

#[test]
fn makes_a_task_and_grants_the_role_asked_on_it_in_one_write_keeping_the_agent_as_resolved() {
    let f = fixture();
    let to = f.to.clone();
    let name: String = sql(&f, move |db| {
        db.query_row(
            "SELECT name FROM agent_sessions WHERE id = ?",
            [to.as_str()],
            |row| row.get(0),
        )
    });
    let (status, made) = create_as(&f, None, &assigning("c", &name, "worker"));
    assert_eq!(status, 200, "{made}");
    let task = made["taskId"].as_str().unwrap();
    let detail = f.detail(task);
    let held = &detail.assignments[0];
    assert_eq!(
        (
            held.id.as_str(),
            &held.agent_id,
            held.role.as_str(),
            &held.parent_assignment_id,
            made["eventIds"].as_array().unwrap().len(),
        ),
        (
            made["assignmentId"].as_str().unwrap(),
            &f.to,
            "worker",
            &None,
            4
        )
    );
    let kept: String = sql(&f, |db| {
        db.query_row(
            "SELECT response FROM idempotency_keys WHERE key = 'layer:work:once:c'",
            (),
            |row| row.get(0),
        )
    });
    let kept: Value = serde_json::from_str(&kept).unwrap();
    assert_eq!(
        kept["request"].as_str().unwrap(),
        format!(
            r#"{{"caller":null,"title":"Fix the build","brief":"It fails.","assign":{{"agentId":"{}","role":"worker"}}}}"#,
            f.to
        )
    );
    let heads: Vec<String> = bodies(&f)
        .iter()
        .map(|body| body.lines().next().unwrap().to_owned())
        .collect();
    assert_eq!(
        (heads, f.handed_to().len()),
        (
            vec![
                format!("## Your role on task {}: Worker", f.called(task)),
                format!(
                    "You are assigned to task {} as its worker, by the human.",
                    f.called(task)
                ),
            ],
            2
        )
    );
}

#[test]
fn makes_no_task_when_the_role_it_asks_to_grant_cant_be_granted() {
    let f = fixture();
    let to = f.to.as_str().to_owned();
    let mut answers = vec![
        refused(&create_as(&f, None, &assigning("c1", &to, "auditor"))),
        refused(&create_as(&f, None, &assigning("c2", "nobody", "worker"))),
    ];
    f.set_state(&f.to.clone(), "closed");
    answers.push(refused(&create_as(
        &f,
        None,
        &assigning("c3", &to, "worker"),
    )));
    assert_eq!(
        answers,
        [
            (
                400,
                "no role is defined as auditor: bazhen roles lists them".to_owned()
            ),
            (404, "no agent nobody by that name".to_owned()),
            (404, format!("no agent {to} that can take a task")),
        ]
    );
    assert_eq!(
        (
            tasks_made(&f),
            granted(&f),
            bodies(&f).len(),
            f.handed_to().len()
        ),
        (vec![], 0, 0, 0)
    );
}

#[test]
fn grants_an_agents_subtask_under_the_assignment_it_delegates_from_and_its_own_under_none() {
    let f = fixture();
    let parent = made(&f, "p", "b");
    let lead = assign_as(&f, None, &parent, "a", f.peer.as_str(), "lead");
    assert_eq!(lead.0, 200, "{}", lead.1);
    let lead = lead.1["assignmentId"].as_str().unwrap().to_owned();
    f.handed_to();
    let mut sub = assigning("s", f.to.as_str(), "worker");
    sub["parentTaskId"] = json!(parent);
    let (status, delegated) = create_as(&f, Some(&f.peer), &sub);
    assert_eq!(status, 200, "{delegated}");
    let own = json!({ "idempotencyKey": "o", "title": "T", "brief": "b" });
    let (_, own) = create_as(&f, Some(&f.peer), &own);
    let mut under_own = json!({ "idempotencyKey": "u", "title": "T", "brief": "b" });
    under_own["parentTaskId"] = own["taskId"].clone();
    let (status, under_own) = create_as(&f, Some(&f.peer), &under_own);
    assert_eq!(status, 200, "{under_own}");
    let id = |made: &Value| made["taskId"].as_str().unwrap().to_owned();
    let peer = Some(f.peer.as_str().to_owned());
    assert_eq!(
        tasks_made(&f),
        [
            (parent.clone(), None, None),
            (id(&delegated), peer.clone(), Some(lead.clone())),
            (id(&own), peer.clone(), None),
            (id(&under_own), peer, None),
        ]
    );
    let detail = f.detail(&id(&delegated));
    assert_eq!(
        detail.assignments[0]
            .parent_assignment_id
            .as_ref()
            .map(|a| a.as_str().to_owned()),
        Some(lead)
    );
}

#[test]
fn refuses_an_agents_subtask_assigning_a_role_its_role_on_the_parent_doesnt_grant() {
    let f = fixture();
    f.role_file(
        "manager",
        "---\ntitle: Manager\ngrants: [worker]\n---\nManage it.\n",
    );
    let parent = made(&f, "p", "b");
    let manager = assign_as(&f, None, &parent, "a", f.peer.as_str(), "manager");
    assert_eq!(manager.0, 200, "{}", manager.1);
    f.handed_to();
    let mut sub = assigning("s", f.to.as_str(), "reviewer");
    sub["parentTaskId"] = json!(parent);
    assert_eq!(
        (
            refused(&create_as(&f, Some(&f.peer), &sub)),
            tasks_made(&f).len()
        ),
        (
            (
                403,
                format!("agent {} can't make an agent reviewer", f.peer)
            ),
            1
        )
    );
}

#[test]
fn refuses_an_agents_subtask_under_a_task_it_neither_owns_nor_grants_on_making_nothing() {
    let f = fixture();
    let parent = made(&f, "p", "b");
    let worker = assign_as(&f, None, &parent, "a", f.peer.as_str(), "worker");
    assert_eq!(worker.0, 200, "{}", worker.1);
    let mut sub = json!({ "idempotencyKey": "s", "title": "T", "brief": "b" });
    sub["parentTaskId"] = json!(parent);
    assert_eq!(
        (
            refused(&create_as(&f, Some(&f.peer), &sub)),
            tasks_made(&f).len()
        ),
        (
            (
                403,
                "only the task's lead or owner can assign it".to_owned()
            ),
            1
        )
    );
}

/// Asks, as `caller`, that `assignment` be taken off `task`.
pub(super) fn unassign_as(
    f: &Fixture,
    by: Option<&AgentId>,
    task: &str,
    key: &str,
    assignment: &str,
) -> (u16, Value) {
    let body = json!({ "idempotencyKey": key, "assignmentId": assignment });
    let response = f.runtime.block_on(unassign(
        State(f.core.clone()),
        Extension(caller(by.cloned())),
        PathId(task.to_owned()),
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

/// The id of the assignment an answer granted.
fn granted_id(answer: &(u16, Value)) -> String {
    assert_eq!(answer.0, 200, "{}", answer.1);
    answer.1["assignmentId"].as_str().unwrap().to_owned()
}

/// Each assignment's id, state and end reason, oldest first.
fn assignments(f: &Fixture) -> Vec<(String, String, Option<String>)> {
    sql(f, |db| {
        db.prepare("SELECT id, state, end_reason FROM assignments ORDER BY created_event_id")?
            .query_map((), |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
            .collect()
    })
}

/// How many events there are.
fn events(f: &Fixture) -> i64 {
    sql(f, |db| {
        db.query_row("SELECT count(*) FROM events", (), |row| row.get(0))
    })
}

/// Each open item's agent, kind, summary and task.
fn items(f: &Fixture) -> Vec<(String, String, String, Option<String>)> {
    sql(f, |db| {
        db.prepare(
            "SELECT a.agent_session_id, a.kind, a.summary, coalesce(a.task_id, e.task_id)
             FROM attention_items a LEFT JOIN escalations e ON e.attention_id = a.id
             WHERE a.state = 'open' ORDER BY a.created_event_id",
        )?
        .query_map((), |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .collect()
    })
}

/// A task as mail names it.
fn named(f: &Fixture, task: &str) -> bazhen_protocol::tasks::Task {
    let task = TaskId::parse(task).unwrap();
    f.runtime
        .block_on(f.core.read(move |g| Ok(TaskReads(g).task(&task))))
        .unwrap()
        .unwrap()
        .unwrap()
        .unwrap()
}

/// A body asking for a subtask of `parent`.
fn under(key: &str, parent: &str) -> Value {
    json!({ "idempotencyKey": key, "title": "Part of it", "brief": "b", "parentTaskId": parent })
}

#[test]
fn unassigns_an_agent_ending_what_was_granted_under_it_and_mails_each_agent_it_ends() {
    let f = fixture();
    let task = made(&f, "c", "b");
    let lead = granted_id(&assign_as(&f, None, &task, "a", f.peer.as_str(), "lead"));
    let worker = granted_id(&assign_as(
        &f,
        Some(&f.peer),
        &task,
        "w",
        f.to.as_str(),
        "worker",
    ));
    let before = bodies(&f).len();
    let answer = unassign_as(&f, None, &task, "u", &lead);
    assert_eq!(answer.0, 200, "{}", answer.1);
    let ended = |id: &str, why: &str| (id.to_owned(), "ended".to_owned(), Some(why.to_owned()));
    let named = named(&f, &task);
    assert_eq!(
        (
            assignments(&f),
            bodies(&f)[before..].to_vec(),
            answer.1["eventIds"].as_array().unwrap().len()
        ),
        (
            vec![ended(&lead, "unassigned"), ended(&worker, "parent_ended")],
            vec![
                crate::task_mail::unassigned_mail(&named, None),
                line_ended_mail(&named)
            ],
            3
        )
    );
}

#[test]
fn names_the_agent_that_unassigns_and_mails_no_caller_it_takes_off() {
    let f = fixture();
    let task = made(&f, "c", "b");
    granted_id(&assign_as(&f, None, &task, "a", f.peer.as_str(), "lead"));
    let worker = granted_id(&assign_as(
        &f,
        Some(&f.peer),
        &task,
        "w",
        f.to.as_str(),
        "worker",
    ));
    let (_, own) = create_as(
        &f,
        Some(&f.peer),
        &json!({ "idempotencyKey": "o", "title": "T", "brief": "b" }),
    );
    let own = own["taskId"].as_str().unwrap().to_owned();
    let itself = granted_id(&assign_as(
        &f,
        Some(&f.peer),
        &own,
        "s",
        f.peer.as_str(),
        "worker",
    ));
    let before = bodies(&f).len();
    let by_lead = unassign_as(&f, Some(&f.peer), &task, "u1", &worker);
    let by_itself = unassign_as(&f, Some(&f.peer), &own, "u2", &itself);
    let name: String = {
        let peer = f.peer.clone();
        sql(&f, move |db| {
            db.query_row(
                "SELECT name FROM agent_sessions WHERE id = ?",
                [peer.as_str()],
                |row| row.get(0),
            )
        })
    };
    let from = Agent {
        id: &f.peer,
        name: &name,
    };
    assert_eq!(
        (by_lead.0, by_itself.0, bodies(&f)[before..].to_vec()),
        (
            200,
            200,
            vec![crate::task_mail::unassigned_mail(
                &named(&f, &task),
                Some(from)
            )]
        )
    );
}

#[test]
fn refuses_to_unassign_one_not_active_or_for_an_agent_it_wasnt_granted_under_recording_nothing() {
    let f = fixture();
    let task = made(&f, "c", "b");
    let theirs = granted_id(&assign_as(&f, None, &task, "a1", f.to.as_str(), "worker"));
    granted_id(&assign_as(&f, None, &task, "a2", f.peer.as_str(), "worker"));
    assert_eq!(unassign_as(&f, None, &task, "u1", &theirs).0, 200);
    let before = events(&f);
    let other = made(&f, "c2", "b");
    let held = granted_id(&assign_as(&f, None, &other, "a3", f.to.as_str(), "worker"));
    let before_refusals = events(&f);
    assert_eq!(
        [
            refused(&unassign_as(&f, None, &task, "u2", &theirs)),
            refused(&unassign_as(&f, Some(&f.peer), &other, "u3", &held)),
        ],
        [
            (409, format!("{theirs} is not active")),
            (
                403,
                "only an agent it was granted under, the owner or the human can unassign it"
                    .to_owned()
            ),
        ]
    );
    assert!(before_refusals > before);
    assert_eq!(events(&f), before_refusals);
}

#[test]
fn answers_a_replayed_unassign_as_it_first_did_and_refuses_its_key_for_another() {
    let f = fixture();
    let task = made(&f, "c", "b");
    let one = granted_id(&assign_as(&f, None, &task, "a1", f.to.as_str(), "worker"));
    let two = granted_id(&assign_as(&f, None, &task, "a2", f.peer.as_str(), "worker"));
    let first = unassign_as(&f, None, &task, "u", &one);
    assert_eq!(first.0, 200, "{}", first.1);
    assert_eq!(
        [
            unassign_as(&f, None, &task, "u", &one),
            (
                refused(&unassign_as(&f, None, &task, "u", &two)).0,
                Value::Null
            ),
        ],
        [first.clone(), (409, Value::Null)]
    );
}

#[test]
fn unassigns_an_agent_gone_by_then_leaving_it_untold() {
    let f = fixture();
    let task = made(&f, "c", "b");
    let held = granted_id(&assign_as(&f, None, &task, "a", f.to.as_str(), "worker"));
    f.set_state(&f.to.clone(), "closed");
    let before = bodies(&f).len();
    let answer = unassign_as(&f, None, &task, "u", &held);
    assert_eq!((answer.0, bodies(&f).len()), (200, before), "{}", answer.1);
}

#[test]
fn moves_a_subtask_its_delegation_left_to_the_human_and_escalates_the_agent_it_was_delegated_by() {
    let f = fixture();
    let task = made(&f, "c", "b");
    let lead = granted_id(&assign_as(&f, None, &task, "a", f.peer.as_str(), "lead"));
    let (_, sub) = create_as(&f, Some(&f.peer), &under("s", &task));
    let sub = sub["taskId"].as_str().unwrap().to_owned();
    let answer = unassign_as(&f, None, &task, "u", &lead);
    assert_eq!(answer.0, 200, "{}", answer.1);
    let named = named(&f, &sub);
    assert_eq!(
        (tasks_made(&f)[1].clone(), items(&f)),
        (
            (sub.clone(), None, None),
            vec![(
                f.peer.as_str().to_owned(),
                "escalation".to_owned(),
                crate::task_mail::fell_to_the_human(&named, &f.peer),
                Some(sub)
            )]
        )
    );
}

#[test]
fn lifts_a_chain_of_subtasks_to_the_live_owner_above_with_its_delegation_and_mails_it() {
    let f = fixture();
    let top = made(&f, "c", "b");
    let above = granted_id(&assign_as(&f, None, &top, "a1", f.peer.as_str(), "lead"));
    let (_, part) = create_as(&f, Some(&f.peer), &under("p", &top));
    let part = part["taskId"].as_str().unwrap().to_owned();
    let lead = granted_id(&assign_as(
        &f,
        Some(&f.peer),
        &part,
        "a2",
        f.to.as_str(),
        "lead",
    ));
    let (_, sub) = create_as(&f, Some(&f.to), &under("s", &part));
    let sub = sub["taskId"].as_str().unwrap().to_owned();
    let (_, deeper) = create_as(&f, Some(&f.to), &under("d", &sub));
    let deeper = deeper["taskId"].as_str().unwrap().to_owned();
    let before = bodies(&f).len();
    let answer = unassign_as(&f, Some(&f.peer), &part, "u", &lead);
    assert_eq!(answer.0, 200, "{}", answer.1);
    let peer = Some(f.peer.as_str().to_owned());
    let mail = bodies(&f)[before..].to_vec();
    assert_eq!(
        (tasks_made(&f)[2..].to_vec(), mail[1..].to_vec()),
        (
            vec![
                (sub.clone(), peer.clone(), Some(above.clone())),
                (deeper.clone(), peer, Some(above)),
            ],
            vec![
                crate::task_mail::owned_mail(&named(&f, &sub)),
                crate::task_mail::owned_mail(&named(&f, &deeper)),
            ]
        )
    );
}

#[test]
fn mails_an_owner_each_time_a_start_lifts_a_subtask_to_it_however_often_it_was_told_before() {
    let f = fixture();
    let top = made(&f, "c", "b");
    granted_id(&assign_as(&f, None, &top, "a1", f.peer.as_str(), "lead"));
    let (_, part) = create_as(&f, Some(&f.peer), &under("p", &top));
    let part = part["taskId"].as_str().unwrap().to_owned();
    let lead = granted_id(&assign_as(
        &f,
        Some(&f.peer),
        &part,
        "a2",
        f.to.as_str(),
        "lead",
    ));
    let (_, sub) = create_as(&f, Some(&f.to), &under("s", &part));
    let sub = sub["taskId"].as_str().unwrap().to_owned();
    let before = bodies(&f).len();
    // The lead's delegation ended as a daemon that didn't lift in the same write would leave it,
    // then the subtask left with `to` under it again, as a store a daemon restored would hold it.
    for _ in 0..2 {
        let (to, sub, lead) = (f.to.as_str().to_owned(), sub.clone(), lead.clone());
        sql(&f, move |db| {
            db.execute(
                "UPDATE tasks SET owner_agent_id = ?, delegated_from = ? WHERE id = ?",
                (&to, &lead, &sub),
            )?;
            db.execute(
                "UPDATE assignments SET state = 'ended', end_reason = 'unassigned' WHERE id = ?",
                [&lead],
            )
        });
        f.started();
    }
    let owned = crate::task_mail::owned_mail(&named(&f, &sub));
    assert_eq!(bodies(&f)[before..].to_vec(), vec![owned.clone(), owned]);
}

#[test]
fn lifts_what_a_store_left_stranded_at_start_and_nothing_a_second_time() {
    let f = fixture();
    let task = made(&f, "c", "b");
    let lead = granted_id(&assign_as(&f, None, &task, "a", f.peer.as_str(), "lead"));
    let (_, sub) = create_as(&f, Some(&f.peer), &under("s", &task));
    let sub = sub["taskId"].as_str().unwrap().to_owned();
    // Ended as a daemon that didn't lift in the same write would have left it.
    sql(&f, move |db| {
        db.execute(
            "UPDATE assignments SET state = 'ended', end_reason = 'unassigned' WHERE id = ?",
            [lead],
        )
    });
    let changes = |f: &Fixture| -> i64 {
        sql(f, |db| {
            db.query_row(
                "SELECT count(*) FROM events WHERE type = 'task.owner_changed'",
                (),
                |row| row.get(0),
            )
        })
    };
    f.started();
    let once = (tasks_made(&f)[1].clone(), changes(&f), items(&f).len());
    f.started();
    assert_eq!(
        (once, changes(&f), items(&f).len()),
        (((sub, None, None), 1, 1), 1, 1)
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn closing_an_agent_ends_its_assignments_and_every_one_granted_under_them_however_deep() {
    bazhen_test_signal::require_sandbox().unwrap();
    let f = fixture();
    let task = made(&f, "c", "b");
    let [a1, a2, a3, a4] = [1, 2, 3, 4].map(|n| format!("asgn_0190a7b2c3d47e8f9a0b1c2d3e4f5a6{n}"));
    // The peer leads; `to` works under it, and again under that; and `to` works on its own.
    let rows = [
        (a1.clone(), f.peer.as_str().to_owned(), "lead", None),
        (
            a2.clone(),
            f.to.as_str().to_owned(),
            "worker",
            Some(a1.clone()),
        ),
        (
            a3.clone(),
            f.to.as_str().to_owned(),
            "worker",
            Some(a2.clone()),
        ),
        (a4.clone(), f.to.as_str().to_owned(), "worker", None),
    ];
    sql(&f, move |db| {
        for (id, agent, role, parent) in rows {
            db.execute(
                "INSERT INTO assignments (id, task_id, agent_session_id, role,
                   parent_assignment_id, state, created_event_id, updated_event_id)
                 VALUES (?, ?, ?, ?, ?, 'active', 1, 1)",
                (id, &task, agent, role, parent),
            )?;
        }
        Ok(())
    });
    let closed = f.try_close(&f.peer).unwrap();
    let ended = |id: &str, why: &str| (id.to_owned(), "ended".to_owned(), Some(why.to_owned()));
    let deepest = a3.clone();
    // The deepest was ended by the close's own event, which the close answers.
    let (updated, closing): (i64, i64) = sql(&f, move |db| {
        db.query_row(
            "SELECT a.updated_event_id, e.id FROM assignments a, events e
             WHERE a.id = ? AND e.type = 'agent.closed'",
            [deepest],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
    });
    assert_eq!(
        (
            assignments(&f),
            updated,
            closed.contains(&u64::try_from(closing).unwrap())
        ),
        (
            vec![
                ended(&a1, "agent_closed"),
                ended(&a2, "parent_ended"),
                ended(&a3, "parent_ended"),
                (a4, "active".to_owned(), None),
            ],
            closing,
            true
        )
    );
}

#[test]
fn ends_at_start_what_an_ended_agent_still_holds_and_nothing_again_on_the_next() {
    let f = fixture();
    let task = made(&f, "c", "b");
    let held = granted_id(&assign_as(&f, None, &task, "a", f.peer.as_str(), "worker"));
    let kept = granted_id(&assign_as(&f, None, &task, "a2", f.to.as_str(), "worker"));
    // The peer's close was recorded, and the hook that would have ended its work wasn't.
    let peer = f.peer.as_str().to_owned();
    sql(&f, move |db| {
        db.execute(
            "UPDATE agent_sessions SET state = 'closed' WHERE id = ?",
            [peer],
        )
    });
    let events = |f: &Fixture| -> i64 {
        sql(f, |db| {
            db.query_row("SELECT count(*) FROM events", (), |row| row.get(0))
        })
    };
    let ended = |f: &Fixture, id: &str| {
        assignments(f)
            .into_iter()
            .find(|row| row.0 == id)
            .map(|row| (row.1, row.2))
    };
    f.started();
    let once = (ended(&f, &held), ended(&f, &kept), events(&f));
    f.started();
    assert_eq!(
        (once.0, once.1, events(&f)),
        (
            Some(("ended".to_owned(), Some("agent_closed".to_owned()))),
            Some(("active".to_owned(), None)),
            once.2
        )
    );
}

#[test]
fn tells_at_start_each_agent_whose_line_an_ended_agent_s_work_ends_though_its_newest_event_was_told_of()
 {
    let f = fixture();
    let lead = f.launched_in("lead", "lead");
    let task = made(&f, "c", "b");
    granted_id(&assign_as(&f, None, &task, "a", lead.as_str(), "lead"));
    granted_id(&assign_as(
        &f,
        Some(&lead),
        &task,
        "g",
        f.to.as_str(),
        "worker",
    ));
    // The lead's close was recorded, and the hook that would have ended its work wasn't.
    let closed = lead.as_str().to_owned();
    sql(&f, move |db| {
        db.execute(
            "UPDATE agent_sessions SET state = 'closed' WHERE id = ?",
            [closed],
        )
    });
    // An earlier write told the worker of what is the newest event by the time the daemon starts
    // again: one queued mail, under the key a tell about that event gives it first.
    let newest = crate::testing::latest_event(&f) + 1;
    let to = f.to.clone();
    let earlier = format!("tell:{newest}:0:{to}");
    f.runtime
        .block_on(crate::testing::system(&f).write(move |tx| {
            tx.deliver(&to, &earlier, "Something else happened.")
                .map(drop)
                .map_err(|refused| AppendError::Refused {
                    event: "mailbox.queued",
                    reason: format!("{refused:?}"),
                })
        }))
        .unwrap()
        .unwrap();
    let told_before = bodies(&f).len();
    let started = f
        .runtime
        .block_on(crate::testing::system(&f).write(crate::task_lift::at_start))
        .unwrap()
        .map_err(|err| err.to_string());
    let told: Vec<String> = bodies(&f).split_off(told_before);
    assert_eq!(
        (
            started,
            crate::testing::latest_event(&f) > newest,
            told.len()
        ),
        (Ok(()), true, 1),
        "{told:?}"
    );
}

#[test]
fn refuses_an_agent_that_cant_unassign_where_the_human_can() {
    let f = fixture();
    let task = made(&f, "c", "b");
    let held = granted_id(&assign_as(&f, None, &task, "a", f.to.as_str(), "worker"));
    granted_id(&assign_as(&f, None, &task, "a2", f.peer.as_str(), "worker"));
    let peer = f.peer.clone();
    let ask = |key: &str, by: Option<&AgentId>| refusal_of(&unassign_as(&f, by, &task, key, &held));
    assert_eq!(
        [ask("k1", Some(&peer)), ask("k2", None)],
        [
            (
                403,
                Some(
                    "only an agent it was granted under, the owner or the human can unassign it"
                        .to_owned()
                )
            ),
            (200, None)
        ]
    );
}

#[test]
fn refuses_to_unassign_on_no_task_or_a_path_that_names_none() {
    let f = fixture();
    let asgn = "asgn_01900000000070008000000000000009";
    let unknown = "task_0190a1b2c3d47abc8def0123456789ff";
    assert_eq!(
        [
            refused(&unassign_as(&f, None, unknown, "u1", asgn)),
            refused(&unassign_as(&f, None, "nonsense", "u2", asgn)),
        ],
        [
            (404, format!("no task {unknown}")),
            (404, "no task nonsense".to_owned())
        ]
    );
}

/// Asks, as `caller`, that `task` be finished as `body` says.
fn finish_as(f: &Fixture, by: Option<&AgentId>, task: &str, body: &Value) -> (u16, Value) {
    let response = f.runtime.block_on(finish(
        State(f.core.clone()),
        Extension(caller(by.cloned())),
        PathId(task.to_owned()),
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

/// A finish's body.
fn finishing(key: &str, outcome: &str, note: Option<&str>, cascade: bool) -> Value {
    let mut body = json!({ "idempotencyKey": key, "outcome": outcome, "cascade": cascade });
    if let Some(note) = note {
        body["note"] = json!(note);
    }
    body
}

/// An agent as mail names it, by the name the store has for it.
fn agent_named(f: &Fixture, agent: &AgentId) -> String {
    let agent = agent.clone();
    sql(f, move |db| {
        db.query_row(
            "SELECT name FROM agent_sessions WHERE id = ?",
            [agent.as_str()],
            |row| row.get(0),
        )
    })
}

/// Each task's state and note, oldest first.
fn finished(f: &Fixture) -> Vec<(String, Option<String>)> {
    sql(f, |db| {
        db.prepare("SELECT state, note FROM tasks ORDER BY created_event_id")?
            .query_map((), |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect()
    })
}

const UNDER_WORKER: &str = "task_0190a1b2c3d47abc8def0123456789e1";
const UNDER_WORKER_ASGN: &str = "asgn_0190a1b2c3d47abc8def0123456789e2";

/// A subtask of `task` delegated by `worker` from its assignment `from`, with `agent` granted on
/// it under that assignment: what a worker holds no role to make, and a role book edited since
/// can leave.
fn under_a_worker(f: &Fixture, task: &str, worker: &AgentId, from: &str, agent: &AgentId) {
    let sql_text = format!(
        "INSERT INTO tasks (id, title, brief, state, owner_agent_id, parent_task_id,
           delegated_from, created_by, created_event_id, updated_event_id)
           SELECT '{UNDER_WORKER}', 'Part of it', 'b', 'open', '{worker}', '{task}', '{from}',
             '{worker}', max(id), max(id) FROM events;
         INSERT INTO assignments (id, task_id, agent_session_id, role, parent_assignment_id,
           state, created_event_id, updated_event_id)
           SELECT '{UNDER_WORKER_ASGN}', '{UNDER_WORKER}', '{agent}', 'worker', '{from}',
             'active', max(id), max(id) FROM events;"
    );
    sql(f, move |db| db.execute_batch(&sql_text));
}

#[test]
fn finishes_a_task_ending_every_assignment_telling_who_gave_it_out_and_who_was_on_it_apart() {
    let f = fixture();
    let task = made(&f, "c", "b");
    let lead = granted_id(&assign_as(&f, None, &task, "a", f.peer.as_str(), "lead"));
    let worker = granted_id(&assign_as(
        &f,
        Some(&f.peer),
        &task,
        "w",
        f.to.as_str(),
        "worker",
    ));
    let before = bodies(&f).len();
    let answer = finish_as(
        &f,
        None,
        &task,
        &finishing("f", "cancelled", Some("moot"), false),
    );
    assert_eq!(answer.0, 200, "{}", answer.1);
    let named = named(&f, &task);
    let ended = |id: &str| {
        (
            id.to_owned(),
            "ended".to_owned(),
            Some("task_finished".to_owned()),
        )
    };
    assert_eq!(
        (
            finished(&f),
            assignments(&f),
            bodies(&f)[before..].to_vec(),
            answer.1["eventIds"].as_array().unwrap().len(),
            items(&f)
        ),
        (
            vec![("cancelled".to_owned(), Some("moot".to_owned()))],
            vec![ended(&lead), ended(&worker)],
            vec![
                finished_mail(&named, TaskOutcome::Cancelled, None, Some("moot")),
                cancelled_mail(&named, None)
            ],
            3,
            Vec::new()
        )
    );
}

#[test]
fn tells_only_the_owner_of_a_done_task_how_to_open_it_again() {
    let f = fixture();
    let (_, task) = create_as(
        &f,
        Some(&f.peer),
        &json!({ "idempotencyKey": "o", "title": "Fix the build", "brief": "b" }),
    );
    let task = task["taskId"].as_str().unwrap().to_owned();
    granted_id(&assign_as(
        &f,
        Some(&f.peer),
        &task,
        "w",
        f.to.as_str(),
        "worker",
    ));
    let before = bodies(&f).len();
    let answer = finish_as(&f, None, &task, &finishing("f", "done", None, false));
    let named = named(&f, &task);
    assert_eq!(
        (answer.0, bodies(&f)[before..].to_vec()),
        (
            200,
            vec![
                owner_told(&named, TaskOutcome::Done, None, None),
                finished_mail(&named, TaskOutcome::Done, None, None),
            ]
        )
    );
}

#[test]
fn completes_a_workers_part_telling_its_giver_and_those_under_it_and_lifting_what_it_strands() {
    let f = fixture();
    let other = f.launched_in("launch-1", "worker");
    let (_, task) = create_as(
        &f,
        Some(&f.peer),
        &json!({ "idempotencyKey": "o", "title": "Fix the build", "brief": "b" }),
    );
    let task = task["taskId"].as_str().unwrap().to_owned();
    let worker = granted_id(&assign_as(
        &f,
        Some(&f.peer),
        &task,
        "w",
        f.to.as_str(),
        "worker",
    ));
    under_a_worker(&f, &task, &f.to, &worker, &f.peer);
    let still = granted_id(&assign_as(
        &f,
        Some(&f.peer),
        &task,
        "o2",
        other.as_str(),
        "worker",
    ));
    let before = bodies(&f).len();
    let answer = finish_as(
        &f,
        Some(&f.to),
        &task,
        &finishing("f", "done", Some("tests pass"), false),
    );
    assert_eq!(answer.0, 200, "{}", answer.1);
    let name = agent_named(&f, &f.to);
    let by = Agent {
        id: &f.to,
        name: &name,
    };
    let sub = named(&f, UNDER_WORKER);
    let ended = |id: &str, why: &str| (id.to_owned(), "ended".to_owned(), Some(why.to_owned()));
    assert_eq!(
        (
            finished(&f)[0].0.clone(),
            assignments(&f),
            tasks_made(&f)[1].clone(),
            bodies(&f)[before..].to_vec(),
            items(&f)
        ),
        (
            "open".to_owned(),
            vec![
                ended(&worker, "completed"),
                ended(UNDER_WORKER_ASGN, "parent_ended"),
                (still, "active".to_owned(), None),
            ],
            (
                UNDER_WORKER.to_owned(),
                Some(f.peer.as_str().to_owned()),
                None
            ),
            vec![
                completed_mail(&named(&f, &task), by, Some("tests pass")),
                line_ended_mail(&sub),
                crate::task_mail::owned_mail(&sub),
            ],
            Vec::new()
        )
    );
}

/// A task of the human's, or of `owner`, with a worker on it.
fn given_to(f: &Fixture, owner: Option<&AgentId>, worker: &AgentId) -> String {
    let (_, made) = create_as(
        f,
        owner,
        &json!({ "idempotencyKey": "o", "title": "Fix the build", "brief": "b" }),
    );
    let task = made["taskId"].as_str().unwrap().to_owned();
    granted_id(&assign_as(f, owner, &task, "w", worker.as_str(), "worker"));
    task
}

/// Each note on `task`: its author, the role they wrote it in and its text.
fn notes_on(f: &Fixture, task: &str) -> Vec<(Option<AgentId>, Option<String>, String)> {
    f.detail(task)
        .notes
        .into_iter()
        .map(|note| {
            (
                note.agent_id,
                note.role.map(|role| role.as_str().to_owned()),
                note.text,
            )
        })
        .collect()
}

#[test]
fn ends_the_task_with_its_note_when_its_only_worker_is_done_and_opens_no_item() {
    let f = fixture();
    let task = given_to(&f, None, &f.to);
    let before = bodies(&f).len();
    let answer = finish_as(
        &f,
        Some(&f.to),
        &task,
        &finishing("f", "done", Some("tests pass"), false),
    );
    let why: Vec<Option<String>> = assignments(&f).into_iter().map(|a| a.2).collect();
    assert_eq!(
        (
            answer.0,
            finished(&f),
            why,
            bodies(&f).len() - before,
            items(&f)
        ),
        (
            200,
            vec![("done".to_owned(), Some("tests pass".to_owned()))],
            vec![Some("task_finished".to_owned())],
            0,
            Vec::new()
        )
    );
}

#[test]
fn tells_the_agent_that_gave_the_task_that_its_only_worker_finished_it_and_how_to_open_it_again() {
    let f = fixture();
    let task = given_to(&f, Some(&f.peer), &f.to);
    let before = bodies(&f).len();
    let answer = finish_as(
        &f,
        Some(&f.to),
        &task,
        &finishing("f", "done", Some("tests pass"), false),
    );
    let name = agent_named(&f, &f.to);
    let by = Agent {
        id: &f.to,
        name: &name,
    };
    assert_eq!(
        (answer.0, bodies(&f)[before..].to_vec()),
        (
            200,
            vec![owner_told(
                &named(&f, &task),
                TaskOutcome::Done,
                Some(by),
                Some("tests pass")
            )]
        )
    );
}

#[test]
fn refuses_the_only_worker_s_done_over_open_subtasks_even_to_cancel_them_recording_nothing() {
    let f = fixture();
    let task = given_to(&f, None, &f.to);
    let own = assignments(&f)[0].0.clone();
    under_a_worker(&f, &task, &f.to, &own, &f.peer);
    let before = events(&f);
    let done = |key: &str, cascade| {
        refused(&finish_as(
            &f,
            Some(&f.to),
            &task,
            &finishing(key, "done", None, cascade),
        ))
    };
    let said = (
        409,
        format!(
            "the task has open subtasks ({UNDER_WORKER}): wait until they are finished, or ask \
             whoever owns them to finish or cancel them"
        ),
    );
    assert_eq!(
        ([done("f1", false), done("f2", true)], events(&f)),
        ([said.clone(), said], before)
    );
}

#[test]
fn tells_an_agent_given_its_part_under_the_last_worker_that_the_task_is_done() {
    let f = fixture();
    let task = given_to(&f, None, &f.to);
    let own = assignments(&f)[0].0.clone();
    let under = format!(
        "INSERT INTO assignments (id, task_id, agent_session_id, role, parent_assignment_id,
           state, created_event_id, updated_event_id)
           SELECT '{UNDER_WORKER_ASGN}', '{task}', '{}', 'worker', '{own}', 'active', max(id),
             max(id) FROM events;",
        f.peer
    );
    sql(&f, move |db| db.execute_batch(&under));
    let before = bodies(&f).len();
    let answer = finish_as(&f, Some(&f.to), &task, &finishing("f", "done", None, false));
    let name = agent_named(&f, &f.to);
    let by = Agent {
        id: &f.to,
        name: &name,
    };
    assert_eq!(
        (answer.0, finished(&f), bodies(&f)[before..].to_vec()),
        (
            200,
            vec![("done".to_owned(), None)],
            vec![finished_mail(
                &named(&f, &task),
                TaskOutcome::Done,
                Some(by),
                None
            )]
        )
    );
}

#[test]
fn ends_the_task_of_a_giver_gone_or_unreachable_mailing_no_one() {
    let ended = |giver: &'static str| {
        let f = fixture();
        let task = given_to(&f, Some(&f.peer), &f.to);
        let peer = f.peer.as_str().to_owned();
        sql(&f, move |db| db.execute(giver, [&peer]));
        let before = bodies(&f).len();
        let answer = finish_as(&f, Some(&f.to), &task, &finishing("f", "done", None, false));
        (
            answer.0,
            finished(&f)[0].0.clone(),
            bodies(&f)[before..].to_vec(),
            items(&f),
        )
    };
    let told_no_one = (200, "done".to_owned(), Vec::new(), Vec::new());
    assert_eq!(
        [
            ended("UPDATE agent_sessions SET state = 'closed' WHERE id = ?"),
            ended("UPDATE agent_sessions SET harness = 'gone' WHERE id = ?"),
        ],
        [told_no_one.clone(), told_no_one]
    );
}

#[test]
fn keeps_the_note_of_each_part_done_on_the_task_and_ends_it_with_the_last_one_s() {
    let f = fixture();
    let task = given_to(&f, None, &f.to);
    granted_id(&assign_as(
        &f,
        None,
        &task,
        "r",
        f.peer.as_str(),
        "reviewer",
    ));
    let part = finish_as(
        &f,
        Some(&f.to),
        &task,
        &finishing("f1", "done", Some(" Pinned. "), false),
    );
    let after_part = (finished(&f), items(&f));
    let last = finish_as(
        &f,
        Some(&f.peer),
        &task,
        &finishing("f2", "done", Some("Reads well."), false),
    );
    assert_eq!(
        (
            part.0,
            after_part,
            last.0,
            finished(&f),
            notes_on(&f, &task),
            items(&f)
        ),
        (
            200,
            (vec![("open".to_owned(), None)], Vec::new()),
            200,
            vec![("done".to_owned(), Some("Reads well.".to_owned()))],
            vec![(
                Some(f.to.clone()),
                Some("worker".to_owned()),
                "Pinned.".to_owned()
            )],
            Vec::new()
        )
    );
}

#[test]
fn takes_a_note_as_long_as_a_finish_s_for_the_whole_task_and_a_task_note_s_for_a_part() {
    let f = fixture();
    let task = given_to(&f, None, &f.to);
    granted_id(&assign_as(
        &f,
        None,
        &task,
        "r",
        f.peer.as_str(),
        "reviewer",
    ));
    let before = events(&f);
    let long = "é".repeat(2001);
    let done = |by: &AgentId, key: &str, note: &str| {
        refusal_of(&finish_as(
            &f,
            Some(by),
            &task,
            &finishing(key, "done", Some(note), false),
        ))
    };
    let refused = done(&f.to, "f1", &long);
    let recorded = events(&f) - before;
    assert_eq!(
        [
            refused,
            done(&f.to, "f2", &"é".repeat(2000)),
            done(&f.peer, "f3", &long),
        ],
        [
            (
                400,
                Some(
                    "the note is 4002 bytes, and may be 4000 at most while others are still on \
                     the task: shorten it and finish again. Nothing was recorded"
                        .to_owned()
                )
            ),
            (200, None),
            (200, None)
        ]
    );
    assert_eq!(recorded, 0);
}

#[test]
fn refuses_a_finish_whose_mail_would_run_past_the_limit_though_no_one_is_to_be_told() {
    let f = fixture();
    let lonely = made(&f, "c", "b");
    let lines = vec!["a"; 10_000].join("\n");
    let mail = length(&finished_mail(
        &named(&f, &lonely),
        TaskOutcome::Done,
        None,
        Some(&lines),
    ));
    let before = events(&f);
    assert_eq!(
        (
            refused(&finish_as(
                &f,
                None,
                &lonely,
                &finishing("f1", "done", Some(&lines), false)
            )),
            events(&f),
        ),
        (
            (
                400,
                format!(
                    "the message to the agent would be {mail} characters, over the {MAIL_LIMIT} \
                     a message may be: shorten what you wrote"
                )
            ),
            before
        )
    );
}

#[test]
fn opens_no_item_whoever_finishes_the_human_s_task() {
    let f = fixture();
    let task = made(&f, "c2", "b");
    granted_id(&assign_as(&f, None, &task, "a3", f.peer.as_str(), "lead"));
    let done = finish_as(
        &f,
        Some(&f.peer),
        &task,
        &finishing("f2", "done", Some("all\nof it"), false),
    );
    assert_eq!((done.0, items(&f)), (200, Vec::new()));
}

#[test]
fn cancels_open_subtasks_with_their_parent_deepest_first_telling_each_as_its_own_finish() {
    let f = fixture();
    let task = made(&f, "c", "b");
    granted_id(&assign_as(&f, None, &task, "a1", f.peer.as_str(), "lead"));
    let (_, sub) = create_as(&f, Some(&f.peer), &under("s", &task));
    let sub = sub["taskId"].as_str().unwrap().to_owned();
    granted_id(&assign_as(
        &f,
        Some(&f.peer),
        &sub,
        "a2",
        f.to.as_str(),
        "worker",
    ));
    let (_, deeper) = create_as(&f, Some(&f.peer), &under("d", &sub));
    let deeper = deeper["taskId"].as_str().unwrap().to_owned();
    let before = bodies(&f).len();
    let answer = finish_as(&f, None, &task, &finishing("f", "done", None, true));
    assert_eq!(answer.0, 200, "{}", answer.1);
    let finishes: Vec<String> = sql(&f, |db| {
        db.prepare("SELECT entity_id FROM events WHERE type = 'task.finished' ORDER BY id")?
            .query_map((), |row| row.get(0))?
            .collect()
    });
    let with_it = Some(CANCELLED_WITH_PARENT);
    let cancelled = |id: &str| finished_mail(&named(&f, id), TaskOutcome::Cancelled, None, with_it);
    let note = Some(CANCELLED_WITH_PARENT.to_owned());
    assert_eq!(
        (finishes, finished(&f), bodies(&f)[before..].to_vec()),
        (
            vec![deeper.clone(), sub.clone(), task.clone()],
            vec![
                ("done".to_owned(), None),
                ("cancelled".to_owned(), note.clone()),
                ("cancelled".to_owned(), note),
            ],
            vec![
                cancelled(&deeper),
                cancelled(&sub),
                cancelled_mail(&named(&f, &sub), None),
                finished_mail(&named(&f, &task), TaskOutcome::Done, None, None),
            ]
        )
    );
}

#[test]
fn refuses_what_it_cant_finish_recording_nothing() {
    let f = fixture();
    let task = made(&f, "c", "b");
    granted_id(&assign_as(&f, None, &task, "a1", f.peer.as_str(), "lead"));
    let (_, sub) = create_as(&f, None, &under("s", &task));
    let sub = sub["taskId"].as_str().unwrap().to_owned();
    let gone = made(&f, "c2", "b");
    assert_eq!(
        finish_as(&f, None, &gone, &finishing("f0", "done", None, false)).0,
        200
    );
    let (_, theirs) = create_as(
        &f,
        Some(&f.peer),
        &json!({ "idempotencyKey": "o", "title": "T", "brief": "b" }),
    );
    let theirs = theirs["taskId"].as_str().unwrap().to_owned();
    granted_id(&assign_as(
        &f,
        Some(&f.peer),
        &theirs,
        "a3",
        f.to.as_str(),
        "worker",
    ));
    let before = events(&f);
    let long = "n".repeat(bazhen_protocol::edge::FINISH_NOTE_MAX_CHARS + 1);
    assert_eq!(
        [
            refused(&finish_as(
                &f,
                Some(&f.to),
                &theirs,
                &finishing("f1", "cancelled", None, false)
            )),
            refused(&finish_as(
                &f,
                None,
                &gone,
                &finishing("f2", "done", None, false)
            )),
            refused(&finish_as(
                &f,
                None,
                &task,
                &finishing("f3", "done", None, false)
            )),
            refused(&finish_as(
                &f,
                Some(&f.peer),
                &task,
                &finishing("f4", "cancelled", None, true)
            )),
            refused(&finish_as(
                &f,
                Some(&f.peer),
                &task,
                &finishing("f5", "done", None, true)
            )),
            (
                finish_as(
                    &f,
                    None,
                    &task,
                    &finishing("f6", "done", Some(&long), false)
                )
                .0,
                String::new()
            ),
        ],
        [
            (
                403,
                "only its owner, lead or the human can mark the task cancelled".to_owned()
            ),
            (409, "the task is already done".to_owned()),
            (
                409,
                format!(
                    "the task has open subtasks ({sub}): finish them first, or cancel them with it"
                )
            ),
            (
                403,
                "the human's task: only the human cancels it".to_owned()
            ),
            (
                403,
                format!("subtasks {sub} are the human's: only the human cancels them")
            ),
            (400, String::new()),
        ]
    );
    assert_eq!(events(&f), before);
}

#[test]
fn answers_a_replayed_finish_as_it_first_did_and_refuses_its_key_for_another() {
    let f = fixture();
    let task = made(&f, "c", "b");
    granted_id(&assign_as(&f, None, &task, "a", f.to.as_str(), "worker"));
    let first = finish_as(&f, None, &task, &finishing("f", "done", None, false));
    assert_eq!(first.0, 200, "{}", first.1);
    let mail = bodies(&f).len();
    assert_eq!(
        [
            finish_as(&f, None, &task, &finishing("f", "done", None, false)),
            (
                finish_as(&f, None, &task, &finishing("f", "cancelled", None, false)).0,
                Value::Null
            ),
        ],
        [first.clone(), (409, Value::Null)]
    );
    assert_eq!(bodies(&f).len(), mail);
}

#[test]
fn finishes_nothing_when_a_lift_in_its_write_fails_and_hands_nothing_over() {
    let f = fixture();
    let task = made(&f, "c", "b");
    granted_id(&assign_as(&f, None, &task, "a", f.peer.as_str(), "lead"));
    let worker = granted_id(&assign_as(
        &f,
        Some(&f.peer),
        &task,
        "w",
        f.to.as_str(),
        "worker",
    ));
    under_a_worker(&f, &task, &f.to, &worker, &f.peer);
    f.handed_to();
    sql(&f, |db| {
        db.execute_batch(
            "CREATE TEMP TRIGGER fails BEFORE INSERT ON main.events \
             WHEN NEW.type = 'task.owner_changed' BEGIN SELECT RAISE(ABORT, 'it fails'); END",
        )
    });
    let before = (events(&f), assignments(&f));
    let answer = finish_as(&f, Some(&f.to), &task, &finishing("f", "done", None, false));
    assert_eq!(
        (answer.0, (events(&f), assignments(&f)), f.handed_to().len()),
        (500, before, 0)
    );
}

#[test]
fn refuses_an_agent_that_cant_finish_where_the_human_can() {
    let f = fixture();
    let (_, task) = create_as(
        &f,
        Some(&f.peer),
        &json!({ "idempotencyKey": "o", "title": "T", "brief": "b" }),
    );
    let task = task["taskId"].as_str().unwrap().to_owned();
    granted_id(&assign_as(
        &f,
        Some(&f.peer),
        &task,
        "a",
        f.to.as_str(),
        "worker",
    ));
    let worker = f.to.clone();
    let ask = |key: &str, by: Option<&AgentId>| {
        refusal_of(&finish_as(
            &f,
            by,
            &task,
            &finishing(key, "cancelled", None, false),
        ))
    };
    assert_eq!(
        [ask("k1", Some(&worker)), ask("k2", None)],
        [
            (
                403,
                Some("only its owner, lead or the human can mark the task cancelled".to_owned())
            ),
            (200, None)
        ]
    );
}

#[test]
fn refuses_to_finish_no_task_or_a_path_that_names_none() {
    let f = fixture();
    let unknown = "task_0190a1b2c3d47abc8def0123456789ff";
    assert_eq!(
        [
            refused(&finish_as(
                &f,
                None,
                unknown,
                &finishing("f1", "done", None, false)
            )),
            refused(&finish_as(
                &f,
                None,
                "nonsense",
                &finishing("f2", "done", None, false)
            )),
        ],
        [
            (404, format!("no task {unknown}")),
            (404, "no task nonsense".to_owned())
        ]
    );
}

#[test]
fn tells_no_agent_mail_past_the_limit_and_refuses_it_even_to_one_gone() {
    let f = fixture();
    f.set_state(&f.to.clone(), "closed");
    let to = f.to.clone();
    let told = f
        .runtime
        .block_on(crate::testing::system(&f).write(move |tx| {
            let one = Tell {
                agent: to,
                body: "x".repeat(MAIL_LIMIT + 1),
            };
            Ok::<_, rusqlite::Error>(tell(tx, 0, vec![one], None))
        }))
        .unwrap()
        .unwrap();
    assert_eq!(
        (told.map_err(|err| err.to_string()), f.mail()),
        (Err(too_long()), vec![])
    );
}
