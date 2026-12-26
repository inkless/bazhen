//! What an agent from a preset is reminded of as its memory fills up and once it was shortened, by the
//! real harnesses.

use std::fs;

use bazhen_protocol::agents::{ActivityValue, LaunchAgentResponse};
use bazhen_testkit::fake_anthropic::FakeAnthropic;
use bazhen_testkit::fake_responses::FakeResponses;
use serde_json::{Value, json};

use crate::support::{BANNER, Daemon, Res, UP, terminal, wait_within};

const NEARLY_FULL: &str = "Leave a handoff, says the owner.";
const SHORTENED: &str = "Read the brief again, says the owner.";

/// The size an agent is reminded at, which a turn that says `[[fake:holds:40000]]` passes.
const REMIND_AT: &str = "[memory]\nremind_at = \"30k\"\n";
const FILL: &str = "fill up [[fake:holds:40000]]";

/// Writes the owner's two reminders.
fn write_reminders(daemon: &Daemon) -> Res<()> {
    let folder = daemon.home.join("config/reminders");
    fs::create_dir_all(&folder)?;
    fs::write(folder.join("nearly-full.md"), NEARLY_FULL)?;
    fs::write(folder.join("shortened.md"), SHORTENED)?;
    Ok(())
}

/// Submits `prompt` and waits until the agent has taken the turn and is idle, a request to the
/// model that says `prompt` among `requests`.
fn turn(
    daemon: &Daemon,
    launched: &LaunchAgentResponse,
    prompt: &str,
    requests: impl Fn() -> Vec<String>,
) -> Res<()> {
    daemon.prompt(launched, prompt)?;
    wait_within(&format!("the turn of {prompt:?}"), UP, || {
        Ok(requests().iter().any(|r| r.contains(prompt)))
    })?;
    daemon.doing_becomes(launched.agent_id.as_str(), ActivityValue::Idle, UP)
}

/// The daemon's log lines that say the agent was sent a reminder, from the agent's id on.
fn logged(daemon: &Daemon, launched: &LaunchAgentResponse) -> Vec<String> {
    let id = launched.agent_id.as_str();
    let log = daemon.log();
    let sent = log.lines().filter(|line| line.contains("sent it"));
    sent.filter_map(|line| Some(line.split_once(id)?.1.trim_end().to_owned()))
        .collect()
}

const LOGGED: [&str; 2] = [
    "'s memory is nearly full: sent it reminders/nearly-full.md",
    "'s memory was shortened: sent it reminders/shortened.md",
];

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn mails_a_claude_code_agent_in_a_role_each_reminder_and_a_plain_one_none() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon =
        Daemon::configured_with(&[("ANTHROPIC_BASE_URL", model.url())], REMIND_AT).unwrap();
    let run = || -> Res<_> {
        write_reminders(&daemon)?;
        let plain = daemon.launch_agent("plain")?;
        let worker =
            daemon.launch_agent_with(json!({ "idempotencyKey": "worker", "preset": "worker" }))?;
        for launched in [&plain, &worker] {
            daemon.agent_shows(launched, BANNER)?;
            let agent = launched.agent_id.as_str();
            for (prompt, filled) in [("hello there", false), (FILL, true)] {
                turn(&daemon, launched, prompt, || model.requests())?;
                wait_within("its status line's size", UP, || {
                    let usage = daemon.shown_agent(agent)?.usage;
                    let used = usage.and_then(|u| u.context_used_percent);
                    Ok(used.is_some_and(|percent| (percent > 0.0) == filled))
                })?;
            }
        }
        let read = |text: &str| {
            wait_within(&format!("the model sent {text:?}"), UP, || {
                Ok(model.requests().iter().any(|r| r.contains(text)))
            })
        };
        read(NEARLY_FULL)?;
        daemon.doing_becomes(worker.agent_id.as_str(), ActivityValue::Idle, UP)?;
        daemon.prompt(&worker, "/compact")?;
        read(SHORTENED)?;
        let mail: Vec<(String, String)> =
            daemon.store_rows("SELECT agent_session_id, body FROM mailbox ORDER BY rowid")?;
        Ok((mail, logged(&daemon, &worker), worker.agent_id.to_string()))
    };
    let (mail, log, worker) = daemon.explained(run()).unwrap();
    assert_eq!(
        (mail, log),
        (
            [NEARLY_FULL, SHORTENED]
                .map(|text| (worker.clone(), text.to_owned()))
                .to_vec(),
            LOGGED.map(str::to_owned).to_vec()
        )
    );
}

/// How often the model's latest turn was sent `text` as a developer's words.
fn as_developer(model: &FakeResponses, prompt: &str, text: &str) -> usize {
    let requests = model.requests();
    let turn = requests.iter().rev().find(|r| r.contains(prompt));
    let request: Option<Value> = turn.and_then(|r| serde_json::from_str(r).ok());
    let items = request.as_ref().and_then(|r| r.get("input")?.as_array());
    items
        .into_iter()
        .flatten()
        .filter(|item| {
            let role = item.get("role").and_then(Value::as_str);
            role == Some("developer") && item.to_string().contains(text)
        })
        .count()
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn puts_each_reminder_on_a_codex_agents_thread_unseen_on_its_screen_and_queues_no_mail() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let daemon = Daemon::codex_on(&model, REMIND_AT).unwrap();
    let run = || -> Res<_> {
        write_reminders(&daemon)?;
        let worker = daemon.launch_codex("codex-worker", Some("worker"))?;
        let agent = worker.agent_id.as_str();
        let thread = daemon
            .shown_agent(agent)?
            .external_ref
            .ok_or("no thread bound")?
            .id;
        let sent = |file: usize| {
            wait_within(LOGGED[file], UP, || {
                Ok(logged(&daemon, &worker).get(file).is_some())
            })
        };
        for prompt in ["hello there", FILL] {
            turn(&daemon, &worker, prompt, || model.requests())?;
        }
        sent(0)?;
        turn(&daemon, &worker, "after filling", || model.requests())?;
        let nearly = as_developer(&model, "after filling", NEARLY_FULL);
        daemon.codex_request("thread/compact/start", &json!({ "threadId": thread }))?;
        sent(1)?;
        daemon.doing_becomes(agent, ActivityValue::Idle, UP)?;
        turn(&daemon, &worker, "after shortening", || model.requests())?;
        let shortened = as_developer(&model, "after shortening", SHORTENED);
        let screen = daemon.screen(&terminal(&worker)?)?;
        let shown = [NEARLY_FULL, SHORTENED].map(|text| screen.contains(text));
        let mail: Vec<(String, String)> =
            daemon.store_rows("SELECT agent_session_id, body FROM mailbox")?;
        Ok(((nearly, shortened), logged(&daemon, &worker), shown, mail))
    };
    assert_eq!(
        daemon.explained(run()).unwrap(),
        (
            (1, 1),
            LOGGED.map(str::to_owned).to_vec(),
            [false, false],
            vec![]
        )
    );
}
