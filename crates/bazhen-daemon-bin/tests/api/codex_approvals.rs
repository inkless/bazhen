//! What a Codex agent asks the human: a command outside the sandbox, answered from the inbox or in
//! the TUI, a change to files, and a question, answered from the inbox.

use std::time::Duration;

use bazhen_protocol::agents::LaunchAgentResponse;
use bazhen_protocol::mail::{ApprovalFiles, AttentionAction, AttentionCloseReason, AttentionKind};
use bazhen_protocol::stream::AttachmentMode;
use bazhen_testkit::fake_responses::{FAKE_QUESTION, FakeResponses};
use serde_json::json;

use crate::support::{Daemon, Res, UP, requests_on, terminal, tool_outputs, wait_within};

/// Why the human denies a request.
const DENIED_FOR: &str = "Use the staging copy instead.";

/// The reason the item `id` closed for, once it has.
fn closed_for(daemon: &Daemon, id: &str, within: Duration) -> Res<Option<AttentionCloseReason>> {
    let mut reason = None;
    wait_within(&format!("item {id} to close"), within, || {
        reason = daemon
            .state()?
            .attention
            .into_iter()
            .find(|a| a.id.as_str() == id)
            .and_then(|a| a.close_reason);
        Ok(reason.is_some())
    })?;
    Ok(reason)
}

/// Prompts `launched` to touch `file` outside the sandbox, and types `key` in its TUI once it
/// asks there too: why the item the inbox showed closed.
fn typed_in_tui(
    daemon: &Daemon,
    launched: &LaunchAgentResponse,
    file: &str,
    key: &str,
) -> Res<Option<AttentionCloseReason>> {
    daemon.prompt(launched, &format!("[[fake:shell:touch {file}]]"))?;
    let item = daemon.open_item_for(file)?;
    // The TUI shows its own prompt a moment after the request reaches the inbox.
    daemon.agent_shows(launched, "Yes, proceed")?;
    let view = daemon.view(&terminal(launched)?, AttachmentMode::Interactive)?;
    view.drive()?;
    view.type_text(key)?;
    let reason = closed_for(daemon, item.id.as_str(), UP);
    view.close();
    reason
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn asks_the_inbox_before_a_command_outside_the_sandbox_closing_the_item_however_it_is_answered() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let daemon = Daemon::codex_on(&model, "").unwrap();
    let run = || -> Res<_> {
        let launched = daemon.launch_codex("codex-asker", None)?;
        daemon.prompt(&launched, "[[fake:shell:touch approved-by-inbox]]")?;
        let item = daemon.open_item_for("approved-by-inbox")?;
        daemon.answer(&item, "allow", "allow")?;
        wait_within("the allowed command to run", UP, || {
            Ok(daemon.has_file("approved-by-inbox"))
        })?;
        let inbox = closed_for(&daemon, item.id.as_str(), UP)?;
        // These pin the Codex the suites install: one whose app-server Bazhen no longer knows
        // would let the agent's commands pass as the human's. The app-server's PATH lacks the
        // test's CLI, which is in the daemon's home, above the work directory.
        let devices = daemon.ran_allowed(
            &model,
            &launched,
            ("cd ..; BAZHEN_HOME=$PWD cli/bazhen devices", "devices"),
        )?;
        let whoami =
            daemon.ran_allowed(&model, &launched, ("../cli/bazhen agents whoami", "whoami"))?;
        let in_tui = typed_in_tui(&daemon, &launched, "approved-in-tui", "y")?;
        // The item closes as the TUI takes the answer, before the command runs.
        wait_within("the command allowed in the TUI to run", UP, || {
            Ok(daemon.has_file("approved-in-tui"))
        })?;
        // Ctrl-C, as a person stops the agent mid-turn.
        let interrupted = typed_in_tui(&daemon, &launched, "never-run", "\u{3}")?;
        let refused = "an agent can't list paired devices";
        Ok((
            inbox,
            // Resolved to an agent: a call refused for its thread has the same start, then why
            // after ":".
            (
                devices.contains(refused) && !devices.contains(&format!("{refused}:")),
                devices.contains("devices=0"),
            ),
            (
                whoami.contains(launched.agent_id.as_str()),
                whoami.contains("whoami=0"),
            ),
            in_tui,
            (interrupted, daemon.has_file("never-run")),
        ))
    };
    assert_eq!(
        daemon.explained(run()).unwrap(),
        (
            Some(AttentionCloseReason::Answered),
            (true, false),
            (true, true),
            Some(AttentionCloseReason::AnsweredInTui),
            (Some(AttentionCloseReason::AnsweredInTui), false)
        ),
        "allowed from the inbox; the human's verbs refused to the agent's command, which is told \
         which agent it is; allowed in the TUI, and interrupted there without running"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn tells_the_agent_why_one_request_was_denied_and_leaves_the_other_it_asked_to_be_allowed() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let daemon = Daemon::codex_on(&model, "").unwrap();
    let run = || -> Res<_> {
        let launched = daemon.launch_codex("codex-asker", None)?;
        daemon.prompt(
            &launched,
            "[[fake:shell:touch denied-one]] [[fake:shell:touch allowed-one]]",
        )?;
        let denied = daemon.open_item_for("denied-one")?;
        let allowed = daemon.open_item_for("allowed-one")?;
        let given = daemon.deny_for(&denied, DENIED_FOR)?;
        let closed = closed_for(&daemon, denied.id.as_str(), UP)?;
        daemon.answer(&allowed, "allow", "allow")?;
        wait_within("the allowed command to run", UP, || {
            Ok(daemon.has_file("allowed-one"))
        })?;
        let told = || {
            model
                .requests()
                .into_iter()
                .find(|r| r.contains(DENIED_FOR))
        };
        wait_within("the reason to reach the model", UP, || Ok(told().is_some()))?;
        let refused = told().is_some_and(|r| r.contains("rejected by user"));
        Ok((given, closed, refused, daemon.has_file("denied-one")))
    };
    assert_eq!(
        daemon.explained(run()).unwrap(),
        (
            Some(true),
            Some(AttentionCloseReason::Answered),
            true,
            false
        ),
        "the reason given, the denied item closed as answered, the first request the model gets \
         after it holding both the refusal and the reason, and the denied command never run"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn names_every_file_a_change_is_to_and_makes_it_once_allowed() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let daemon = Daemon::codex_on(&model, "").unwrap();
    let run = || -> Res<_> {
        let launched = daemon.launch_codex("codex-asker", None)?;
        daemon.prompt(&launched, "[[fake:patch:one.txt two.txt]]")?;
        let item = daemon
            .open_item_for("Change 2 files")
            .map_err(|e| format!("{e}; tool outputs: {:?}", tool_outputs(&model)))?;
        let before = daemon.has_file("one.txt") || daemon.has_file("two.txt");
        daemon.answer(&item, "allow", "allow")?;
        wait_within("the allowed change to be made", UP, || {
            Ok(daemon.has_file("one.txt") && daemon.has_file("two.txt"))
        })?;
        let detail = item.detail.ok_or("no detail")?;
        Ok((before, detail.files, detail.cut))
    };
    let work = daemon.work();
    let names = ["one.txt", "two.txt"].map(|file| format!("{work}/{file}"));
    let files = ApprovalFiles {
        names: names.to_vec(),
        total: Some(2),
    };
    assert_eq!(
        daemon.explained(run()).unwrap(),
        (false, Some(files), vec![]),
        "nothing changed before the answer, and both files named, none left out"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn answers_the_agents_question_from_the_inbox_the_humans_text_going_back_as_the_answer() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let daemon = Daemon::codex_on(&model, "").unwrap();
    let run = || -> Res<_> {
        let launched = daemon.launch_codex("codex-asker", None)?;
        daemon.prompt(&launched, "[[fake:ask]]")?;
        // Codex's request for a title carries the prompt too, offers no tools, and may come first.
        let thread = daemon.session_of(launched.agent_id.as_str())?;
        let turn = || {
            let mut turns = requests_on(&model, &thread).into_iter();
            turns.find(|r| r.contains("[[fake:ask]]"))
        };
        wait_within("the model asked in the agent's turn", UP, || {
            Ok(turn().is_some())
        })?;
        // Codex answers the call itself where the tool isn't allowed: say what it made of the
        // call rather than time out on an item that never opens.
        let offered = turn().is_some_and(|r| {
            serde_json::from_str::<serde_json::Value>(&r)
                .ok()
                .and_then(|r| r.get("tools").cloned())
                .is_some_and(|t| t.to_string().contains(r#""name":"request_user_input""#))
        });
        let item = daemon
            .open_item_for(FAKE_QUESTION)
            .map_err(|e| format!("{e}; tool outputs: {:?}", tool_outputs(&model)))?;
        let replied = daemon
            .call(
                "POST",
                &format!("/v1/attention/{}/reply", item.id),
                Some(&json!({ "idempotencyKey": "answer", "body": "release-7" })),
            )?
            .status;
        wait_within("the answer back to the model", UP, || {
            Ok(tool_outputs(&model).iter().any(|o| o.contains("release-7")))
        })?;
        Ok((
            offered,
            item.kind,
            item.actions,
            replied,
            closed_for(&daemon, item.id.as_str(), UP)?,
        ))
    };
    assert_eq!(
        daemon.explained(run()).unwrap(),
        (
            true,
            AttentionKind::Question,
            vec![AttentionAction::Reply],
            200,
            Some(AttentionCloseReason::Replied)
        ),
        "the question offered, shown as one to reply to, and the reply sent back as its answer"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn answers_the_agents_question_with_the_answer_picked_and_the_humans_words_as_its_note() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let daemon = Daemon::codex_on(&model, "").unwrap();
    let run = || -> Res<_> {
        let launched = daemon.launch_codex("codex-asker", None)?;
        daemon.prompt(&launched, "[[fake:ask]]")?;
        let item = daemon
            .open_item_for(FAKE_QUESTION)
            .map_err(|e| format!("{e}; tool outputs: {:?}", tool_outputs(&model)))?;
        let reply = json!({
            "idempotencyKey": "answer",
            "body": "main\n\nfrom today's",
            "answers": [{ "picks": ["main"], "words": "from today's" }],
        });
        let path = format!("/v1/attention/{}/reply", item.id);
        let replied = daemon.call("POST", &path, Some(&reply))?.status;
        // Codex's own requests on the side offer no tools, so the model's stand-in may get another
        // output after the answer.
        let answer = || {
            tool_outputs(&model)
                .into_iter()
                .find(|o| o.contains("from today's"))
        };
        wait_within(
            "the answer back to the model",
            UP,
            || Ok(answer().is_some()),
        )?;
        let told = answer().unwrap_or_default();
        Ok((replied, told, closed_for(&daemon, item.id.as_str(), UP)?))
    };
    let (replied, told, closed) = daemon.explained(run()).unwrap();
    assert_eq!(
        (replied, closed),
        (200, Some(AttentionCloseReason::Replied))
    );
    assert!(
        told.contains("main (Recommended)") && told.contains("user_note: from today's"),
        "{told}"
    );
}
