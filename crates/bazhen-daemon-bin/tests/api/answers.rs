//! An agent that asks the human and ends its turn: the answer says who gave it and to which
//! question, and wakes it, once, whether the daemon
//! ran on meanwhile or was started again; and so does a dismissal, which answers nothing, and its
//! undo.

use std::time::Duration;

use bazhen_protocol::agents::ActivityValue;
use bazhen_protocol::mail::{
    AgentMessagesResponse, MailboxState, MessageSender, ReplyAttentionResponse,
};
use bazhen_testkit::fake_anthropic::FakeAnthropic;
use bazhen_testkit::fake_responses::FakeResponses;
use serde_json::json;

use crate::support::{Daemon, Res, wait_within};

/// Past an agent's start and its first turn, or a daemon's start and its agent's next one.
const TURN: Duration = Duration::from_secs(60);

/// Past an idle agent's taking of an answer. falsify ends a test at four times its passing time, so
/// a longer wait would end it before it fails.
const WAKES: Duration = Duration::from_secs(10);

/// What the agent is sent, in this order.
const SENT: [&str; 4] = [
    "Say hello.",
    "Pin 24.",
    "Ship it on Monday.",
    "That is all.",
];

/// Has the idle `agent` escalate `question`: the item it opened.
fn asks(daemon: &Daemon, agent: &str, question: &str) -> Res<String> {
    daemon.doing_becomes(agent, ActivityValue::Idle, TURN)?;
    let asked = daemon.as_agent(agent, &["inbox", "escalate", question])?;
    let item = daemon.open_naming(question)?.into_iter().next();
    Ok(item
        .ok_or_else(|| format!("no item: {}", asked.out()))?
        .id
        .to_string())
}

/// Replies `answer` to `item`: whether the agent took it `within` that.
fn answered(daemon: &Daemon, item: &str, answer: &str, within: Duration) -> Res<bool> {
    let reply: ReplyAttentionResponse = daemon
        .call(
            "POST",
            &format!("/v1/attention/{item}/reply"),
            Some(&json!({ "idempotencyKey": item, "body": answer })),
        )?
        .json()?;
    let id = reply.message_id.ok_or("the reply carried no message")?;
    Ok(daemon
        .message_becomes(id.as_str(), MailboxState::Delivered, within)
        .is_ok())
}

/// How many requests the model got with each of the two answers as the latest the agent was sent,
/// once a message after them has reached it too: an answer that woke it twice counts two. None
/// for either once one went untaken.
fn turns_on_each(
    daemon: &mut Daemon,
    agent: &str,
    requests: &dyn Fn() -> Vec<String>,
) -> Res<[usize; 2]> {
    let [hello, first, second, last] = SENT;
    daemon.message_becomes(
        &daemon.mail(agent, "hello", hello)?,
        MailboxState::Delivered,
        TURN,
    )?;
    let item = asks(daemon, agent, "Pin 24 or 26?")?;
    if !answered(daemon, &item, first, WAKES)? {
        return Ok([0, 0]);
    }

    let item = asks(daemon, agent, "Ship when?")?;
    daemon.crash()?;
    daemon.restart()?;
    // The daemon and the agent's harness have yet to find each other again.
    if !answered(daemon, &item, second, TURN)? {
        return Ok([0, 0]);
    }

    daemon.doing_becomes(agent, ActivityValue::Idle, TURN)?;
    daemon.mail(agent, "last", last)?;
    wait_within("the last message to reach the model", TURN, || {
        Ok(requests().iter().any(|r| r.contains(last)))
    })?;
    let requests = requests();
    let latest: Vec<_> = requests
        .iter()
        .filter_map(|request| SENT.into_iter().rfind(|sent| request.contains(sent)))
        .collect();
    Ok([first, second].map(|answer| latest.iter().filter(|sent| **sent == answer).count()))
}

/// Whether the model got, once the human answered the idle `agent`'s question with "ok", who
/// answered, which question and "ok"; and what the agent's messages then hold of the human's.
fn told_and_listed(
    daemon: &Daemon,
    agent: &str,
    requests: &dyn Fn() -> Vec<String>,
) -> Res<(bool, Vec<String>)> {
    let question = "Change only line 3, then mark the task done?";
    let item = asks(daemon, agent, question)?;
    if !answered(daemon, &item, "ok", WAKES)? {
        return Ok((false, vec![]));
    }
    let told = json!(format!(
        "The human answered \"{question}\" ({item}). In their words, each line quoted:\n> ok"
    ))
    .to_string();
    let told = told.trim_matches('"');
    let is_told = requests().iter().any(|request| request.contains(told));
    let held: AgentMessagesResponse = daemon
        .call("GET", &format!("/v1/agents/{agent}/messages"), None::<&()>)?
        .json()?;
    let listed = held
        .messages
        .into_iter()
        .filter(|message| message.sender == MessageSender::Human)
        .map(|message| message.text)
        .collect();
    Ok((is_told, listed))
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn an_answer_tells_the_agent_that_the_human_gave_it_to_which_question_and_is_listed_as_typed() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = Daemon::start_with(&[("ANTHROPIC_BASE_URL", model.url())]).unwrap();
    let run = || {
        let agent = daemon.launch_up("asker")?.agent_id.to_string();
        told_and_listed(&daemon, &agent, &|| model.requests())
    };
    let answer = run();
    assert_eq!(
        daemon.explained(answer).unwrap(),
        (true, vec!["ok".to_owned()])
    );
}

/// Which of these reach the model once the idle `agent` has asked: that the human dismissed the
/// question, then that they opened it again.
fn hears_of_a_dismissal_and_its_undo(
    daemon: &Daemon,
    agent: &str,
    requests: &dyn Fn() -> Vec<String>,
) -> Res<[bool; 2]> {
    daemon.message_becomes(
        &daemon.mail(agent, "hello", SENT[0])?,
        MailboxState::Delivered,
        TURN,
    )?;
    let item = asks(daemon, agent, "Pin 24 or 26?")?;
    let mut heard = [false; 2];
    for (heard, (path, words)) in heard.iter_mut().zip([
        (
            format!("/v1/attention/{item}/dismiss"),
            "This is not a yes.",
        ),
        (format!("/v1/needs/{item}/reopen"), "is open again."),
    ]) {
        // Stopped to wait, so only mail that wakes it reaches the model.
        daemon.doing_becomes(agent, ActivityValue::Idle, TURN)?;
        let did = daemon.call("POST", &path, Some(&json!({ "idempotencyKey": path })))?;
        // It answers the event that did it, then the one that queued the mail: with no mail there is
        // nothing to wait for, and falsify would end a test that waited.
        let recorded: serde_json::Value = did.json()?;
        let mailed = recorded
            .get("eventIds")
            .and_then(serde_json::Value::as_array)
            .is_some_and(|ids| ids.len() > 1);
        *heard = mailed
            && wait_within(words, WAKES, || {
                Ok(requests().iter().any(|request| request.contains(words)))
            })
            .is_ok();
    }
    Ok(heard)
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_dismissal_wakes_the_idle_claude_code_agent_that_asked_and_so_does_its_undo() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = Daemon::start_with(&[("ANTHROPIC_BASE_URL", model.url())]).unwrap();
    let run = || {
        let agent = daemon.launch_up("asker")?.agent_id.to_string();
        hears_of_a_dismissal_and_its_undo(&daemon, &agent, &|| model.requests())
    };
    let heard = run();
    assert_eq!(daemon.explained(heard).unwrap(), [true; 2]);
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_dismissal_wakes_the_idle_codex_agent_that_asked_and_so_does_its_undo() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let daemon = Daemon::codex_on(&model, "").unwrap();
    let run = || {
        let agent = daemon.launch_codex("asker", None)?.agent_id.to_string();
        hears_of_a_dismissal_and_its_undo(&daemon, &agent, &|| model.requests())
    };
    let heard = run();
    assert_eq!(daemon.explained(heard).unwrap(), [true; 2]);
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn an_answer_wakes_an_idle_claude_code_agent_once_also_after_a_daemon_restart() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let mut daemon = Daemon::start_with(&[("ANTHROPIC_BASE_URL", model.url())]).unwrap();
    let mut run = || {
        let agent = daemon.launch_up("asker")?.agent_id.to_string();
        turns_on_each(&mut daemon, &agent, &|| model.requests())
    };
    let turns = run();
    assert_eq!(daemon.explained(turns).unwrap(), [1; 2]);
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn an_answer_wakes_an_idle_codex_agent_once_also_after_a_daemon_restart() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let mut daemon = Daemon::codex_on(&model, "").unwrap();
    let mut run = || {
        let agent = daemon.launch_codex("asker", None)?.agent_id.to_string();
        turns_on_each(&mut daemon, &agent, &|| model.requests())
    };
    let turns = run();
    assert_eq!(daemon.explained(turns).unwrap(), [1; 2]);
}
