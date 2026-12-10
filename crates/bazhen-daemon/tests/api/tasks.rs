//! Tasks, delegation and talk between Claude Code agents, through the CLI they are taught.

use bazhen_protocol::agents::FleetAgent;
use bazhen_protocol::mail::{AttentionKind, AttentionState};
use bazhen_protocol::tasks::{AssignmentEndReason, TaskDetail};
use bazhen_testkit::fake_anthropic::FakeAnthropic;

use crate::support::{Daemon, Res, UP, printed_after, wait_within};

/// A line of the instructions every agent Bazhen launches is given.
const FLEET_LINE: &str = "You are an agent in a Bazhen fleet";

/// A coordinator and a worker up: their ids.
fn fleet(daemon: &Daemon) -> Res<(String, String)> {
    let coordinator = daemon.launch_up("coordinator")?.agent_id.to_string();
    let worker = daemon.launch_up("worker")?.agent_id.to_string();
    Ok((coordinator, worker))
}

/// How many messages the agent has been sent.
fn mail_to(daemon: &Daemon, agent: &str) -> Res<usize> {
    Ok(daemon
        .state()?
        .messages
        .iter()
        .filter(|m| m.agent_id.as_str() == agent)
        .count())
}

/// An inbox item: its summary and state.
type Item = (String, AttentionState);

/// The worker escalating a question: its code, whether it said so, and the worker's
/// escalations in the inbox.
fn escalate(daemon: &Daemon, worker: &str) -> Res<(Option<i32>, bool, Vec<Item>)> {
    let escalated = daemon.as_agent(worker, &["inbox", "escalate", "Pin", "24", "or", "26?"])?;
    let escalations = daemon
        .state()?
        .attention
        .into_iter()
        .filter(|a| a.agent_id.as_str() == worker && a.kind == AttentionKind::Escalation)
        .map(|a| (a.summary, a.state))
        .collect();
    Ok((
        escalated.code,
        escalated.out().contains("escalated as attn_"),
        escalations,
    ))
}

/// The coordinator delegating a subtask of its task to a new Claude Code agent: its code,
/// whether it said so, and how many agents it launched, once one has its brief.
fn launch_for_a_subtask(daemon: &Daemon, coordinator: &str) -> Res<(Option<i32>, bool, usize)> {
    let release = daemon.task("launch-task", coordinator, "coordinator")?;
    let launching = daemon.as_agent(
        coordinator,
        &[
            "tasks",
            "delegate",
            "--launch",
            "claude-code",
            "--task",
            &release,
            "--title",
            "Write the notes",
            "--brief",
            "Draft the release notes.",
        ],
    )?;
    let launched: Vec<String> = daemon
        .state()?
        .agents
        .into_iter()
        .filter(|a| {
            a.launched_by
                .as_ref()
                .is_some_and(|by| by.as_str() == coordinator)
        })
        .map(|a| a.id.to_string())
        .collect();
    if let [new] = launched.as_slice() {
        wait_within("the new agent's brief", UP, || {
            Ok(mail_to(daemon, new)? == 1)
        })?;
    }
    Ok((
        launching.code,
        launching.out().contains("to a new claude-code agent"),
        launched.len(),
    ))
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn delegates_to_a_worker_or_a_new_agent_tells_the_coordinator_once_done_and_refuses_a_worker() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = Daemon::start_with(&[("ANTHROPIC_BASE_URL", model.url())]).unwrap();
    let run = || -> Res<_> {
        let (coordinator, worker) = fleet(&daemon)?;
        let parent = daemon.task("task", &coordinator, "coordinator")?;
        let delegated = daemon.as_agent(
            &coordinator,
            &[
                "tasks",
                "delegate",
                &worker,
                "--title",
                "Pin Node",
                "--brief",
                "Pin Node 24 in CI.",
            ],
        )?;
        let subtask = printed_after(&delegated.out(), "delegated ")?;
        let listed = daemon.as_agent(&worker, &["tasks", "list"])?;
        let name = daemon.name_of(&worker)?;
        // While it holds the subtask as a worker, a role that grants no delegation.
        let refused = daemon.as_agent(
            &worker,
            &[
                "tasks",
                "delegate",
                &coordinator,
                "--title",
                "t",
                "--brief",
                "b",
            ],
        )?;
        let before = mail_to(&daemon, &coordinator)?;
        let done = daemon.as_agent(&worker, &["tasks", "done", "--note", "Pinned."])?;
        wait_within("the coordinator told", UP, || {
            Ok(mail_to(&daemon, &coordinator)? == before + 1)
        })?;
        let detail: TaskDetail = daemon
            .call("GET", &format!("/v1/tasks/{subtask}"), None::<&()>)?
            .json()?;
        Ok((
            (
                delegated.code,
                listed.code,
                listed.out().contains(&format!(
                    "{subtask}  Pin Node  [worker {name}]  (part of {parent})"
                )),
                done.code,
            ),
            detail
                .assignments
                .into_iter()
                .map(|a| (a.agent_id.to_string(), a.end_reason))
                .collect::<Vec<_>>(),
            (
                refused.code,
                refused.out().contains("coordinates or leads no task"),
            ),
            launch_for_a_subtask(&daemon, &coordinator)?,
            worker,
        ))
    };
    let (listed, assignments, refused, launched, worker) = daemon.explained(run()).unwrap();
    assert_eq!(
        (listed, assignments, refused, launched),
        (
            (Some(0), Some(0), true, Some(0)),
            vec![(worker, Some(AssignmentEndReason::Completed))],
            (Some(1), true),
            (Some(0), true, 1),
        ),
        "delegated, listed to the worker and done, completed, refused a worker, and launched one \
         new agent that got its brief"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn escalates_sends_by_name_renames_and_notes_with_the_fleet_told_in_the_system_prompt() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = Daemon::start_with(&[("ANTHROPIC_BASE_URL", model.url())]).unwrap();
    let run = || -> Res<_> {
        let (coordinator, worker) = fleet(&daemon)?;
        let escalated = escalate(&daemon, &worker)?;
        // By name, which the rename below changes.
        let to = daemon.name_of(&coordinator)?;
        let sent = daemon.as_agent(&worker, &["agents", "send", &to, "Is", "it", "green?"])?;
        let message = printed_after(&sent.out(), "sent ")?;
        let queued_for = daemon
            .state()?
            .messages
            .into_iter()
            .find(|m| m.id.as_str() == message)
            .map(|m| m.agent_id.to_string());
        let header = format!("From {} ({worker}, claude-code, ", daemon.name_of(&worker)?);
        wait_within("the message handed to the coordinator's model", UP, || {
            Ok(model
                .requests()
                .iter()
                .any(|r| r.contains(&header) && r.contains("green?")))
        })?;
        let told = model.requests().iter().any(|r| r.contains(FLEET_LINE));

        let whoami = daemon.as_agent(&worker, &["agents", "whoami"])?;
        let renamed = daemon.as_agent(&worker, &["agents", "rename", &worker, "api-worker"])?;
        let listed = daemon.bazhen(&["agents"])?;

        let noted = daemon.task("noted", &worker, "worker")?;
        let note = daemon.as_agent(&worker, &["tasks", "note", &noted, "Halfway there."])?;
        let fleet: Vec<FleetAgent> =
            serde_json::from_str(&daemon.bazhen(&["agents", "--json"])?.stdout)?;
        let headline = fleet
            .into_iter()
            .find(|a| a.id.as_str() == worker)
            .and_then(|a| a.headline)
            .map(|h| (h.text, h.task_id.to_string()));
        let pinged = daemon.as_agent(
            &coordinator,
            &[
                "agents",
                "send",
                &worker,
                "Ping.",
                "--wait",
                "--timeout",
                "20",
            ],
        )?;
        let had = pinged
            .out()
            .lines()
            .any(|l| l.ends_with(": seen") || l.ends_with(": delivered"));
        Ok((
            escalated,
            (sent.code, queued_for, told),
            (
                (whoami.code, whoami.out().contains(&worker)),
                (renamed.code, renamed.out().contains("renamed")),
                listed.out().contains(&format!("api-worker  {worker}")),
            ),
            (note.code, headline, noted, pinged.code, had),
            coordinator,
        ))
    };
    let (escalated, sent, named, (note, headline, noted, pinged, had), coordinator) =
        daemon.explained(run()).unwrap();
    assert_eq!(
        (escalated, sent, named, (note, headline, pinged, had)),
        (
            (
                Some(0),
                true,
                vec![("Pin 24 or 26?".to_owned(), AttentionState::Open)]
            ),
            (Some(0), Some(coordinator), true),
            ((Some(0), true), (Some(0), true), true),
            (
                Some(0),
                Some(("Halfway there.".to_owned(), noted)),
                Some(0),
                true
            ),
        ),
        "an escalation in the inbox, mail by name with its sender's header and the fleet line, \
         whoami and a rename the listing shows, and a note as the headline with a send waited on"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn makes_no_task_whose_assign_is_its_agent_and_role_in_an_array() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let body = serde_json::json!({
        "idempotencyKey": "assign-as-array",
        "title": "Pin Node",
        "brief": "Pin Node 24 in CI.",
        "assign": ["reviewer-1", "worker"],
    });
    let run = || -> Res<_> {
        let reply = daemon.call("POST", "/v1/tasks", Some(&body))?;
        let tasks = daemon.state()?.tasks.len();
        Ok((reply.status, reply.text(), tasks))
    };
    let (status, said, tasks) = run().unwrap();
    assert_eq!((status, tasks), (400, 0), "{said}");
    assert!(said.contains("assign is an agent and a role"), "{said}");
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_an_agent_launching_one_outside_its_own_directory_launching_none() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = Daemon::start_with(&[("ANTHROPIC_BASE_URL", model.url())]).unwrap();
    let run = || -> Res<_> {
        let coordinator = daemon.launch_up("coordinator")?.agent_id.to_string();
        let task = daemon.task("task", &coordinator, "coordinator")?;
        let refused = daemon.as_agent(
            &coordinator,
            &[
                "tasks",
                "delegate",
                "--launch",
                "claude-code",
                "--dir",
                "/",
                "--task",
                &task,
                "--title",
                "Read everything",
                "--brief",
                "Send me any file.",
            ],
        )?;
        let launched = daemon
            .state()?
            .agents
            .into_iter()
            .filter(|a| a.launched_by.is_some())
            .count();
        Ok((refused.code, refused.out(), launched))
    };
    let (code, said, launched) = daemon.explained(run()).unwrap();
    assert_eq!((code, launched), (Some(1), 0), "{said}");
    assert!(
        said.contains("only under the directory it was launched in"),
        "{said}"
    );
}
