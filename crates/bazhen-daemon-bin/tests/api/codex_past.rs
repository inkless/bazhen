//! A folder's past threads on a real Codex: the folder lists the thread its agent ran, held by that
//! agent, and an agent started on it carries on the conversation from a copy, leaving the original
//! thread as it was.

use bazhen_holder_proto::body::Signal;
use bazhen_protocol::agents::{
    ActivityValue, AgentState, LaunchAgentResponse, PastSessionsResponse,
};
use bazhen_testkit::fake_responses::FakeResponses;
use serde_json::json;

use crate::support::{CODEX_READY, Daemon, Res, UP, requests_on, wait_within};

/// The thread the daemon has the agent bound to.
fn thread_of(daemon: &Daemon, launched: &LaunchAgentResponse) -> Res<String> {
    Ok(daemon
        .shown_agent(launched.agent_id.as_str())?
        .external_ref
        .ok_or("no thread bound")?
        .id)
}

/// Prompts `launched` with `text` and waits for the request on its thread that sends it, then for
/// the turn to end: every request there after the prompt that holds `text`.
fn turn(
    daemon: &Daemon,
    model: &FakeResponses,
    launched: &LaunchAgentResponse,
    text: &str,
) -> Res<Vec<String>> {
    let thread = thread_of(daemon, launched)?;
    let sent = requests_on(model, &thread).len();
    let asked = || -> Vec<String> {
        requests_on(model, &thread)
            .into_iter()
            .skip(sent)
            .filter(|r| r.contains(text))
            .collect()
    };
    daemon.prompt(launched, text)?;
    wait_within(&format!("the request sending {text:?}"), UP, || {
        Ok(!asked().is_empty())
    })?;
    daemon.doing_becomes(launched.agent_id.as_str(), ActivityValue::Idle, UP)?;
    Ok(asked())
}

/// The folder's past threads as the daemon lists them: each one's id, and the agent holding it.
fn listed(daemon: &Daemon) -> Res<Vec<(String, Option<String>)>> {
    Ok(daemon
        .call(
            "GET",
            &format!("/v1/harnesses/codex/sessions?cwd={}", daemon.work()),
            None::<&()>,
        )?
        .json::<PastSessionsResponse>()?
        .sessions
        .into_iter()
        .map(|s| (s.id.as_str().to_owned(), s.held_by.map(|a| a.to_string())))
        .collect())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn lists_a_folders_thread_held_by_its_agent_and_carries_it_on_from_a_copy_leaving_the_original() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let daemon = Daemon::codex_on(&model, "").unwrap();
    let run = || -> Res<_> {
        let first = daemon.launch_codex("first", None)?;
        let agent = first.agent_id.to_string();
        turn(&daemon, &model, &first, "Remember the word kestrel.")?;
        let original = thread_of(&daemon, &first)?;
        let held = listed(&daemon)?;
        daemon.signal_agent(&agent, Signal::Sigkill)?;
        daemon.agent_becomes(&agent, AgentState::Exited)?;
        let before = daemon.codex_request(
            "thread/read",
            &json!({ "threadId": original, "includeTurns": true }),
        )?;

        let forked = daemon.launch_agent_with(json!({
            "idempotencyKey": "forked",
            "harness": "codex",
            "session": original,
        }))?;
        daemon.agent_shows(&forked, CODEX_READY)?;
        let carried = turn(&daemon, &model, &forked, "Which bird did I name?")?;
        let copy = thread_of(&daemon, &forked)?;
        let after = daemon.codex_request(
            "thread/read",
            &json!({ "threadId": original, "includeTurns": true }),
        )?;
        Ok((
            held.contains(&(original.clone(), Some(agent))),
            carried.iter().any(|r| r.contains("kestrel")),
            copy != original,
            after["thread"]["turns"] == before["thread"]["turns"],
            listed(&daemon)?
                .iter()
                .any(|(id, by)| *id == copy && by.as_deref() == Some(forked.agent_id.as_str())),
        ))
    };
    assert_eq!(
        daemon.explained(run()).unwrap(),
        (true, true, true, true, true),
        "the folder lists the thread, held by its agent; the copy sends the earlier turn, bound \
         to a thread of its own, which the folder lists held by it; and the original thread's \
         turns are left as they were"
    );
}
