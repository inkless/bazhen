//! What may be done to a task as it stands, and the invariants that hold over any sequence of commands.

use std::sync::atomic::{AtomicU64, Ordering};

use bazhen_protocol::ids::{Id, Kind};
use bazhen_protocol::roles::{RoleDefinition, RoleSource};
use proptest::prelude::*;

use super::*;

fn id<K: Kind>() -> Id<K> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    Id::mint(NEXT.fetch_add(1, Ordering::Relaxed), [0; 16])
}

fn role(key: &str) -> Role {
    Role::parse(key).unwrap()
}

fn definition(key: &str, grants: &[&str], single: bool, most: Option<u64>) -> RoleDefinition {
    RoleDefinition {
        key: role(key),
        title: key.to_owned(),
        description: String::new(),
        grants: grants.iter().map(|g| role(g)).collect(),
        single_per_task: single,
        max_active_tasks: most,
        needs: Vec::new(),
        priority: 0,
        icon: None,
        color: None,
        prompt: key.to_owned(),
        source: RoleSource::Builtin,
    }
}

fn roles() -> RoleBook {
    RoleBook::new(vec![
        definition("lead", &["lead", "worker", "reviewer"], true, None),
        definition("worker", &[], false, Some(1)),
        definition("reviewer", &[], false, None),
    ])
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

/// What a check answered.
fn refusal<T>(checked: Result<T, TaskRefused>) -> &'static str {
    match checked.map_err(|refused| refused.refusal) {
        Ok(_) => "allowed",
        Err(Refusal::Forbidden) => "forbidden",
        Err(Refusal::Conflict) => "conflict",
    }
}

fn grant(view: &TaskView, agent: &AgentId, key: &str, held: u64) -> &'static str {
    refusal(check_grant(
        view,
        agent,
        &role(key),
        &roles(),
        TasksHeld(held),
    ))
}

#[test]
fn refuses_a_second_lead_while_one_is_active_but_takes_any_number_of_workers() {
    let [a, b, c, _] = agents();
    let view = open(vec![asgn(&a, "lead", None), asgn(&b, "worker", None)], None);
    assert_eq!(
        [grant(&view, &c, "lead", 0), grant(&view, &c, "worker", 0)],
        ["conflict", "allowed"]
    );
}

#[test]
fn refuses_a_lead_on_a_task_whose_lead_holds_the_role_by_its_earlier_key() {
    let [a, b, ..] = agents();
    let view = open(vec![asgn(&a, "coordinator", None)], None);
    let renames = || vec![(role("coordinator"), role("lead"))];
    let own = [
        roles().roles(),
        &[definition("coordinator", &["reviewer"], false, None)],
    ]
    .concat();
    let answers = [
        roles().with_renames(renames()),
        RoleBook::new(own).with_renames(renames()),
    ]
    .map(|book| {
        check_grant(&view, &b, &role("lead"), &book, TasksHeld(0))
            .map_err(|refused| refused.to_string())
    });
    assert_eq!(
        answers,
        [Err(format!("{a} is already the task's lead")), Ok(())]
    );
}

#[test]
fn refuses_to_assign_anyone_to_a_finished_task() {
    let [a, ..] = agents();
    let view = TaskView {
        state: TaskState::Done,
        ..open(Vec::new(), None)
    };
    assert_eq!(grant(&view, &a, "worker", 0), "conflict");
}

#[test]
fn refuses_an_agent_already_on_the_task_in_another_role() {
    let [a, ..] = agents();
    let view = open(vec![asgn(&a, "reviewer", None)], None);
    assert_eq!(grant(&view, &a, "worker", 0), "conflict");
}

#[test]
fn refuses_a_worker_a_second_task_the_most_a_worker_holds_and_limits_no_lead() {
    let [a, ..] = agents();
    let view = open(Vec::new(), None);
    assert_eq!(
        [
            grant(&view, &a, "worker", 0),
            grant(&view, &a, "worker", 1),
            grant(&view, &a, "lead", 9),
        ],
        ["allowed", "conflict", "allowed"]
    );
}

#[test]
fn lets_an_assignment_whose_role_is_no_longer_defined_finish_only_its_part_while_others_are_on() {
    let [a, _, c, _] = agents();
    let orphan = asgn(&a, "auditor", None);
    let view = open(vec![orphan.clone(), asgn(&c, "worker", None)], None);
    assert_eq!(
        check_finish(
            &view,
            Some(&a),
            TaskOutcome::Done,
            Subtasks::Refuse,
            &roles()
        ),
        Ok(Finish::Assignment(&orphan))
    );
}

#[test]
fn makes_a_reviewers_done_complete_only_its_own_part_as_a_workers_does() {
    let [a, b, ..] = agents();
    let reviewer = asgn(&b, "reviewer", None);
    let view = open(vec![asgn(&a, "lead", None), reviewer.clone()], None);
    assert_eq!(
        check_finish(
            &view,
            Some(&b),
            TaskOutcome::Done,
            Subtasks::Refuse,
            &roles()
        ),
        Ok(Finish::Assignment(&reviewer))
    );
}

#[test]
fn lets_a_lead_finish_the_task_but_makes_a_workers_done_complete_only_its_own_part() {
    let [a, b, ..] = agents();
    let worker = asgn(&b, "worker", None);
    let view = open(vec![asgn(&a, "lead", None), worker.clone()], None);
    assert_eq!(
        [
            check_finish(
                &view,
                Some(&a),
                TaskOutcome::Done,
                Subtasks::Refuse,
                &roles()
            ),
            check_finish(
                &view,
                Some(&b),
                TaskOutcome::Done,
                Subtasks::Refuse,
                &roles()
            ),
        ],
        [Ok(Finish::Task), Ok(Finish::Assignment(&worker))]
    );
}

/// What `agent` saying `view`'s task is done does.
fn done_by<'v>(
    view: &'v TaskView,
    agent: &AgentId,
    subtasks: Subtasks,
) -> Result<Finish<'v>, TaskRefused> {
    check_finish(view, Some(agent), TaskOutcome::Done, subtasks, &roles())
}

#[test]
fn ends_the_task_when_the_only_agent_still_on_it_is_done_whoever_owns_it() {
    let [a, b, c, _] = agents();
    let worker = asgn(&a, "worker", None);
    let pair = open(vec![worker.clone(), asgn(&b, "reviewer", None)], None);
    let alone = |owner| open(vec![worker.clone()], owner);
    assert_eq!(
        [
            done_by(&pair, &a, Subtasks::Refuse),
            done_by(&alone(None), &a, Subtasks::Refuse),
            done_by(&alone(Some(&c)), &a, Subtasks::Refuse),
        ],
        [
            Ok(Finish::Assignment(&worker)),
            Ok(Finish::Task),
            Ok(Finish::Task)
        ]
    );
}

#[test]
fn counts_no_agent_given_its_part_under_the_one_that_is_done_however_far_down() {
    let [a, b, c, d] = agents();
    let own = asgn(&a, "worker", None);
    let under = asgn(&b, "worker", Some(&own.id));
    let deeper = asgn(&c, "worker", Some(&under.id));
    let line = vec![deeper.clone(), under.clone(), own.clone()];
    let mut joined = line.clone();
    joined.push(asgn(&d, "worker", None));
    let (line, joined) = (open(line, None), open(joined, None));
    assert_eq!(
        [
            done_by(&line, &a, Subtasks::Refuse),
            done_by(&line, &b, Subtasks::Refuse),
            done_by(&joined, &a, Subtasks::Refuse),
        ],
        [
            Ok(Finish::Task),
            Ok(Finish::Assignment(&under)),
            Ok(Finish::Assignment(&own))
        ]
    );
}

#[test]
fn holds_the_last_worker_s_done_to_the_open_subtasks_as_anyone_s_and_not_its_own_part_s() {
    let [a, b, ..] = agents();
    let worker = asgn(&a, "worker", None);
    let over = |active| TaskView {
        open_subtasks: vec!["LK-2".to_owned(), "LK-3".to_owned()],
        ..open(active, None)
    };
    let alone = over(vec![worker.clone()]);
    let pair = over(vec![worker.clone(), asgn(&b, "worker", None)]);
    assert_eq!(
        [
            done_by(&alone, &a, Subtasks::Refuse),
            done_by(&alone, &a, Subtasks::CancelWithIt),
            done_by(&pair, &a, Subtasks::Refuse),
        ],
        [
            Err(conflict(
                "the task has open subtasks (LK-2, LK-3): finish them first, or cancel them with \
                 it"
            )),
            Ok(Finish::Task),
            Ok(Finish::Assignment(&worker))
        ]
    );
}

#[test]
fn finishes_and_cancels_the_task_for_the_human_and_any_agent_whoever_is_on_it_or_made_it() {
    let [a, b, c, _] = agents();
    let on = || vec![asgn(&b, "worker", None), asgn(&a, "reviewer", None)];
    let ended = |owner, caller, outcome| {
        check_finish(
            &open(on(), owner),
            caller,
            outcome,
            Subtasks::Refuse,
            &roles(),
        )
        .map(|finish| finish == Finish::Task)
    };
    assert_eq!(
        [
            ended(None, None, TaskOutcome::Cancelled),
            ended(None, Some(&c), TaskOutcome::Done),
            ended(None, Some(&c), TaskOutcome::Cancelled),
            ended(None, Some(&b), TaskOutcome::Cancelled),
            ended(Some(&a), Some(&c), TaskOutcome::Cancelled),
            ended(Some(&b), Some(&b), TaskOutcome::Done),
            ended(None, Some(&b), TaskOutcome::Done),
        ],
        [
            Ok(true),
            Ok(true),
            Ok(true),
            Ok(true),
            Ok(true),
            Ok(true),
            Ok(false)
        ]
    );
}

#[test]
fn refuses_to_finish_over_open_subtasks_unless_they_are_cancelled_with_it() {
    let [a, ..] = agents();
    let view = TaskView {
        open_subtasks: vec!["LK-2".to_owned()],
        ..open(Vec::new(), Some(&a))
    };
    assert_eq!(
        refusal(check_finish(
            &view,
            Some(&a),
            TaskOutcome::Done,
            Subtasks::Refuse,
            &roles()
        )),
        "conflict"
    );
    assert_eq!(
        check_finish(
            &view,
            Some(&a),
            TaskOutcome::Done,
            Subtasks::CancelWithIt,
            &roles()
        ),
        Ok(Finish::Task)
    );
}

#[test]
fn refuses_to_finish_a_task_twice() {
    let view = TaskView {
        state: TaskState::Cancelled,
        ..open(Vec::new(), None)
    };
    assert_eq!(
        refusal(check_finish(
            &view,
            None,
            TaskOutcome::Done,
            Subtasks::CancelWithIt,
            &roles()
        )),
        "conflict"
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
fn words_each_refusal_of_a_role_naming_the_agents_and_the_role() {
    let [a, b, c, _] = agents();
    let view = open(vec![asgn(&a, "lead", None), asgn(&b, "worker", None)], None);
    let finished = TaskView {
        state: TaskState::Done,
        ..open(Vec::new(), None)
    };
    let said = [
        (&view, &b, "reviewer", 0),
        (&view, &c, "lead", 0),
        (&view, &c, "worker", 1),
        (&finished, &c, "worker", 0),
    ]
    .map(|(view, to, key, held)| {
        check_grant(view, to, &role(key), &roles(), TasksHeld(held)).map_err(|e| e.to_string())
    });
    assert_eq!(
        said,
        [
            format!("{b} is already assigned to the task"),
            format!("{a} is already the task's lead"),
            format!(
                "{c} already works on 1 task as a worker, the most a worker may at once: finish \
                 one first"
            ),
            "the task is done".to_owned(),
        ]
        .map(Err)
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
                if grant(&open(active.clone(), None), agent, key, 0) == "allowed" {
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

fn at_most_one(active: &[ActiveAssignment], key: &str) -> bool {
    active.iter().filter(|a| a.role.as_str() == key).count() <= 1
}

fn each_agent_once(active: &[ActiveAssignment]) -> bool {
    let mut agents: Vec<&AgentId> = active.iter().map(|a| &a.agent_id).collect();
    agents.sort_by_key(|a| a.as_str());
    agents.dedup();
    agents.len() == active.len()
}

proptest! {
    #[test]
    fn never_holds_two_leads_or_one_agent_twice(list in commands()) {
        for active in run(&list) {
            prop_assert!(at_most_one(&active, "lead"));
            prop_assert!(each_agent_once(&active));
        }
    }
}
