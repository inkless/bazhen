//! What a launched Codex agent is told about the fleet, and what it can do in it when its launch
//! names no permission mode.

use bazhen_protocol::mail::{AgentMessagesResponse, MessageSender};
use bazhen_protocol::tasks::AssignmentEndReason;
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
fn codex_agents_launched_in_no_mode_start_one_another_on_a_task_message_and_finish_it_unasked() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let daemon = Daemon::codex_on(&model, "").unwrap();
    let run = || -> Res<_> {
        let lead = daemon.launch_codex("lead", None)?;
        let from = lead.agent_id.as_str();

        let task = json!({ "title": "Pin Node", "brief": "Pin Node 24 in CI.", "launch": "codex" });
        let made = daemon.called_with(&model, &lead, "tasks_create", &task)?;
        let tasks = daemon.state()?.tasks;
        let id = tasks
            .iter()
            .find(|t| t.title == "Pin Node")
            .map(|t| t.id.to_string())
            .ok_or_else(|| format!("no task was made: {made:?}"))?;
        let part = daemon.on_its_agent(&id, "codex")?;
        let to = part.id();
        let detail = daemon.task_detail(&id)?;
        let handed = detail
            .owner_agent_id
            .is_some_and(|owner| owner.as_str() == from)
            && to != from
            && daemon
                .shown_agent(to)?
                .launched_by
                .is_some_and(|by| by.as_str() == from);

        let greeting = json!({ "agent": to, "text": "Is it green?" });
        let sent = daemon.called_with(&model, &lead, "agents_send", &greeting)?;
        let path = format!("/v1/agents/{to}/messages");
        let mail: AgentMessagesResponse = daemon.call("GET", &path, None::<&()>)?.json()?;
        let arrived = mail.messages.iter().any(|m| {
            m.text == "Is it green?"
                && matches!(&m.sender, MessageSender::Agent { agent_id } if agent_id.as_str() == from)
        });

        let done = json!({ "task": id, "note": "Pinned." });
        let finished = daemon.called_with(&model, &part.agent, "tasks_done", &done)?;
        let ended = daemon
            .task_detail(&id)?
            .assignments
            .iter()
            .any(|a| a.end_reason == Some(AssignmentEndReason::TaskFinished));
        Ok([
            ("tasks_create", handed, made),
            ("agents_send", arrived, sent),
            ("tasks_done", ended, finished),
        ])
    };
    let seen = daemon.explained(run()).unwrap();
    assert_eq!(
        seen.each_ref()
            .map(|(tool, worked, (_, asked))| (*tool, *worked, *asked)),
        [
            ("tasks_create", true, false),
            ("agents_send", true, false),
            ("tasks_done", true, false),
        ],
        "(tool, whether the daemon took it, whether the human was asked): the lead's task is on an \
         agent launched for it, which holds the lead's message, then has finished it: {seen:?}"
    );
}
