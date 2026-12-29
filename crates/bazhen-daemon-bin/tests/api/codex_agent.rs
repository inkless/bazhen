//! A Codex agent's turns through the model, and mail through Codex's own queue.

use std::time::Duration;

use bazhen_protocol::mail::MailboxState;
use bazhen_protocol::stream::AttachmentMode;
use bazhen_testkit::fake_responses::FakeResponses;
use serde_json::Value;

use crate::support::{BOUND, Daemon, Res, UP, input_items, requests_on, terminal, wait_within};

/// Each user input item the model was sent, as JSON text.
fn user_inputs(model: &FakeResponses) -> Vec<String> {
    input_items(model)
        .into_iter()
        .filter(|i| i.get("role").and_then(Value::as_str) == Some("user"))
        .map(|i| i.to_string())
        .collect()
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn takes_a_turn_and_mail_through_codexs_queue_one_input_item_a_message_at_one_boundary() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let daemon = Daemon::codex_on(&model, "").unwrap();
    let run = || -> Res<_> {
        let launched = daemon.launch_codex("codex", None)?;
        let agent = launched.agent_id.as_str();
        daemon.agent_running(agent)?;
        daemon.prompt(&launched, "hello from bazhen")?;
        daemon.agent_shows(&launched, "echo: hello from bazhen")?;
        let mail = daemon.mail(agent, "mail", "a message for codex")?;
        daemon.message_becomes(&mail, MailboxState::Delivered, UP)?;
        wait_within("the model sent the mail, labelled with its id", UP, || {
            Ok(model
                .requests()
                .iter()
                .any(|r| r.contains(&mail) && r.contains("a message for codex")))
        })?;
        // Two messages wait for the same turn boundary while the model holds a reply back.
        daemon.prompt(&launched, "[[fake:slow:8000]] keep busy")?;
        wait_within("the model asked to keep busy", UP, || {
            Ok(model.requests().iter().any(|r| r.contains("keep busy")))
        })?;
        let ids = [
            daemon.mail(agent, "first", "first of two")?,
            daemon.mail(agent, "second", "second of two")?,
        ];
        for id in &ids {
            daemon.message_becomes(id, MailboxState::Delivered, Duration::from_secs(60))?;
        }
        wait_within("the model sent both messages", UP, || {
            let inputs = user_inputs(&model);
            Ok(ids.iter().all(|id| inputs.iter().any(|i| i.contains(id))))
        })?;
        Ok(user_inputs(&model)
            .into_iter()
            .filter(|i| ids.iter().all(|id| i.contains(id)))
            .count())
    };
    assert_eq!(
        daemon.explained(run()).unwrap(),
        0,
        "a turn, then mail sent labelled with its id, and two messages waiting on one turn each \
         sent in an input item of its own, never both in one"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn submits_a_prompt_typed_with_its_enter_in_one_write() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let daemon = Daemon::codex_on(&model, "").unwrap();
    let run = || -> Res<_> {
        let launched = daemon.launch_codex("codex", None)?;
        daemon.agent_running(launched.agent_id.as_str())?;
        let view = daemon.view(&terminal(&launched)?, AttachmentMode::Interactive)?;
        view.drive()?;
        view.type_text("typed at once\r")?;
        view.close();
        let thread = daemon.session_of(launched.agent_id.as_str())?;
        wait_within("the model asked about the prompt", BOUND, || {
            let turns = requests_on(&model, &thread);
            Ok(turns.iter().any(|r| r.contains("typed at once")))
        })
    };
    daemon.explained(run()).unwrap();
}
