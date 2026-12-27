//! The task reads, each over rows laid down as the projections leave them.

use bazhen_protocol::ids::AssignmentId;
use bazhen_protocol::names::Preset;
use bazhen_protocol::tasks::{AssignmentEndReason, AssignmentState, TaskNote, TaskState};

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
    /// A task: its number, state, the agent that made it, parent, and the event that made it.
    Task(u8, &'static str, Option<u8>, Option<u8>, u8),
    /// An assignment: its number, task, agent, preset, end reason if it ended, and the event that
    /// made it.
    Asgn(u8, u8, u8, &'static str, Option<&'static str>, u8),
    /// A note: its event, task, author, the author's preset and text.
    Note(u8, u8, Option<u8>, Option<&'static str>, &'static str),
}

fn sql(row: &Row) -> String {
    match *row {
        Row::Task(n, state, maker, parent, event) => format!(
            "INSERT INTO tasks (id, title, brief, state, parent_task_id, note,
               created_event_id, updated_event_id, created_by)
             VALUES ('{}', 'T{n}', 'brief {n}', '{state}', {}, {}, {event}, {event}, {});",
            task(n),
            text(parent.map(|t| task(t).to_string())),
            text((state != "open").then(|| format!("note {n}"))),
            text(Some(maker.map_or_else(
                || "human".to_owned(),
                |a| agent(a).to_string()
            ))),
        ),
        Row::Asgn(n, on, by, preset, ended, event) => format!(
            "INSERT INTO assignments (id, task_id, agent_session_id, role,
               state, end_reason, created_event_id, updated_event_id)
             VALUES ('{}', '{}', '{}', '{preset}', '{}', {}, {event}, {event});",
            asgn(n),
            task(on),
            agent(by),
            if ended.is_some() { "ended" } else { "active" },
            text(ended.map(str::to_owned)),
        ),
        Row::Note(event, on, by, preset, words) => format!(
            "INSERT INTO task_notes (event_id, task_id, agent_session_id, author_role, text,
               at)
             VALUES ({event}, '{}', {}, {}, '{words}', '2026-11-20T00:00:00.000Z');",
            task(on),
            text(by.map(|a| agent(a).to_string())),
            text(preset.map(str::to_owned)),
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

    pub(crate) fn task(&self, id: &TaskId) -> Read<Option<Task>> {
        let id = id.clone();
        self.0.read(move |r| r.task(&id))
    }

    pub(crate) fn open_subtasks_under(&self, id: &TaskId) -> Read<Vec<TaskId>> {
        let id = id.clone();
        self.0.read(move |r| r.open_subtasks_under(&id))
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

pub(crate) fn preset(key: &str) -> Preset {
    Preset::parse(key).unwrap()
}

#[test]
fn reads_a_task_with_only_its_active_assignments_and_none_for_no_task() {
    let store = holding(&[
        Row::Task(1, "open", Some(1), None, 1),
        Row::Asgn(1, 1, 2, "worker", None, 2),
        Row::Asgn(2, 1, 3, "reviewer", Some("unassigned"), 3),
        Row::Asgn(3, 1, 4, "lead", None, 4),
        Row::Task(2, "open", None, Some(1), 5),
        Row::Task(3, "done", None, Some(1), 6),
    ]);
    let view = store.reads().task_view(&task(1)).unwrap();
    assert_eq!(
        view,
        Some(TaskView {
            state: TaskState::Open,
            active: vec![
                ActiveAssignment {
                    id: asgn(1),
                    agent_id: agent(2),
                    preset: Some(preset("worker")),
                },
                ActiveAssignment {
                    id: asgn(3),
                    agent_id: agent(4),
                    preset: Some(preset("lead")),
                },
            ],
        })
    );
    assert_eq!(store.reads().task_view(&task(9)).unwrap(), None);
}

#[test]
fn reads_a_task_as_mail_names_it_and_none_for_no_task() {
    let store = holding(&[
        Row::Task(1, "open", Some(1), None, 1),
        Row::Task(2, "done", None, Some(1), 2),
    ]);
    let reads = store.reads();
    assert_eq!(
        (
            reads
                .task(&task(1))
                .unwrap()
                .map(|t| (t.title, t.created_by)),
            reads.task(&task(9)).unwrap(),
        ),
        (Some(("T1".to_owned(), Some(agent(1)))), None)
    );
}

#[test]
fn lists_a_tasks_open_subtasks_however_deep_the_deepest_first() {
    let store = holding(&[
        Row::Task(1, "open", None, None, 1),
        Row::Task(2, "open", None, Some(1), 2),
        Row::Task(3, "cancelled", None, Some(1), 3),
        Row::Task(4, "open", None, Some(3), 4),
        Row::Task(5, "open", None, Some(2), 5),
        Row::Task(6, "open", None, Some(5), 6),
    ]);
    assert_eq!(
        store.reads().open_subtasks_under(&task(1)).unwrap(),
        [task(6), task(4), task(5), task(2)]
    );
}

#[test]
fn reads_a_task_in_full_with_every_assignment_its_subtasks_and_its_notes_oldest_first() {
    let store = holding(&[
        Row::Task(1, "done", Some(1), None, 1),
        Row::Asgn(1, 1, 2, "worker", Some("completed"), 2),
        Row::Asgn(2, 1, 3, "reviewer", None, 3),
        Row::Task(2, "open", Some(1), Some(1), 4),
        Row::Note(6, 1, None, None, "by hand"),
        Row::Note(5, 1, Some(2), Some("worker"), "over to you"),
    ]);
    let detail = store.reads().task_detail(&task(1)).unwrap().unwrap();
    let note_of = |n: &TaskNote| (n.event_id, n.agent_id.clone(), n.preset.clone());
    assert_eq!(
        (
            (detail.id, detail.title, detail.state, detail.created_by),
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
            vec![(5, Some(agent(2)), Some(preset("worker"))), (6, None, None),],
        )
    );
    assert_eq!(store.reads().task_detail(&task(9)).unwrap(), None);
}

#[test]
fn reads_an_agents_active_assignments_on_every_task_oldest_first() {
    let store = holding(&[
        Row::Task(1, "open", None, None, 1),
        Row::Task(2, "open", None, None, 2),
        Row::Asgn(1, 2, 1, "worker", None, 3),
        Row::Asgn(2, 1, 1, "lead", None, 4),
        Row::Asgn(3, 1, 2, "worker", None, 5),
        Row::Asgn(4, 2, 1, "reviewer", Some("unassigned"), 6),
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
    let held = holding(&[Row::Task(1, "open", None, None, 1)]);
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
    let mut all = vec![Row::Task(2, "open", None, None, 1)];
    all.push(Row::Task(1, "done", None, Some(2), 1));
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
fn gives_a_finished_task_back_to_the_first_given_it_of_those_its_finish_took_off_it() {
    let lead_and_worker = [
        Row::Asgn(9, 2, 4, "lead", None, 2),
        Row::Asgn(1, 1, 1, "lead", FINISHED, 3),
        Row::Asgn(2, 1, 2, "worker", FINISHED, 4),
        Row::Asgn(3, 1, 3, "worker", Some("completed"), 5),
    ];
    let two_workers = [
        Row::Asgn(1, 1, 1, "worker", FINISHED, 3),
        Row::Asgn(2, 1, 2, "worker", FINISHED, 4),
    ];
    assert_eq!(
        [
            goes_back_to(&lead_and_worker, &[(1, 9), (2, 9), (3, 6)]),
            goes_back_to(&two_workers, &[(1, 9), (2, 9)]),
            goes_back_to(&two_workers, &[(1, 9), (2, 5)]),
        ],
        [Some(agent(1)), Some(agent(1)), Some(agent(1))]
    );
}

#[test]
fn gives_a_task_no_one_was_on_as_it_finished_back_to_the_last_to_complete_its_part_or_leave() {
    let completed = Some("completed");
    let left = [
        Row::Asgn(1, 1, 1, "worker", completed, 3),
        Row::Asgn(2, 1, 2, "worker", completed, 4),
        Row::Asgn(3, 1, 3, "worker", Some("unassigned"), 5),
        Row::Asgn(4, 2, 4, "worker", completed, 5),
    ];
    let taken_off = [
        Row::Asgn(1, 1, 1, "worker", Some("unassigned"), 3),
        Row::Asgn(2, 1, 2, "worker", Some("agent_closed"), 4),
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
        Row::Task(1, "done", None, None, 1),
        Row::Task(2, "open", None, None, 2),
        Row::Asgn(1, 1, 1, "reviewer", FINISHED, 4),
        Row::Asgn(2, 1, 1, "worker", Some("unassigned"), 3),
        Row::Asgn(3, 2, 1, "lead", None, 5),
        Row::Asgn(4, 2, 2, "lead", None, 6),
    ]);
    let last = |n| {
        held.read(move |r| r.last_preset(&task(1), &agent(n)))
            .unwrap()
    };
    assert_eq!([last(1), last(2)], [Some(preset("reviewer")), None]);
}
