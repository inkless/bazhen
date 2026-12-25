//! A question an agent asks of the lead that gave it its part: the lead's answer wakes it, with
//! nothing in the human's inbox; a question the lead leaves reaches the human, or first the agent
//! they listed after it; one it passes on reaches them at once, or the agent it names; and one
//! moves between them as a paired phone, and nothing else, chooses.

use std::fs;
use std::time::Duration;

use bazhen_protocol::agents::ActivityValue;
use bazhen_protocol::programs::{ConfirmProgramRequest, ProgramOffer};
use bazhen_testkit::fake_anthropic::FakeAnthropic;
use bazhen_testkit::fake_responses::FakeResponses;

use crate::support::{Daemon, Reply, Res, wait_within};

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

/// Has a paired phone confirm `text` as the daemon's `answers.toml`.
fn lists(daemon: &Daemon, text: &str) -> Res<()> {
    fs::write(daemon.home.join("config/answers.toml"), text)?;
    let url = daemon.url();
    let phone = daemon.pair_browser("Phone", &url)?;
    let headers = [("Origin", url.as_str()), ("cookie", phone.as_str())];
    let path = |verb: &str| format!("/v1/programs/answers.toml/{verb}");
    let offer: ProgramOffer = daemon
        .browser("GET", &path("offer"), &headers, None::<&()>)?
        .json()?;
    let body = ConfirmProgramRequest {
        digest: offer.digest,
    };
    let confirmed = daemon.browser("POST", &path("confirm"), &headers, Some(&body))?;
    if confirmed.status == 204 {
        Ok(())
    } else {
        Err(format!(
            "confirming answered {}: {}",
            confirmed.status,
            confirmed.text()
        )
        .into())
    }
}

/// Whether no agent can take the lists' word `lead` as its name; whether a question whose lead's
/// time ran out reaches the model of `other`, listed after it, with nothing in the inbox; and
/// whether that agent's answer reaches the worker's.
fn asks_the_next(
    daemon: &mut Daemon,
    [lead, worker, other]: [&str; 3],
    requests: &dyn Fn() -> Vec<String>,
) -> Res<[bool; 4]> {
    let reaches = |words: &str| {
        wait_within(words, SOON, || {
            Ok(requests().iter().any(|request| request.contains(words)))
        })
        .is_ok()
    };
    let renamed = |name: &str, daemon: &Daemon| -> Res<bool> {
        let ran = daemon.as_agent(other, &["agents", "rename", other, name])?;
        Ok(ran.code == Some(0))
    };
    let refused = !renamed("lead", daemon)?;
    if !renamed("stand-in", daemon)? {
        return Err("the stand-in wasn't renamed".into());
    }
    let list = "[questions]\nask = [\"lead for 5m\", \"stand-in for 5m\", \"me\"]\n";
    lists(daemon, list)?;
    daemon.task("task", lead, "lead")?;
    let part = ["--title", "Pin Node", "--brief", "Pin Node in CI."];
    let delegated = daemon.as_agent(lead, &[&["tasks", "delegate", worker], &part[..]].concat())?;
    if delegated.code != Some(0) {
        return Err(delegated.out().into());
    }
    let question = asks(daemon, worker, lead, "Pin 24 or 26?")?;
    daemon.crash()?;
    daemon.spend_the_time_to_answer()?;
    daemon.restart()?;
    // The lead's own mail says that whoever is listed after it is asked instead.
    let asked = reaches("The human is asked too unless you answer within 5 minutes.");
    let quiet = daemon.open_naming("Pin 24 or 26?")?.is_empty();
    let answer = daemon.as_agent(other, &["inbox", "answer", &question, "Pin 24."])?;
    let answered = answer.code == Some(0) && reaches(&format!("answered your question {question}"));
    Ok([refused, asked, quiet, answered])
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_claude_code_agent_listed_after_the_lead_answers_a_question_the_lead_leaves() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let mut daemon = Daemon::start_with(&[("ANTHROPIC_BASE_URL", model.url())]).unwrap();
    let mut run = || {
        let [lead, worker, other] = ["one", "worker", "other"].map(|key| daemon.launch_up(key));
        let (lead, worker, other) = (lead?.agent_id, worker?.agent_id, other?.agent_id);
        let agents = [lead.as_str(), worker.as_str(), other.as_str()];
        asks_the_next(&mut daemon, agents, &|| model.requests())
    };
    let went = run();
    assert_eq!(daemon.explained(went).unwrap(), [true; 4]);
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_codex_agent_listed_after_the_lead_answers_a_question_the_lead_leaves() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let mut daemon = Daemon::codex_on(&model, "").unwrap();
    let mut run = || {
        let [lead, worker, other] =
            ["one", "worker", "other"].map(|key| daemon.launch_codex(key, None));
        let (lead, worker, other) = (lead?.agent_id, worker?.agent_id, other?.agent_id);
        let agents = [lead.as_str(), worker.as_str(), other.as_str()];
        asks_the_next(&mut daemon, agents, &|| model.requests())
    };
    let went = run();
    assert_eq!(daemon.explained(went).unwrap(), [true; 4]);
}

/// What the daemon answers the headers' browser as it chooses that `first` is asked first about
/// `pin` in `project`.
fn chooses(daemon: &Daemon, headers: &[(&str, &str)], project: &str, first: &str) -> Res<Reply> {
    let body = choice(headers.len(), project, first);
    daemon.browser("POST", "/v1/questions/asked", headers, Some(&body))
}

fn choice(key: usize, project: &str, first: &str) -> serde_json::Value {
    let key = format!("{key}-{first}");
    serde_json::json!({
        "idempotencyKey": key, "project": project, "name": "pin", "first": first,
    })
}

/// The statuses the command line, a browser that isn't paired and `lead` with the phone's cookie
/// get as each chooses. Then whether the question is in the inbox after them; whether it is, and
/// the lead's answer is taken, once the phone chose the human, and again once it chose an agent;
/// and whether that answer reached the worker's model.
fn moves_between(
    daemon: &Daemon,
    [lead, worker]: [&str; 2],
    requests: &dyn Fn() -> Vec<String>,
) -> Res<([u16; 3], [bool; 6])> {
    daemon.task("task", lead, "lead")?;
    let part = ["--title", "Pin Node", "--brief", "Pin Node in CI."];
    let delegated = daemon.as_agent(lead, &[&["tasks", "delegate", worker], &part[..]].concat())?;
    if delegated.code != Some(0) {
        return Err(delegated.out().into());
    }
    let question = asks(daemon, worker, lead, "Pin 24 or 26?")?;
    let raised = || -> Res<bool> { Ok(!daemon.open_naming("Pin 24 or 26?")?.is_empty()) };
    let answers = || -> Res<bool> {
        let ran = daemon.as_agent(lead, &["inbox", "answer", &question, "Pin 24."])?;
        Ok(ran.code == Some(0))
    };
    let project = daemon.agent(worker)?.ok_or("the worker is gone")?.project;
    let (url, token) = (daemon.url(), daemon.token_of(lead)?);
    let phone = daemon.pair_browser("Phone", &url)?;
    let own = [("Origin", url.as_str()), ("cookie", phone.as_str())];
    let as_agent = [own[0], own[1], ("bazhen-agent-token", token.as_str())];
    let socket = choice(0, &project, "human");
    let refused = [
        daemon
            .call("POST", "/v1/questions/asked", Some(&socket))?
            .status,
        chooses(daemon, &own[..1], &project, "human")?.status,
        chooses(daemon, &as_agent, &project, "human")?.status,
    ];
    let before = raised()?;
    let chosen = |first: &str| -> Res<()> {
        let reply = chooses(daemon, &own, &project, first)?;
        if reply.status == 200 {
            Ok(())
        } else {
            Err(format!("choosing answered {}: {}", reply.status, reply.text()).into())
        }
    };
    chosen("human")?;
    let humans = [raised()?, answers()?];
    chosen("agent")?;
    let agents = [raised()?, answers()?];
    let reached = wait_within("the lead's answer", SOON, || {
        let answer = format!("answered your question {question}");
        Ok(requests().iter().any(|request| request.contains(&answer)))
    });
    let ([mine, late], [again, kept]) = (humans, agents);
    let went = [before, mine, late, again, kept, reached.is_ok()];
    Ok((refused, went))
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_question_moves_between_the_lead_and_the_human_as_a_paired_phone_alone_chooses() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = Daemon::start_with(&[("ANTHROPIC_BASE_URL", model.url())]).unwrap();
    let run = || {
        let [lead, worker] = ["lead", "worker"].map(|key| daemon.launch_up(key));
        let (lead, worker) = (lead?.agent_id, worker?.agent_id);
        moves_between(&daemon, [lead.as_str(), worker.as_str()], &|| {
            model.requests()
        })
    };
    let went = run();
    assert_eq!(
        daemon.explained(went).unwrap(),
        ([403; 3], [false, true, false, false, true, true])
    );
}
