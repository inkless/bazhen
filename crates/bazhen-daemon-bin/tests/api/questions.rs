//! A question an agent asks of the lead that gave it its part: the lead's answer wakes it, with
//! nothing in the human's inbox; a question the lead leaves reaches the human; and one it passes on
//! reaches them at once, or the agent it names.

use std::time::Duration;

use bazhen_protocol::agents::ActivityValue;
use bazhen_testkit::fake_anthropic::FakeAnthropic;
use bazhen_testkit::fake_responses::FakeResponses;

use crate::support::{Daemon, Res, wait_within};

/// Past an agent's start and its first turn.
const TURN: Duration = Duration::from_secs(60);

/// Past an idle agent's taking of its mail, and a started daemon's first look at what is due.
const SOON: Duration = Duration::from_secs(10);

/// The question the idle `worker` asks of its lead: its id, where the command says the lead has it.
fn asks(daemon: &Daemon, worker: &str, lead: &str, question: &str) -> Res<String> {
    daemon.doing_becomes(worker, ActivityValue::Idle, TURN)?;
    let args = ["inbox", "escalate", question, "--name", "pin"];
    let asked = daemon.as_agent(worker, &args)?.out();
    asked
        .split_once(&format!("asked {lead} as "))
        .and_then(|(_, rest)| rest.split_once(';'))
        .map(|(id, _)| id.to_owned())
        .ok_or_else(|| format!("the lead wasn't asked: {asked}").into())
}

/// Whether the lead's model gets the worker's question, whether the inbox stays without it, and
/// whether the lead's answer reaches the worker's model; then whether a second question, whose
/// time ran out while the daemon was down, is in the inbox once it is up.
fn asks_twice(
    daemon: &mut Daemon,
    [lead, worker]: [&str; 2],
    requests: &dyn Fn() -> Vec<String>,
) -> Res<[bool; 4]> {
    let reaches = |words: &str| {
        wait_within(words, SOON, || {
            Ok(requests().iter().any(|request| request.contains(words)))
        })
        .is_ok()
    };
    daemon.task("task", lead, "lead")?;
    let part = ["--title", "Pin Node", "--brief", "Pin Node in CI."];
    let delegated = daemon.as_agent(lead, &[&["tasks", "delegate", worker], &part[..]].concat())?;
    if delegated.code != Some(0) {
        return Err(delegated.out().into());
    }
    let first = asks(daemon, worker, lead, "Pin 24 or 26?")?;
    let asked = reaches("asks you a question, named pin");
    let quiet = daemon.open_naming("Pin 24 or 26?")?.is_empty();
    daemon.as_agent(lead, &["inbox", "answer", &first, "Pin 24."])?;
    let answered = reaches(&format!("answered your question {first}"));

    asks(daemon, worker, lead, "Ship when?")?;
    daemon.crash()?;
    daemon.spend_the_time_to_answer()?;
    daemon.restart()?;
    let raised = wait_within("the question in the inbox", SOON, || {
        Ok(!daemon.open_naming("Ship when?")?.is_empty())
    });
    Ok([asked, quiet, answered, raised.is_ok()])
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_claude_code_lead_answers_its_worker_s_question_and_the_human_gets_one_it_leaves() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let mut daemon = Daemon::start_with(&[("ANTHROPIC_BASE_URL", model.url())]).unwrap();
    let mut run = || {
        let [lead, worker] = ["lead", "worker"].map(|key| daemon.launch_up(key));
        let (lead, worker) = (lead?.agent_id, worker?.agent_id);
        let agents = [lead.as_str(), worker.as_str()];
        asks_twice(&mut daemon, agents, &|| model.requests())
    };
    let went = run();
    assert_eq!(daemon.explained(went).unwrap(), [true; 4]);
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_codex_lead_answers_its_worker_s_question_and_the_human_gets_one_it_leaves() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let mut daemon = Daemon::codex_on(&model, "").unwrap();
    let mut run = || {
        let [lead, worker] = ["lead", "worker"].map(|key| daemon.launch_codex(key, None));
        let (lead, worker) = (lead?.agent_id, worker?.agent_id);
        let agents = [lead.as_str(), worker.as_str()];
        asks_twice(&mut daemon, agents, &|| model.requests())
    };
    let went = run();
    assert_eq!(daemon.explained(went).unwrap(), [true; 4]);
}

/// Whether a question the lead passes to the human is in the inbox at once, whether one it passes to
/// `other` reaches a model, and whether that agent's answer reaches the worker's, with
/// nothing in the inbox.
fn passes_two_on(
    daemon: &Daemon,
    [lead, worker, other]: [&str; 3],
    requests: &dyn Fn() -> Vec<String>,
) -> Res<[bool; 4]> {
    let reaches = |words: &str| {
        wait_within(words, SOON, || {
            Ok(requests().iter().any(|request| request.contains(words)))
        })
        .is_ok()
    };
    let inbox = |args: [&str; 3], by: &str| -> Res<()> {
        let ran = daemon.as_agent(by, &[&["inbox"], &args[..]].concat())?;
        if ran.code == Some(0) {
            Ok(())
        } else {
            Err(ran.out().into())
        }
    };
    daemon.task("task", lead, "lead")?;
    let part = ["--title", "Pin Node", "--brief", "Pin Node in CI."];
    let delegated = daemon.as_agent(lead, &[&["tasks", "delegate", worker], &part[..]].concat())?;
    if delegated.code != Some(0) {
        return Err(delegated.out().into());
    }
    let first = asks(daemon, worker, lead, "Buy a runner?")?;
    inbox(["pass", &first, "me"], lead)?;
    let raised = !daemon.open_naming("Buy a runner?")?.is_empty();
    inbox(["answer", &first, "No."], lead)?;

    let second = asks(daemon, worker, lead, "Pin 24 or 26?")?;
    inbox(["pass", &second, other], lead)?;
    let asked = reaches("passes it on to you");
    let quiet = daemon.open_naming("Pin 24 or 26?")?.is_empty();
    inbox(["answer", &second, "Pin 24."], other)?;
    let answered = reaches(&format!("answered your question {second}"));
    Ok([raised, asked, quiet, answered])
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_claude_code_lead_passes_a_question_to_the_human_and_another_to_an_agent_that_answers_it() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = Daemon::start_with(&[("ANTHROPIC_BASE_URL", model.url())]).unwrap();
    let run = || {
        let [lead, worker, other] = ["lead", "worker", "other"].map(|key| daemon.launch_up(key));
        let (lead, worker, other) = (lead?.agent_id, worker?.agent_id, other?.agent_id);
        let agents = [lead.as_str(), worker.as_str(), other.as_str()];
        passes_two_on(&daemon, agents, &|| model.requests())
    };
    let went = run();
    assert_eq!(daemon.explained(went).unwrap(), [true; 4]);
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_codex_lead_passes_a_question_to_the_human_and_another_to_an_agent_that_answers_it() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let daemon = Daemon::codex_on(&model, "").unwrap();
    let run = || {
        let [lead, worker, other] =
            ["lead", "worker", "other"].map(|key| daemon.launch_codex(key, None));
        let (lead, worker, other) = (lead?.agent_id, worker?.agent_id, other?.agent_id);
        let agents = [lead.as_str(), worker.as_str(), other.as_str()];
        passes_two_on(&daemon, agents, &|| model.requests())
    };
    let went = run();
    assert_eq!(daemon.explained(went).unwrap(), [true; 4]);
}
