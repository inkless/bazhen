//! The `bazhen mcp` helpers Codex's shared app-server runs, one for each thread it has loaded:
//! which are left once an agent is off its thread.

use std::path::PathBuf;
use std::time::Duration;

use bazhen_holder_proto::body::Signal;
use bazhen_protocol::agents::{AgentState, LaunchAgentResponse};
use bazhen_protocol::mail::MailboxState;
use bazhen_testkit::fake_responses::FakeResponses;
use serde_json::{Value, json};

use crate::support::{Daemon, Res, UP, requests_on, terminal, wait_within};

/// The longest a helper may take to go: well past Codex's unload delay below, and short enough that
/// a thread never let go fails the test inside falsify's limit, four times its usual run.
const GOES: Duration = Duration::from_secs(15);

/// The longest mail may take to reach an agent that is up, short for the same reason.
const REACHES: Duration = Duration::from_secs(12);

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
        // Codex keeps a thread left during its turn, on purpose, for as long as its TUI is up.
        daemon.tui_ends_turn(&launched, "[[fake:mcp:agents_whoami]]")?;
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

/// Each time one of `bodies` is in what the model was last sent on `thread`, in order.
fn seen_by<const N: usize>(
    model: &FakeResponses,
    thread: &str,
    bodies: [&str; N],
) -> Res<Vec<String>> {
    // A title Codex asks for can be the latest request of all.
    let last = requests_on(model, thread).pop();
    let last: Value = serde_json::from_str(&last.unwrap_or_default())?;
    // The model's replies repeat what they answer: only what it was sent counts.
    let sent: String = last
        .get("input")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|item| item.get("role").is_some_and(|role| role == "user"))
        .map(Value::to_string)
        .collect();
    let mut seen: Vec<_> = bodies
        .iter()
        .flat_map(|body| sent.match_indices(body))
        .collect();
    seen.sort_unstable();
    Ok(seen.into_iter().map(|(_, body)| body.to_owned()).collect())
}

/// Mail sent just before an exit, and as Codex unloads the thread after it, when it answers for the
/// thread no more once it is sent any.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn delivers_the_mail_sent_around_an_exit_once_each_and_in_order_after_a_respawn() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let daemon = unloading_soon(&model).unwrap();
    let bodies = ["mail-before-it", "mail-first-after", "mail-second-after"];
    let run = || -> Res<_> {
        let launched = helped(&daemon, &model, "around")?;
        let agent = launched.agent_id.as_str();
        let helper = daemon.mcp_helper(agent)?;
        let before = daemon.mail(agent, "m-0", bodies[0])?;
        daemon.signal_agent(agent, Signal::Sigkill)?;
        daemon.agent_becomes(agent, AgentState::Exited)?;
        helper_ends(&daemon, agent, &helper)?;
        let first = daemon.mail(agent, "m-1", bodies[1])?;
        let second = daemon.mail(agent, "m-2", bodies[2])?;
        let generation = daemon.shown_agent(agent)?.generation.unwrap_or_default();
        let again = json!({ "generation": generation });
        let status = daemon.agent_verb(agent, "respawn", "respawn around", again)?;
        for sent in [&before, &first, &second] {
            daemon.message_becomes(sent, MailboxState::Delivered, UP)?;
        }
        daemon.called(&model, &launched, "agents_whoami")?;
        let seen = seen_by(&model, &daemon.session_of(agent)?, bodies)?;
        Ok((status, seen))
    };
    let result = run();
    let expected = bodies.map(str::to_owned).to_vec();
    assert_eq!(daemon.explained(result).unwrap(), (200, expected));
}

/// The daemon ends the turn an ended agent leaves running, and Codex then holds the mail queued
/// before and after that until something has it go on. The turn would outlast the wait for the
/// mail, were it left to run.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn delivers_the_mail_sent_around_an_exit_that_cut_a_turn_short() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let daemon = unloading_soon(&model).unwrap();
    let run = || -> Res<_> {
        let launched = helped(&daemon, &model, "cut")?;
        let agent = launched.agent_id.as_str();
        let helper = daemon.mcp_helper(agent)?;
        daemon.mail(agent, "m-0", "mail-cut-short [[fake:slow:45000]]")?;
        // Not any request more: the title Codex asks for with the first prompt can still be to come.
        wait_within("the turn that is cut short", UP, || {
            Ok(model
                .requests()
                .iter()
                .any(|r| r.contains("mail-cut-short")))
        })?;
        let during = daemon.mail(agent, "m-1", "mail-during-the-turn")?;
        daemon.message_becomes(&during, MailboxState::QueuedInCodex, UP)?;
        daemon.signal_agent(agent, Signal::Sigkill)?;
        daemon.agent_becomes(agent, AgentState::Exited)?;
        helper_ends(&daemon, agent, &helper)?;
        let after = daemon.mail(agent, "m-2", "mail-after-the-exit")?;
        let generation = daemon.shown_agent(agent)?.generation.unwrap_or_default();
        let again = json!({ "generation": generation });
        let status = daemon.agent_verb(agent, "respawn", "respawn cut", again)?;
        daemon.agent_becomes(agent, AgentState::Running)?;
        for sent in [&during, &after] {
            daemon.message_becomes(sent, MailboxState::Delivered, REACHES)?;
        }
        Ok(status)
    };
    let result = run();
    assert_eq!(daemon.explained(result).unwrap(), 200);
}

/// Codex takes the message once Bazhen has let go of the thread, as another client has it start its
/// queue, so nobody tells Bazhen of that turn.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn shows_mail_a_turn_took_while_its_agent_was_exited_as_delivered_after_a_respawn() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let daemon = unloading_soon(&model).unwrap();
    let run = || -> Res<_> {
        let launched = helped(&daemon, &model, "unseen")?;
        let agent = launched.agent_id.as_str();
        let helper = daemon.mcp_helper(agent)?;
        daemon.mail(agent, "m-0", "mail-cut-short [[fake:slow:45000]]")?;
        // Not any request more: the title Codex asks for with the first prompt can still be to come.
        wait_within("the turn that is cut short", UP, || {
            Ok(model
                .requests()
                .iter()
                .any(|r| r.contains("mail-cut-short")))
        })?;
        let unseen = daemon.mail(agent, "m-1", "mail-taken-unseen")?;
        daemon.message_becomes(&unseen, MailboxState::QueuedInCodex, UP)?;
        daemon.signal_agent(agent, Signal::Sigkill)?;
        daemon.agent_becomes(agent, AgentState::Exited)?;
        helper_ends(&daemon, agent, &helper)?;
        let shown = daemon.shown_agent(agent)?;
        let thread = shown.external_ref.ok_or("no thread bound")?.id;
        let on_it = json!({ "threadId": thread });
        let queue = daemon.codex_request("thread/queue/list", &on_it)?;
        let first = queue["result"]["data"][0]["id"].as_str();
        let first = first.ok_or_else(|| format!("nothing queued: {queue}"))?;
        let first = json!({ "threadId": thread, "queuedSubmissionId": first });
        // Codex refuses a resume while it closes the thread, and never answers a start it is sent
        // then. A client whose resume it took keeps the thread loaded.
        let mut client = daemon.codex_client()?;
        wait_within("the thread resumed", UP, || {
            let resumed = client.request("thread/resume", &on_it)?;
            Ok(resumed.get("result").is_some())
        })?;
        let started = client.request("thread/queue/start", &first)?;
        if started.get("result").is_none() {
            return Err(format!("the queue wasn't started: {started}").into());
        }
        wait_within("the turn that takes the mail", UP, || {
            let last = requests_on(&model, &thread).pop().unwrap_or_default();
            Ok(last.contains("mail-taken-unseen"))
        })?;
        drop(client);
        daemon.message_becomes(&unseen, MailboxState::QueuedInCodex, UP)?;
        let again = json!({ "generation": shown.generation.unwrap_or_default() });
        let status = daemon.agent_verb(agent, "respawn", "respawn unseen", again)?;
        daemon.agent_becomes(agent, AgentState::Running)?;
        daemon.message_becomes(&unseen, MailboxState::Delivered, REACHES)?;
        Ok(status)
    };
    let result = run();
    assert_eq!(daemon.explained(result).unwrap(), 200);
}

/// Has Codex run a hook before each prompt, as its user would set one up, that takes long over the
/// first with `text` in it: the file it makes as it begins on that one. Codex asks about a hook it
/// doesn't know as it starts, so this comes once an agent is up.
fn slow_before(daemon: &Daemon, text: &str) -> Res<PathBuf> {
    let began = daemon.home.join("hook-began");
    let script = daemon.home.join("prompt-hook.sh");
    let runs = format!(
        "#!/bin/sh\nif grep -q '{text}' && [ ! -e '{0}' ]; then : >'{0}'; sleep 5; fi\n",
        began.display()
    );
    std::fs::write(&script, runs)?;
    daemon.edit_codex_config(|config| {
        format!(
            "{config}\n[[hooks.UserPromptSubmit]]\n[[hooks.UserPromptSubmit.hooks]]\n\
             type = \"command\"\ncommand = \"sh '{}'\"\n",
            script.display()
        )
    })?;
    let listed = daemon.codex_request("hooks/list", &json!({ "cwds": [daemon.work()] }))?;
    let hook = |field: &str| {
        listed
            .pointer(&format!("/result/data/0/hooks/0/{field}"))
            .and_then(Value::as_str)
            .ok_or_else(|| format!("no hook with a {field}: {listed}"))
    };
    let trusted = json!({ hook("key")?: { "trusted_hash": hook("currentHash")? } });
    let edit = json!({ "keyPath": "hooks.state", "mergeStrategy": "upsert", "value": trusted });
    let edits = json!({ "edits": [edit], "reloadUserConfig": true });
    let answer = daemon.codex_request("config/batchWrite", &edits)?;
    match answer.get("result") {
        Some(_) => Ok(began),
        None => Err(format!("the hook isn't trusted: {answer}").into()),
    }
}

/// Sends an agent `bodies` and ends it as Codex runs the hook before the first, which is then off
/// Codex's queue and not yet on the thread. The second is sent before the end where `during` says
/// so, else after it, as the third is. Answers what the respawn answered and what the model was
/// then sent of them, in order, once all three show as delivered.
fn dropped_and_handed_again(bodies: [&str; 3], during: bool) -> Res<(u16, Vec<String>)> {
    let model = FakeResponses::start()?;
    let daemon = unloading_soon(&model)?;
    let run = || -> Res<_> {
        let launched = helped(&daemon, &model, "dropped")?;
        let agent = launched.agent_id.as_str();
        let helper = daemon.mcp_helper(agent)?;
        let began = slow_before(&daemon, bodies[0])?;
        let mut sent = vec![daemon.mail(agent, "m-0", bodies[0])?];
        wait_within("the hook before the prompt", UP, || Ok(began.exists()))?;
        if during {
            let queued = daemon.mail(agent, "m-1", bodies[1])?;
            daemon.message_becomes(&queued, MailboxState::QueuedInCodex, UP)?;
            sent.push(queued);
        }
        daemon.signal_agent(agent, Signal::Sigkill)?;
        daemon.agent_becomes(agent, AgentState::Exited)?;
        helper_ends(&daemon, agent, &helper)?;
        for (at, body) in bodies.iter().enumerate().skip(sent.len()) {
            sent.push(daemon.mail(agent, &format!("m-{at}"), body)?);
        }
        let generation = daemon.shown_agent(agent)?.generation.unwrap_or_default();
        let again = json!({ "generation": generation });
        let status = daemon.agent_verb(agent, "respawn", "respawn dropped", again)?;
        daemon.agent_becomes(agent, AgentState::Running)?;
        for message in &sent {
            daemon.message_becomes(message, MailboxState::Delivered, REACHES)?;
        }
        daemon.called(&model, &launched, "agents_whoami")?;
        Ok((status, seen_by(&model, &daemon.session_of(agent)?, bodies)?))
    };
    let result = run();
    daemon.explained(result)
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn hands_mail_codex_dropped_as_its_agent_ended_over_again_ahead_of_what_waited() {
    bazhen_test_signal::require_sandbox().unwrap();
    let bodies = ["mail-dropped", "mail-first-after", "mail-second-after"];
    let expected = bodies.map(str::to_owned).to_vec();
    assert_eq!(
        dropped_and_handed_again(bodies, false).unwrap(),
        (200, expected)
    );
}

/// What Codex already holds isn't taken back from it, so what it dropped comes after that.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn hands_mail_codex_dropped_over_again_after_what_codex_holds() {
    bazhen_test_signal::require_sandbox().unwrap();
    let bodies = ["mail-dropped", "mail-during-it", "mail-after-it"];
    let expected = ["mail-during-it", "mail-dropped", "mail-after-it"];
    assert_eq!(
        dropped_and_handed_again(bodies, true).unwrap(),
        (200, expected.map(str::to_owned).to_vec())
    );
}
