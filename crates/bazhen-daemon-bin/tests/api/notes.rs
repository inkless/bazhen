//! An agent that leaves a command running and ends its turn: the note the command sends it, when
//! its time comes, wakes it, though the daemon was started again meanwhile.

use std::fs;
use std::time::Duration;

use bazhen_protocol::agents::{ActivityValue, LaunchAgentResponse};
use bazhen_protocol::mail::MailboxState;
use bazhen_testkit::fake_anthropic::FakeAnthropic;
use bazhen_testkit::fake_responses::FakeResponses;
use serde_json::Value;

use crate::support::{Daemon, Res, wait_within};

/// Past an agent's start and its first turn, or a daemon's start and its agent's next one.
const TURN: Duration = Duration::from_secs(60);

const HEADER: &str = "A note you left yourself:";
const LAST: &str = "That is all.";

/// What came of the note.
#[derive(Debug, PartialEq, Eq)]
struct Came {
    /// The exit code of the send.
    sent: String,
    /// Whether the model had it before its time, and how often it stands in what the agent was
    /// told, once a later message has reached the model too.
    early: bool,
    times: usize,
}

/// Has the agent run a command by the model's `marker`, allowed by the human, that sends it a note
/// once its time comes, which is after its turn ended and the daemon was started again. The command
/// runs on until the note was counted: Claude Code takes a turn of its own when one ends, which
/// would take the note along.
fn left_itself_a_note(
    daemon: &mut Daemon,
    launched: &LaunchAgentResponse,
    marker: &str,
    requests: &dyn Fn() -> Vec<String>,
) -> Res<Came> {
    let agent = launched.agent_id.as_str();
    fs::write(
        daemon.in_work("later.sh"),
        format!(
            "until test -e now; do sleep 0.2; done\n\
             ../cli/bazhen agents send {agent} 'check the build'\n\
             echo $? >sent\n\
             until test -e over; do sleep 0.2; done\n"
        ),
    )?;
    let leaves = daemon.mail(agent, "leave", &format!("[[fake:{marker}:sh later.sh]]"))?;
    let item = daemon.open_item_for("later.sh")?;
    daemon.answer(&item, "allow", "allow")?;
    daemon.message_becomes(&leaves, MailboxState::Delivered, TURN)?;
    daemon.doing_becomes(agent, ActivityValue::Idle, TURN)?;
    daemon.crash()?;
    daemon.restart()?;

    let holds = |text: &str| requests().iter().any(|r| r.contains(text));
    let early = holds(HEADER);
    fs::write(daemon.in_work("now"), "")?;
    let mut sent = String::new();
    wait_within("the command to send its note", TURN, || {
        sent = fs::read_to_string(daemon.in_work("sent")).unwrap_or_default();
        Ok(sent.ends_with('\n'))
    })?;
    let sent = sent.trim().to_owned();
    if sent != "0" {
        fs::write(daemon.in_work("over"), "")?;
        return Ok(Came {
            sent,
            early,
            times: 0,
        });
    }
    wait_within("the note to reach the model", TURN, || Ok(holds(HEADER)))?;

    daemon.doing_becomes(agent, ActivityValue::Idle, TURN)?;
    daemon.mail(agent, "last", LAST)?;
    wait_within("the last message to reach the model", TURN, || {
        Ok(holds(LAST))
    })?;
    fs::write(daemon.in_work("over"), "")?;
    let requests = requests();
    let read = requests.iter().rfind(|r| r.contains(LAST));
    Ok(Came {
        sent,
        early,
        times: read.map_or(Ok(0), |r| times_told(r))?,
    })
}

/// How often the note stands in what the agent was told, in the model's `request`: the stand-in
/// model's own replies repeat what it read.
fn times_told(request: &str) -> Res<usize> {
    let request: Value = serde_json::from_str(request)?;
    let said = ["messages", "input"]
        .iter()
        .find_map(|key| request.get(key)?.as_array())
        .ok_or("the request holds no messages")?;
    Ok(said
        .iter()
        .filter(|m| m.get("role").and_then(Value::as_str) != Some("assistant"))
        .map(|m| m.to_string().matches(HEADER).count())
        .sum())
}

fn once() -> Came {
    Came {
        sent: "0".to_owned(),
        early: false,
        times: 1,
    }
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_note_a_claude_code_agent_left_itself_wakes_it_when_its_time_comes_after_a_daemon_restart() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let mut daemon = Daemon::start_with(&[("ANTHROPIC_BASE_URL", model.url())]).unwrap();
    let mut run = || {
        let launched = daemon.launch_up("timer")?;
        left_itself_a_note(&mut daemon, &launched, "background", &|| model.requests())
    };
    let came = run();
    assert_eq!(daemon.explained(came).unwrap(), once());
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_note_a_codex_agent_left_itself_wakes_it_when_its_time_comes_after_a_daemon_restart() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let mut daemon = Daemon::codex_on(&model, "").unwrap();
    let mut run = || {
        let launched = daemon.launch_codex("timer", None)?;
        left_itself_a_note(&mut daemon, &launched, "shell", &|| model.requests())
    };
    let came = run();
    assert_eq!(daemon.explained(came).unwrap(), once());
}
