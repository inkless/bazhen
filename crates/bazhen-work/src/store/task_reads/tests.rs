//! The task reads, each over rows laid down as the projections leave them.

use bazhen_protocol::names::Role;
use bazhen_protocol::roles::{RoleDefinition, RoleSource};
use bazhen_protocol::tasks::{AssignmentEndReason, AssignmentState};

use bazhen_daemon::layer::ActingCore;
use bazhen_daemon::testing::Daemon;

use super::*;
use crate::testing::{acting, daemon, on_store, system};

pub(crate) fn agent(n: u8) -> AgentId {
    AgentId::parse(&format!("agent_0190a1b2c3d47abc8def0123456789a{n}")).unwrap()
}

pub(crate) fn task(n: u8) -> TaskId {
    TaskId::parse(&format!("task_0190a1b2c3d47abc8def0123456789b{n}")).unwrap()
}

pub(crate) fn asgn(n: u8) -> AssignmentId {
    AssignmentId::parse(&format!("asgn_0190a1b2c3d47abc8def0123456789c{n}")).unwrap()
}

fn text(id: Option<String>) -> String {
    id.map_or_else(|| "NULL".to_owned(), |id| format!("'{id}'"))
}

/// A row to lay down, as a projection would leave it.
pub(crate) enum Row {
    /// A task: its number, state, owner, parent and the assignment it was delegated under, made
    /// at the event its number names.
    Task(u8, &'static str, Option<u8>, Option<u8>, Option<u8>, u8),
    /// An assignment: its number, task, agent, role, parent, end reason if it ended, and the
    /// event that made it.
    Asgn(
        u8,
        u8,
        u8,
        &'static str,
        Option<u8>,
        Option<&'static str>,
        u8,
    ),
    /// A note: its event, task, author, the author's role, text and whether it is a handoff.
    Note(u8, u8, Option<u8>, Option<&'static str>, &'static str, bool),
}

fn sql(row: &Row) -> String {
    match *row {
        Row::Task(n, state, owner, parent, from, event) => format!(
            "INSERT INTO tasks (id, title, brief, state, owner_agent_id, parent_task_id, note,
               delegated_from, created_event_id, updated_event_id, created_by)
             VALUES ('{}', 'T{n}', 'brief {n}', '{state}', {}, {}, {}, {}, {event}, {event},
               {});",
            task(n),
            text(owner.map(|a| agent(a).to_string())),
            text(parent.map(|t| task(t).to_string())),
            text((state != "open").then(|| format!("note {n}"))),
            text(from.map(|a| asgn(a).to_string())),
            text(Some(owner.map_or_else(
                || "human".to_owned(),
                |a| agent(a).to_string()
            ))),
        ),
        Row::Asgn(n, on, by, role, parent, ended, event) => format!(
            "INSERT INTO assignments (id, task_id, agent_session_id, role, parent_assignment_id,
               state, end_reason, created_event_id, updated_event_id)
             VALUES ('{}', '{}', '{}', '{role}', {}, '{}', {}, {event}, {event});",
            asgn(n),
            task(on),
            agent(by),
            text(parent.map(|a| asgn(a).to_string())),
            if ended.is_some() { "ended" } else { "active" },
            text(ended.map(str::to_owned)),
        ),
        Row::Note(event, on, by, role, words, handoff) => format!(
            "INSERT INTO task_notes (event_id, task_id, agent_session_id, author_role, text,
               handoff, at)
             VALUES ({event}, '{}', {}, {}, '{words}', {}, '2026-11-20T00:00:00.000Z');",
            task(on),
            text(by.map(|a| agent(a).to_string())),
            text(role.map(str::to_owned)),
            i32::from(handoff),
        ),
    }
}

/// The daemon, its store opened with the layer, holding agents 1 to 4 beside its own, twenty
/// events more, and rows laid down.
pub(crate) struct Held {
    pub(crate) daemon: Daemon,
}

impl Held {
    /// What `job` reads through the layer's gate, in one snapshot.
    pub(crate) fn read<T: Send + 'static>(
        &self,
        job: impl FnOnce(TaskReads<'_, '_>) -> T + Send + 'static,
    ) -> T {
        self.daemon
            .runtime
            .block_on(system(&self.daemon).read(|gated| Ok(job(TaskReads(gated)))))
            .unwrap()
            .unwrap()
    }

    pub(crate) const fn reads(&self) -> HeldReads<'_> {
        HeldReads(self)
    }

    /// Runs `sql` on the store, past the gate, as a projection would.
    pub(crate) fn execute(&self, sql: &str) {
        let sql = sql.to_owned();
        on_store(&self.daemon, move |store| {
            store.write(|w| w.connection().execute_batch(&sql)).unwrap();
        });
    }

    /// The count `sql` answers.
    pub(crate) fn count(&self, sql: &'static str) -> i64 {
        self.read(move |reads| reads.0.query_row(sql, (), |row| row.get(0)).unwrap())
    }

    /// The handle `caller`'s verbs act through, the human's as `None`.
    pub(crate) fn acting(&self, caller: Option<u8>) -> ActingCore {
        acting(&self.daemon, caller.map(agent).as_ref())
    }
}

/// The task reads, each in a snapshot of its own.
pub(crate) struct HeldReads<'a>(&'a Held);

type Read<T> = Result<T, TaskReadError>;

impl HeldReads<'_> {
    pub(crate) fn task_view(&self, id: &TaskId) -> Read<Option<bazhen_core::task::TaskView>> {
        let id = id.clone();
        self.0.read(move |r| r.task_view(&id))
    }

    pub(crate) fn stranded(&self) -> Read<Vec<Stranded>> {
        self.0.read(|r| TaskReads(r.0).stranded())
    }

    pub(crate) fn task(&self, id: &TaskId) -> Read<Option<Task>> {
        let id = id.clone();
        self.0.read(move |r| r.task(&id))
    }

    pub(crate) fn open_task_count(&self) -> rusqlite::Result<u64> {
        self.0.read(|r| TaskReads(r.0).open_task_count())
    }

    pub(crate) fn granters(&self, id: &AssignmentId) -> Read<Vec<AgentId>> {
        let id = id.clone();
        self.0.read(move |r| r.granters(&id))
    }

    pub(crate) fn active_under(&self, ids: &[AssignmentId]) -> Read<Vec<Assignment>> {
        let ids = ids.to_vec();
        self.0.read(move |r| r.active_under(&ids))
    }

    pub(crate) fn above_on_tree(&self, id: &TaskId, book: &RoleBook) -> Read<Vec<AgentId>> {
        let id = id.clone();
        let book = book.clone();
        self.0.read(move |r| r.above_on_tree(&id, &book))
    }

    pub(crate) fn open_subtasks_under(&self, id: &TaskId) -> Read<Vec<TaskId>> {
        let id = id.clone();
        self.0.read(move |r| r.open_subtasks_under(&id))
    }

    pub(crate) fn pending_handoff(&self, id: &TaskId) -> Read<Option<TaskNote>> {
        let id = id.clone();
        self.0.read(move |r| r.pending_handoff(&id))
    }

    pub(crate) fn task_detail(&self, id: &TaskId) -> Read<Option<TaskDetail>> {
        let id = id.clone();
        self.0.read(move |r| r.task_detail(&id))
    }

    pub(crate) fn active_assignments_of(&self, agent: &AgentId) -> Read<Vec<Assignment>> {
        let agent = agent.clone();
        self.0.read(move |r| r.active_assignments_of(&agent))
    }
}

/// The daemon with the layer, holding agents 1 to 4, twenty events more, and `rows` in their
/// order.
pub(crate) fn holding(rows: &[Row]) -> Held {
    let held = Held { daemon: daemon() };
    let event = "INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
           SELECT id, '2026-11-20T00:00:00.000Z', 'x', 'x', 'x', 'system', '{}' FROM host;";
    let agents = (1..=4).map(|n| {
        format!(
            "INSERT INTO agent_sessions (id, environment_id, harness, project, cwd, state,
               created_event_id, updated_event_id)
             VALUES ('{}', 'env_local', 'claude-code', 'p', '/', 'running', 1, 1);",
            agent(n)
        )
    });
    let all: Vec<String> = std::iter::repeat_n(event.to_owned(), 20)
        .chain(std::iter::once(
            "INSERT OR IGNORE INTO environments (id, kind, created_event_id)
             VALUES ('env_local', 'local', 1);"
                .to_owned(),
        ))
        .chain(agents)
        .chain(rows.iter().map(sql))
        .collect();
    held.execute(&all.concat());
    held
}

pub(crate) fn role(key: &str) -> Role {
    Role::parse(key).unwrap()
}

#[test]
fn reads_a_task_with_only_its_active_assignments_and_open_subtasks_and_none_for_no_task() {
    let store = holding(&[
        Row::Task(1, "open", Some(1), None, None, 1),
        Row::Asgn(1, 1, 2, "worker", None, None, 2),
        Row::Asgn(2, 1, 3, "reviewer", None, Some("unassigned"), 3),
        Row::Asgn(3, 1, 4, "lead", Some(1), None, 4),
        Row::Task(2, "open", None, Some(1), None, 5),
        Row::Task(3, "done", None, Some(1), None, 6),
    ]);
    let view = store.reads().task_view(&task(1)).unwrap();
    assert_eq!(
        view,
        Some(TaskView {
            state: TaskState::Open,
            owner_agent_id: Some(agent(1)),
            owner_holds: true,
            active: vec![
                ActiveAssignment {
                    id: asgn(1),
                    agent_id: agent(2),
                    role: role("worker"),
                    parent_assignment_id: None,
                },
                ActiveAssignment {
                    id: asgn(3),
                    agent_id: agent(4),
                    role: role("lead"),
                    parent_assignment_id: Some(asgn(1)),
                },
            ],
            open_subtasks: vec![task(2)],
        })
    );
    assert_eq!(store.reads().task_view(&task(9)).unwrap(), None);
}

#[test]
fn strands_an_open_subtask_whose_delegating_assignment_ended_or_whose_parent_changed_owner() {
    let store = holding(&[
        Row::Task(1, "open", Some(1), None, None, 1),
        Row::Asgn(1, 1, 2, "lead", None, None, 2),
        Row::Asgn(2, 1, 3, "lead", None, Some("unassigned"), 3),
        // Delegated under an active assignment: held.
        Row::Task(2, "open", Some(2), Some(1), Some(1), 4),
        // Delegated under one that ended: stranded.
        Row::Task(3, "open", Some(3), Some(1), Some(2), 5),
        // Delegated as the parent's owner, which it still is: held.
        Row::Task(4, "open", Some(1), Some(1), None, 6),
        // Delegated as the parent's owner, which it no longer is: stranded.
        Row::Task(5, "open", Some(4), Some(1), None, 7),
        // The human's subtask, and a finished one, are never stranded.
        Row::Task(6, "open", None, Some(1), None, 8),
        Row::Task(7, "done", Some(3), Some(1), Some(2), 9),
    ]);
    let holds = (2..=7).map(|n| {
        store
            .reads()
            .task_view(&task(n))
            .unwrap()
            .unwrap()
            .owner_holds
    });
    assert_eq!(
        holds.collect::<Vec<_>>(),
        [true, false, true, false, true, true]
    );
    let moves_to = Stranded {
        task_id: task(3),
        owner_agent_id: Some(agent(1)),
        delegated_from: None,
    };
    assert_eq!(
        store.reads().stranded().unwrap(),
        [
            moves_to.clone(),
            Stranded {
                task_id: task(5),
                ..moves_to
            }
        ]
    );
}

#[test]
fn moves_a_stranded_subtask_to_its_parents_owner_with_what_made_that_one_the_owner() {
    let store = holding(&[
        Row::Task(1, "open", None, None, None, 1),
        Row::Asgn(1, 1, 1, "coordinator", None, None, 2),
        Row::Task(2, "open", Some(1), Some(1), Some(1), 3),
        Row::Asgn(2, 2, 2, "lead", None, Some("unassigned"), 4),
        Row::Task(3, "open", Some(2), Some(2), Some(2), 5),
    ]);
    assert_eq!(
        store.reads().stranded().unwrap(),
        [Stranded {
            task_id: task(3),
            owner_agent_id: Some(agent(1)),
            delegated_from: Some(asgn(1)),
        }]
    );
}

#[test]
fn moves_a_stranded_subtask_up_as_delegated_from_none_where_its_parents_names_no_assignment() {
    let store = holding(&[
        Row::Task(1, "open", Some(1), None, None, 1),
        Row::Task(2, "open", Some(2), Some(1), None, 2),
        Row::Asgn(2, 2, 3, "lead", None, Some("unassigned"), 3),
        Row::Task(3, "open", Some(3), Some(2), Some(2), 4),
    ]);
    // An assignment whose id an older store wrote in a shape this one doesn't read as one.
    store.execute(&format!(
        "INSERT INTO assignments (id, task_id, agent_session_id, role, state,
               created_event_id, updated_event_id)
             VALUES ('legacy-7', '{}', '{}', 'lead', 'active', 5, 5);
             UPDATE tasks SET delegated_from = 'legacy-7' WHERE id = '{}';",
        task(1),
        agent(2),
        task(2)
    ));
    assert_eq!(
        store.reads().stranded().map_err(|err| err.to_string()),
        Ok(vec![Stranded {
            task_id: task(3),
            owner_agent_id: Some(agent(2)),
            delegated_from: None,
        }])
    );
}

#[test]
fn reads_a_task_as_mail_names_it_and_counts_the_open_ones() {
    let store = holding(&[
        Row::Task(1, "open", Some(1), None, None, 1),
        Row::Task(2, "done", None, Some(1), None, 2),
        Row::Task(3, "open", None, Some(1), None, 3),
    ]);
    let reads = store.reads();
    assert_eq!(
        (
            reads
                .task(&task(1))
                .unwrap()
                .map(|t| (t.title, t.owner_agent_id)),
            reads.task(&task(9)).unwrap(),
            reads.open_task_count().unwrap(),
        ),
        (Some(("T1".to_owned(), Some(agent(1)))), None, 2)
    );
}

#[test]
fn reads_the_agents_an_assignment_was_granted_under_nearest_first_across_tasks() {
    let store = holding(&[
        Row::Task(1, "open", None, None, None, 1),
        Row::Asgn(1, 1, 1, "coordinator", None, None, 2),
        Row::Asgn(2, 1, 2, "lead", Some(1), None, 3),
        Row::Task(2, "open", Some(2), Some(1), Some(2), 4),
        Row::Asgn(3, 2, 3, "worker", Some(2), None, 5),
    ]);
    assert_eq!(
        [3, 2, 1].map(|n| store.reads().granters(&asgn(n)).unwrap()),
        [vec![agent(2), agent(1)], vec![agent(1)], vec![]]
    );
}

#[test]
fn finds_each_active_assignment_under_others_however_deep_past_ended_ones() {
    let store = holding(&[
        Row::Task(1, "open", None, None, None, 1),
        Row::Asgn(1, 1, 1, "coordinator", None, None, 2),
        Row::Asgn(2, 1, 2, "lead", Some(1), Some("unassigned"), 3),
        Row::Asgn(3, 1, 3, "worker", Some(2), None, 4),
        Row::Asgn(4, 1, 4, "reviewer", Some(1), None, 5),
        Row::Asgn(5, 1, 2, "worker", None, None, 6),
    ]);
    let ids = |under: &[AssignmentId]| -> Vec<AssignmentId> {
        let found = store.reads().active_under(under).unwrap();
        found.into_iter().map(|a| a.id).collect()
    };
    assert_eq!(
        [ids(&[asgn(1)]), ids(&[asgn(2), asgn(5)]), ids(&[])],
        [vec![asgn(3), asgn(4)], vec![asgn(3)], vec![]]
    );
}

#[test]
fn reads_the_owners_of_a_task_and_every_task_above_it_and_whoever_holds_a_role_that_grants() {
    // Agent 1 holds a key since renamed to lead, 2 leads, 3 owns and 5 holds a person's own
    // granting role, each and nothing else; 4 is a worker, and a lead no longer.
    let store = holding(&[
        Row::Task(1, "open", None, None, None, 1),
        Row::Asgn(1, 1, 1, "coordinator", None, None, 2),
        Row::Asgn(2, 1, 4, "worker", None, None, 3),
        Row::Asgn(5, 1, 5, "manager", None, None, 3),
        Row::Task(2, "open", Some(3), Some(1), Some(1), 4),
        Row::Asgn(3, 2, 2, "lead", Some(1), None, 5),
        Row::Asgn(4, 2, 4, "lead", Some(1), Some("unassigned"), 6),
        Row::Task(3, "open", Some(3), Some(2), Some(3), 7),
    ]);
    let above = |n| {
        let mut above = store.reads().above_on_tree(&task(n), &granting()).unwrap();
        above.sort_by(|a, b| a.as_str().cmp(b.as_str()));
        above
    };
    assert_eq!(above(3), [agent(1), agent(2), agent(3), agent(5)]);
    assert_eq!(above(1), [agent(1), agent(5)]);
}

/// A lead and a person's own manager, who grant, and a worker, who doesn't.
fn granting() -> RoleBook {
    let role = |key: &str| Role::parse(key).unwrap();
    let defined = |key: &str, grants: Vec<Role>| RoleDefinition {
        key: role(key),
        title: key.to_owned(),
        description: String::new(),
        grants,
        single_per_task: false,
        max_active_tasks: None,
        needs: Vec::new(),
        priority: 0,
        icon: None,
        color: None,
        prompt: key.to_owned(),
        source: RoleSource::Builtin,
    };
    RoleBook::new(vec![
        defined("lead", vec![role("worker")]),
        defined("manager", vec![role("worker")]),
        defined("worker", Vec::new()),
    ])
    .with_renames(vec![(role("coordinator"), role("lead"))])
}

#[test]
fn lists_a_tasks_open_subtasks_however_deep_the_deepest_first() {
    let store = holding(&[
        Row::Task(1, "open", None, None, None, 1),
        Row::Task(2, "open", None, Some(1), None, 2),
        Row::Task(3, "cancelled", None, Some(1), None, 3),
        Row::Task(4, "open", None, Some(3), None, 4),
        Row::Task(5, "open", None, Some(2), None, 5),
        Row::Task(6, "open", None, Some(5), None, 6),
    ]);
    assert_eq!(
        store.reads().open_subtasks_under(&task(1)).unwrap(),
        [task(6), task(4), task(5), task(2)]
    );
}

#[test]
fn hands_on_the_latest_handoff_written_since_the_task_was_last_granted_and_no_other_note() {
    let rows = |granted: u8| {
        [
            Row::Task(1, "open", None, None, None, 1),
            Row::Note(3, 1, None, None, "before", true),
            Row::Asgn(1, 1, 1, "worker", None, Some("completed"), granted),
            Row::Note(5, 1, Some(1), Some("worker"), "first", true),
            Row::Note(6, 1, Some(1), Some("worker"), "latest", true),
            Row::Note(7, 1, Some(1), Some("worker"), "progress", false),
        ]
    };
    let store = holding(&rows(4));
    let handed = store.reads().pending_handoff(&task(1)).unwrap();
    assert_eq!(
        handed.map(|n| (n.event_id, n.text)),
        Some((6, "latest".to_owned()))
    );
    let regranted = holding(&rows(8));
    assert_eq!(regranted.reads().pending_handoff(&task(1)).unwrap(), None);
}

#[test]
fn reads_a_task_in_full_with_every_assignment_its_subtasks_and_its_notes_oldest_first() {
    let store = holding(&[
        Row::Task(1, "done", Some(1), None, None, 1),
        Row::Asgn(1, 1, 2, "worker", None, Some("completed"), 2),
        Row::Asgn(2, 1, 3, "reviewer", None, None, 3),
        Row::Task(2, "open", Some(1), Some(1), None, 4),
        Row::Note(6, 1, None, None, "by hand", false),
        Row::Note(5, 1, Some(2), Some("worker"), "over to you", true),
    ]);
    let detail = store.reads().task_detail(&task(1)).unwrap().unwrap();
    let note_of = |n: &TaskNote| (n.event_id, n.agent_id.clone(), n.role.clone(), n.handoff);
    assert_eq!(
        (
            (detail.id, detail.title, detail.state, detail.owner_agent_id),
            (detail.parent_task_id, detail.brief, detail.note),
            detail
                .assignments
                .iter()
                .map(|a| (a.id.clone(), a.state, a.end_reason))
                .collect::<Vec<_>>(),
            detail
                .subtasks
                .iter()
                .map(|t| t.id.clone())
                .collect::<Vec<_>>(),
            detail.notes.iter().map(note_of).collect::<Vec<_>>(),
        ),
        (
            (task(1), "T1".to_owned(), TaskState::Done, Some(agent(1))),
            (None, "brief 1".to_owned(), Some("note 1".to_owned())),
            vec![
                (
                    asgn(1),
                    AssignmentState::Ended,
                    Some(AssignmentEndReason::Completed)
                ),
                (asgn(2), AssignmentState::Active, None),
            ],
            vec![task(2)],
            vec![
                (5, Some(agent(2)), Some(role("worker")), true),
                (6, None, None, false),
            ],
        )
    );
    assert_eq!(store.reads().task_detail(&task(9)).unwrap(), None);
}

#[test]
fn reads_an_agents_active_assignments_on_every_task_oldest_first() {
    let store = holding(&[
        Row::Task(1, "open", None, None, None, 1),
        Row::Task(2, "open", None, None, None, 2),
        Row::Asgn(1, 2, 1, "worker", None, None, 3),
        Row::Asgn(2, 1, 1, "lead", None, None, 4),
        Row::Asgn(3, 1, 2, "worker", None, None, 5),
        Row::Asgn(4, 2, 1, "reviewer", None, Some("unassigned"), 6),
    ]);
    let held = store.reads().active_assignments_of(&agent(1)).unwrap();
    assert_eq!(
        held.into_iter()
            .map(|a| (a.id, a.task_id))
            .collect::<Vec<_>>(),
        [(asgn(1), task(2)), (asgn(2), task(1))]
    );
}

#[test]
fn reads_a_task_in_full_inside_a_write_as_the_write_sees_it() {
    let held = holding(&[Row::Task(1, "open", None, None, None, 1)]);
    let title = held
        .daemon
        .runtime
        .block_on(system(&held.daemon).write(|tx| {
            tx.execute(
                "UPDATE tasks SET title = 'Renamed' WHERE id = ?",
                [task(1).as_str()],
            )?;
            Ok::<_, TaskReadError>(TaskReads(tx).task_detail(&task(1))?.map(|t| t.title))
        }))
        .unwrap();
    assert_eq!(
        title.map_err(|e| e.to_string()),
        Ok(Some("Renamed".to_owned()))
    );
}

/// Whom task 1, done at event 9, goes back to, the assignments on it as `rows` lay them down and
/// each ended at the event `ended` gives it.
fn goes_back_to(rows: &[Row], ended: &[(u8, u8)]) -> Option<AgentId> {
    let mut all = vec![Row::Task(2, "open", None, None, None, 1)];
    all.push(Row::Task(1, "done", None, Some(2), None, 1));
    let held = holding(&all);
    let ends = ended.iter().map(|(n, at)| {
        format!(
            "UPDATE assignments SET updated_event_id = {at} WHERE id = '{}';",
            asgn(*n)
        )
    });
    let laid: String = rows
        .iter()
        .map(sql)
        .chain(ends)
        .chain(std::iter::once(format!(
            "UPDATE tasks SET updated_event_id = 9 WHERE id = '{}';",
            task(1)
        )))
        .collect();
    held.execute(&laid);
    held.read(|r| r.last_on(&task(1))).unwrap()
}

const FINISHED: Option<&str> = Some("task_finished");

#[test]
fn gives_a_finished_task_back_to_whom_its_finish_took_off_it_a_lead_before_its_worker() {
    let lead_and_worker = [
        Row::Asgn(9, 2, 4, "lead", None, None, 2),
        Row::Asgn(1, 1, 1, "lead", Some(9), FINISHED, 3),
        Row::Asgn(2, 1, 2, "worker", Some(1), FINISHED, 4),
        Row::Asgn(3, 1, 3, "worker", Some(1), Some("completed"), 5),
    ];
    let two_workers = [
        Row::Asgn(1, 1, 1, "worker", None, FINISHED, 3),
        Row::Asgn(2, 1, 2, "worker", None, FINISHED, 4),
    ];
    assert_eq!(
        [
            goes_back_to(&lead_and_worker, &[(1, 9), (2, 9), (3, 6)]),
            goes_back_to(&two_workers, &[(1, 9), (2, 9)]),
            goes_back_to(&two_workers, &[(1, 9), (2, 5)]),
        ],
        [Some(agent(1)), Some(agent(2)), Some(agent(1))]
    );
}

#[test]
fn gives_a_task_no_one_was_on_as_it_finished_back_to_the_last_to_complete_its_part_or_leave() {
    let completed = Some("completed");
    let left = [
        Row::Asgn(1, 1, 1, "worker", None, completed, 3),
        Row::Asgn(2, 1, 2, "worker", None, completed, 4),
        Row::Asgn(3, 1, 3, "worker", None, Some("unassigned"), 5),
        Row::Asgn(4, 2, 4, "worker", None, completed, 5),
    ];
    let taken_off = [
        Row::Asgn(1, 1, 1, "worker", None, Some("unassigned"), 3),
        Row::Asgn(2, 1, 2, "worker", None, Some("agent_closed"), 4),
    ];
    assert_eq!(
        [
            goes_back_to(&left, &[(1, 7), (2, 6), (3, 8), (4, 8)]),
            goes_back_to(&taken_off, &[(1, 8), (2, 7)]),
            goes_back_to(&left[3..], &[(4, 8)]),
        ],
        [Some(agent(1)), Some(agent(1)), None]
    );
}

#[test]
fn reads_the_role_an_agent_last_held_on_a_task_and_none_it_held_elsewhere() {
    let held = holding(&[
        Row::Task(1, "done", None, None, None, 1),
        Row::Task(2, "open", None, None, None, 2),
        Row::Asgn(1, 1, 1, "reviewer", None, FINISHED, 4),
        Row::Asgn(2, 1, 1, "worker", None, Some("unassigned"), 3),
        Row::Asgn(3, 2, 1, "lead", None, None, 5),
        Row::Asgn(4, 2, 2, "lead", None, None, 6),
    ]);
    let last = |n| {
        held.read(move |r| r.last_role(&task(1), &agent(n)))
            .unwrap()
    };
    assert_eq!([last(1), last(2)], [Some(role("reviewer")), None]);
}
