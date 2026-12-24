//! What a launched Codex agent is told about the fleet, and what it can do in it when its launch
//! names no permission mode.

use bazhen_protocol::mail::{AgentMessagesResponse, MessageSender};
use bazhen_protocol::tasks::{AssignmentEndReason, TaskDetail};
use bazhen_testkit::fake_responses::FakeResponses;
use serde_json::json;

use crate::support::{Daemon, Res, UP, wait_within};

/// A line of the instructions every agent Bazhen launches is given.
const FLEET_LINE: &str = "You are an agent in a Bazhen fleet";

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn tells_codex_about_the_fleet_in_its_threads_first_item() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let daemon = Daemon::codex_on(&model, "").unwrap();
    let run = || -> Res<()> {
        let launched = daemon.launch_codex("codex", None)?;
        daemon.mail(launched.agent_id.as_str(), "hello", "Say hello.")?;
        wait_within("the fleet's instructions sent to the model", UP, || {
            Ok(model.requests().iter().any(|r| r.contains(FLEET_LINE)))
        })
    };
    daemon.explained(run()).unwrap();
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn codex_agents_launched_in_no_mode_message_each_other_hand_a_task_on_and_finish_it_unasked() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let daemon = Daemon::codex_on(&model, "").unwrap();
    let run = || -> Res<_> {
        let lead = daemon.launch_codex("lead", None)?;
        let worker = daemon.launch_codex("worker", None)?;
        let (from, to) = (lead.agent_id.as_str(), worker.agent_id.as_str());

        let greeting = json!({ "agent": to, "text": "Is it green?" });
        let sent = daemon.called_with(&model, &lead, "agents_send", &greeting)?;
        let path = format!("/v1/agents/{to}/messages");
        let mail: AgentMessagesResponse = daemon.call("GET", &path, None::<&()>)?.json()?;
        let arrived = mail.messages.iter().any(|m| {
            m.text == "Is it green?"
                && matches!(&m.sender, MessageSender::Agent { agent_id } if agent_id.as_str() == from)
        });

        let task = json!({ "title": "Pin Node", "brief": "Pin Node 24 in CI.", "assign": to });
        let made = daemon.called_with(&model, &lead, "tasks_create", &task)?;
        let detail = |id: &str| -> Res<TaskDetail> {
            daemon
                .call("GET", &format!("/v1/tasks/{id}"), None::<&()>)?
                .json()
        };
        let id = daemon
            .state()?
            .tasks
            .iter()
            .find(|t| t.title == "Pin Node")
            .map(|t| t.id.to_string());
        let handed = id.as_deref().map(detail).transpose()?.is_some_and(|t| {
            t.owner_agent_id.is_some_and(|owner| owner.as_str() == from)
                && matches!(t.assignments.as_slice(), [a] if a.agent_id.as_str() == to)
        });

        let done = json!({ "task": id.as_deref().unwrap_or("none"), "note": "Pinned." });
        let finished = daemon.called_with(&model, &worker, "tasks_done", &done)?;
        let ended = id.as_deref().map(detail).transpose()?.is_some_and(|t| {
            t.assignments
                .iter()
                .any(|a| a.end_reason == Some(AssignmentEndReason::TaskFinished))
        });
        Ok([
            ("agents_send", arrived, sent),
            ("tasks_create", handed, made),
            ("tasks_done", ended, finished),
        ])
    };
    let seen = daemon.explained(run()).unwrap();
    assert_eq!(
        seen.each_ref()
            .map(|(tool, worked, (_, asked))| (*tool, *worked, *asked)),
        [
            ("agents_send", true, false),
            ("tasks_create", true, false),
            ("tasks_done", true, false),
        ],
        "(tool, whether the daemon took it, whether the human was asked): the worker holds the \
         lead's message, then its task, then has finished it: {seen:?}"
    );
}
