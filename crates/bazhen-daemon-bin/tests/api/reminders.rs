//! What an agent told Bazhen's words is reminded of as its memory fills up and once it was
//! shortened, by the real harnesses.

use std::fs;

use bazhen_protocol::agents::{ActivityValue, LaunchAgentResponse};
use bazhen_testkit::fake_anthropic::FakeAnthropic;
use bazhen_testkit::fake_responses::FakeResponses;
use serde_json::{Value, json};

use crate::support::{BANNER, Daemon, Res, UP, requests_on, terminal, wait_within};

pub(super) const NEARLY_FULL: &str = "Leave a handoff, says the owner.";
pub(super) const SHORTENED: &str = "Read the brief again, says the owner.";

/// The size an agent is reminded at, which a turn that says `[[fake:holds:40000]]` passes.
const REMIND_AT: &str = "[memory]\nremind_at = \"30k\"\n";
const FILL: &str = "fill up [[fake:holds:40000]]";

/// Writes the owner's two reminders.
pub(super) fn write_reminders(daemon: &Daemon) -> Res<()> {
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

/// The bodies mailed to `agent`, oldest first.
pub(super) fn mailed(daemon: &Daemon, agent: &str) -> Res<Vec<String>> {
    let mail: Vec<(String, String)> =
        daemon.store_rows("SELECT agent_session_id, body FROM mailbox ORDER BY rowid")?;
    let its = mail.into_iter().filter(|(to, _)| to == agent);
    Ok(its.map(|(_, body)| body).collect())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn mails_each_claude_code_agent_told_bazhens_words_each_reminder_and_one_told_none_neither() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon =
        Daemon::configured_with(&[("ANTHROPIC_BASE_URL", model.url())], REMIND_AT).unwrap();
    let run = || -> Res<_> {
        write_reminders(&daemon)?;
        let launch = |fields: Value| daemon.launch_agent_with(fields);
        let agents = [
            launch(json!({ "idempotencyKey": "told-none", "instructions": "none" }))?,
            launch(json!({ "idempotencyKey": "told-no-preset" }))?,
            launch(json!({ "idempotencyKey": "told-worker", "preset": "worker" }))?,
        ];
        for (at, launched) in agents.iter().enumerate() {
            daemon.agent_shows(launched, BANNER)?;
            let agent = launched.agent_id.as_str();
            let fill = format!("{FILL} agent {at}");
            for (prompt, filled) in [("hello there", false), (fill.as_str(), true)] {
                turn(&daemon, launched, prompt, || model.requests())?;
                wait_within("its status line's size", UP, || {
                    let usage = daemon.shown_agent(agent)?.usage;
                    let used = usage.and_then(|u| u.context_used_percent);
                    Ok(used.is_some_and(|percent| (percent > 0.0) == filled))
                })?;
            }
            // The first is told none, and is sent nothing to wait for.
            let told = at > 0;
            if told {
                wait_within("the model sent the first reminder", UP, || {
                    let requests = model.requests();
                    Ok(requests
                        .iter()
                        .any(|r| r.contains(&fill) && r.contains(NEARLY_FULL)))
                })?;
                daemon.doing_becomes(agent, ActivityValue::Idle, UP)?;
            }
            daemon.prompt(launched, "/compact")?;
            wait_within("its memory shortened", UP, || {
                let transcript = daemon.transcript(agent)?;
                let second = !told || mailed(&daemon, agent)?.len() == 2;
                Ok(transcript.contains("compact_boundary") && second)
            })?;
            // A turn after it: the session's start on its shortened memory has been heard.
            turn(&daemon, launched, &format!("go on, agent {at}"), || {
                model.requests()
            })?;
        }
        let ids = agents.each_ref().map(|a| a.agent_id.as_str());
        let mail = [
            mailed(&daemon, ids[0])?,
            mailed(&daemon, ids[1])?,
            mailed(&daemon, ids[2])?,
        ];
        let logs = agents.each_ref().map(|a| logged(&daemon, a));
        Ok((mail, logs))
    };
    let (mail, logs) = daemon.explained(run()).unwrap();
    let both = [NEARLY_FULL, SHORTENED].map(str::to_owned).to_vec();
    let sent = LOGGED.map(str::to_owned).to_vec();
    assert_eq!(
        (mail, logs),
        ([vec![], both.clone(), both], [vec![], sent.clone(), sent])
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
        // Codex's request for a title carries the first prompt too, on a thread of its own.
        let turns = || requests_on(&model, &thread);
        for prompt in ["hello there", FILL] {
            turn(&daemon, &worker, prompt, turns)?;
        }
        sent(0)?;
        turn(&daemon, &worker, "after filling", turns)?;
        let nearly = as_developer(&model, "after filling", NEARLY_FULL);
        daemon.codex_request("thread/compact/start", &json!({ "threadId": thread }))?;
        sent(1)?;
        daemon.doing_becomes(agent, ActivityValue::Idle, UP)?;
        turn(&daemon, &worker, "after shortening", turns)?;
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
