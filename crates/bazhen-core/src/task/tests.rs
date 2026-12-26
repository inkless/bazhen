//! What may be done to a task as it stands, and the invariants that hold over any sequence of commands.

use std::sync::atomic::{AtomicU64, Ordering};

use bazhen_protocol::ids::{Id, Kind};
use proptest::prelude::*;

use super::*;

fn id<K: Kind>() -> Id<K> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    Id::mint(NEXT.fetch_add(1, Ordering::Relaxed), [0; 16])
}

fn role(key: &str) -> Role {
    Role::parse(key).unwrap()
}

/// Four agents, the same in every call.
fn agents() -> [AgentId; 4] {
    [1, 2, 3, 4].map(|n| AgentId::mint(0, [n; 16]))
}

fn asgn(agent: &AgentId, key: &str, parent: Option<&AssignmentId>) -> ActiveAssignment {
    ActiveAssignment {
        id: id(),
        agent_id: agent.clone(),
        role: role(key),
        parent_assignment_id: parent.cloned(),
    }
}

fn open(active: Vec<ActiveAssignment>, owner: Option<&AgentId>) -> TaskView {
    TaskView {
        state: TaskState::Open,
        owner_agent_id: owner.cloned(),
        active,
        open_subtasks: Vec::new(),
    }
}

#[test]
fn finishes_an_open_task_over_no_open_subtask_unless_told_to_cancel_them_with_it() {
    let [a, b, ..] = agents();
    let view = |state, open_subtasks: &[&str]| TaskView {
        state,
        open_subtasks: open_subtasks.iter().map(|&s| s.to_owned()).collect(),
        ..open(vec![asgn(&a, "lead", None), asgn(&b, "worker", None)], None)
    };
    let parts = ["LK-2", "LK-3"];
    assert_eq!(
        [
            check_finish(&view(TaskState::Open, &[]), Subtasks::Refuse),
            check_finish(&view(TaskState::Open, &parts), Subtasks::Refuse),
            check_finish(&view(TaskState::Open, &parts), Subtasks::CancelWithIt),
            check_finish(&view(TaskState::Cancelled, &[]), Subtasks::CancelWithIt),
        ],
        [
            Ok(()),
            Err(conflict(
                "the task has open subtasks (LK-2, LK-3): finish them first, or cancel them with \
                 it"
            )),
            Ok(()),
            Err(conflict("the task is already cancelled")),
        ]
    );
}

#[test]
fn takes_an_open_task_and_no_finished_one_for_what_only_an_open_one_takes() {
    let checked = [TaskState::Open, TaskState::Done, TaskState::Cancelled].map(|state| {
        check_open(&TaskView {
            state,
            ..open(Vec::new(), None)
        })
    });
    assert_eq!(
        checked,
        [
            Ok(()),
            Err(conflict("the task is done")),
            Err(conflict("the task is cancelled"))
        ]
    );
}

#[test]
fn opens_a_done_and_a_cancelled_task_again_and_no_open_one() {
    assert_eq!(
        [TaskState::Done, TaskState::Cancelled, TaskState::Open]
            .map(|from| reopen(from).map_err(|e| e.to_string())),
        [
            Ok(TaskState::Open),
            Ok(TaskState::Open),
            Err("task cannot handle reopened while open".to_owned()),
        ]
    );
}

#[test]
fn opens_no_task_again_that_somebody_is_on_or_part_of_a_finished_one() {
    let [a, b, ..] = agents();
    let parent = "LK-1";
    let said = |state, parent_state| {
        let on = match state {
            TaskState::Open => vec![asgn(&b, "worker", None)],
            _ => Vec::new(),
        };
        let view = TaskView {
            state,
            ..open(on, Some(&a))
        };
        check_reopen(&view, Some((parent, parent_state))).map_err(|e| (e.refusal, e.message))
    };
    let conflict = |message: String| Err((Refusal::Conflict, message));
    assert_eq!(
        [
            said(TaskState::Done, TaskState::Open),
            said(TaskState::Open, TaskState::Open),
            said(TaskState::Done, TaskState::Cancelled),
            said(TaskState::Cancelled, TaskState::Done),
        ],
        [
            Ok(()),
            conflict(format!("the task is open, and {b} is on it")),
            conflict(format!(
                "it is part of task {parent}, which is cancelled: open that one again first"
            )),
            conflict(format!(
                "it is part of task {parent}, which is done: open that one again first"
            )),
        ]
    );
}

#[test]
fn gives_an_open_task_to_any_agent_not_on_it_in_any_role() {
    let [a, b, c, _] = agents();
    let view = open(vec![asgn(&a, "lead", None), asgn(&b, "worker", None)], None);
    let finished = TaskView {
        state: TaskState::Done,
        ..open(Vec::new(), None)
    };
    let said = [(&view, &b), (&view, &c), (&finished, &c)]
        .map(|(view, to)| check_grant(view, to).map_err(|e| e.to_string()));
    assert_eq!(
        said,
        [
            Err(format!("{b} is already assigned to the task")),
            Ok(()),
            Err("the task is done".to_owned()),
        ]
    );
}

/// What the invariants run: a grant, or the end of the active assignment at an index, as its
/// agent's close ends it.
#[derive(Debug, Clone)]
enum Command {
    Grant { agent: usize, role: &'static str },
    End { index: usize },
}

fn commands() -> impl Strategy<Value = Vec<Command>> {
    let grant = (
        0..4usize,
        prop::sample::select(vec!["lead", "worker", "reviewer"]),
    )
        .prop_map(|(agent, role)| Command::Grant { agent, role });
    let end = (0..=5usize).prop_map(|index| Command::End { index });
    prop::collection::vec(prop_oneof![3 => grant, 1 => end], 0..=30)
}

/// Applies each command the rules allow, as the daemon would, and returns every state seen.
fn run(list: &[Command]) -> Vec<Vec<ActiveAssignment>> {
    let agents = agents();
    let mut active: Vec<ActiveAssignment> = Vec::new();
    let mut seen = Vec::new();
    for command in list {
        match command {
            Command::Grant { agent, role: key } => {
                let agent = &agents[*agent];
                if check_grant(&open(active.clone(), None), agent).is_ok() {
                    active.push(asgn(agent, key, None));
                }
            }
            Command::End { index } if !active.is_empty() => {
                active.remove(index % active.len());
            }
            Command::End { .. } => {}
        }
        seen.push(active.clone());
    }
    seen
}

fn each_agent_once(active: &[ActiveAssignment]) -> bool {
    let mut agents: Vec<&AgentId> = active.iter().map(|a| &a.agent_id).collect();
    agents.sort_by_key(|a| a.as_str());
    agents.dedup();
    agents.len() == active.len()
}

proptest! {
    #[test]
    fn never_holds_one_agent_twice(list in commands()) {
        for active in run(&list) {
            prop_assert!(each_agent_once(&active));
        }
    }
}
