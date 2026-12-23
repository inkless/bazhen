//! The `bazhen mcp` helpers Codex's shared app-server runs, one for each thread it has loaded:
//! which are left once an agent is off its thread.

use std::time::Duration;

use bazhen_holder_proto::body::Signal;
use bazhen_protocol::agents::{AgentState, LaunchAgentResponse};
use bazhen_protocol::mail::MailboxState;
use bazhen_testkit::fake_responses::FakeResponses;
use serde_json::json;

use crate::support::{Daemon, Res, UP, terminal, wait_within};

/// The longest a helper may take to go: well past Codex's unload delay below, and short enough that
/// a thread never let go fails the test inside falsify's limit, four times its usual run.
const GOES: Duration = Duration::from_secs(15);

/// A daemon whose Codex unloads a thread 2 s after it is idle with nobody subscribed, not its 60.
fn unloading_soon(model: &FakeResponses) -> Res<Daemon> {
    let daemon = Daemon::codex_on(model, "")?;
    daemon.edit_codex_config(|config| format!("thread_unload_delay_secs = 2\n{config}"))?;
    Ok(daemon)
}

/// Launches a Codex agent and has it use a tool, so its helper runs.
fn helped(daemon: &Daemon, model: &FakeResponses, key: &str) -> Res<LaunchAgentResponse> {
    let launched = daemon.launch_codex_in(key, "auto")?;
    daemon.called(model, &launched, "agents_whoami")?;
    daemon.mcp_helper(launched.agent_id.as_str())?;
    Ok(launched)
}

/// Waits until the agent's helper `pid` is gone.
fn helper_ends(daemon: &Daemon, agent: &str, pid: &str) -> Res<()> {
    wait_within(&format!("helper {pid} of {agent} gone"), GOES, || {
        Ok(!daemon.mcp_helpers(agent)?.iter().any(|left| left == pid))
    })
    .map_err(|e| {
        let loaded = daemon.codex_request("thread/loaded/list", &json!({}));
        format!("{e}, with loaded {loaded:?}").into()
    })
}

fn close(daemon: &Daemon, agent: &str) -> Res<()> {
    let generation = daemon.shown_agent(agent)?.generation.unwrap_or_default();
    let key = format!("close {agent}");
    match daemon.agent_verb(agent, "close", &key, json!({ "generation": generation }))? {
        200 => Ok(()),
        status => Err(format!("closing {agent} answered {status}").into()),
    }
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn ends_the_helper_of_a_codex_agent_closed_or_exited_and_keeps_a_running_ones() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let daemon = unloading_soon(&model).unwrap();
    let run = || -> Res<_> {
        let stays = helped(&daemon, &model, "stays")?;
        let ending = helped(&daemon, &model, "ending")?;
        let exits = helped(&daemon, &model, "exits")?;
        let before = daemon.mcp_helper(stays.agent_id.as_str())?;
        let closed = daemon.mcp_helper(ending.agent_id.as_str())?;
        let exited = daemon.mcp_helper(exits.agent_id.as_str())?;
        close(&daemon, ending.agent_id.as_str())?;
        helper_ends(&daemon, ending.agent_id.as_str(), &closed)?;
        daemon.signal_agent(exits.agent_id.as_str(), Signal::Sigkill)?;
        daemon.agent_becomes(exits.agent_id.as_str(), AgentState::Exited)?;
        helper_ends(&daemon, exits.agent_id.as_str(), &exited)?;
        Ok((before, daemon.mcp_helper(stays.agent_id.as_str())?))
    };
    let result = run();
    let (before, after) = daemon.explained(result).unwrap();
    assert_eq!(before, after, "the running agent's helper is the same one");
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn ends_the_helper_of_the_thread_a_new_left() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let daemon = unloading_soon(&model).unwrap();
    let run = || -> Res<()> {
        let launched = helped(&daemon, &model, "moves")?;
        let agent = launched.agent_id.as_str();
        let thread = || -> Res<String> {
            let bound = daemon.shown_agent(agent)?.external_ref;
            Ok(bound.ok_or("no thread bound")?.id)
        };
        let before = thread()?;
        let old = daemon.mcp_helper(agent)?;
        daemon.prompt(&launched, "/new")?;
        daemon.on_another_thread(&terminal(&launched)?, &before)?;
        daemon.prompt(&launched, "hello after /new")?;
        wait_within("the agent bound to its new thread", UP, || {
            Ok(thread()? != before)
        })?;
        helper_ends(&daemon, agent, &old)
    };
    let result = run();
    daemon.explained(result).unwrap();
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn gives_an_agent_respawned_on_an_unloaded_thread_its_mail_and_its_tools() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let daemon = unloading_soon(&model).unwrap();
    let run = || -> Res<_> {
        let launched = helped(&daemon, &model, "returns")?;
        let agent = launched.agent_id.as_str();
        let helper = daemon.mcp_helper(agent)?;
        daemon.signal_agent(agent, Signal::Sigkill)?;
        daemon.agent_becomes(agent, AgentState::Exited)?;
        helper_ends(&daemon, agent, &helper)?;
        let mail = daemon.mail(agent, "for when you are back", "kept?")?;
        let generation = daemon.shown_agent(agent)?.generation.unwrap_or_default();
        let again = json!({ "generation": generation });
        let status = daemon.agent_verb(agent, "respawn", "respawn returns", again)?;
        wait_within("its mail delivered", UP, || {
            let messages = daemon.state()?.messages;
            let sent = messages.iter().find(|m| m.id.as_str() == mail);
            Ok(sent.is_some_and(|m| m.state == MailboxState::Delivered))
        })?;
        daemon.called(&model, &launched, "agents_whoami")?;
        daemon.mcp_helper(agent)?;
        Ok(status)
    };
    let result = run();
    assert_eq!(daemon.explained(result).unwrap(), 200);
}
