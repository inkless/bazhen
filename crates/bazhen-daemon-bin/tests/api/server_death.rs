//! A Claude Code agent whose holder ends while the daemon runs: lost, then relaunched on a new
//! terminal, on its session if it has a turn to resume, and on a fresh one if asked.

use std::time::Duration;

use bazhen_protocol::agents::{Agent, AgentState, LaunchAgentResponse};
use bazhen_protocol::mail::MailboxState;
use bazhen_protocol::shells::TuiTheme;
use bazhen_protocol::stream::AttachmentMode;
use bazhen_testkit::fake_anthropic::FakeAnthropic;
use serde_json::json;

use crate::support::{BANNER, Daemon, Res, Size, UP, terminal, wait_within};

/// Past mail woken on a session that has just started.
const TURN: Duration = Duration::from_secs(60);

/// Ends the agent's terminal from outside the daemon, and waits until the daemon calls it lost:
/// the agent as it was then.
fn lost(daemon: &Daemon, launched: &LaunchAgentResponse) -> Res<Agent> {
    let agent = launched.agent_id.as_str();
    daemon.end_terminal(&terminal(launched)?)?;
    daemon.agent_becomes(agent, AgentState::Lost)?;
    daemon.shown_agent(agent)
}

/// Relaunches the lost agent at its generation with `fields`: the answer's status.
fn relaunch(daemon: &Daemon, lost: &Agent, key: &str, mut fields: serde_json::Value) -> Res<u16> {
    if let Some(fields) = fields.as_object_mut() {
        fields.insert("generation".to_owned(), json!(lost.generation));
    }
    daemon.agent_verb(lost.id.as_str(), "relaunch", key, fields)
}

/// Waits until the agent's terminal now shows `text`, within `UP`.
fn shows(daemon: &Daemon, agent: &str, text: &str) -> Res<()> {
    wait_within(&format!("{text:?} on {agent}'s terminal"), UP, || {
        Ok(daemon.screen(&daemon.terminal_of(agent)?)?.contains(text))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn offers_a_lost_agent_that_never_had_a_turn_only_a_fresh_session_and_starts_one_when_asked() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = Daemon::start_with(&[("ANTHROPIC_BASE_URL", model.url())]).unwrap();
    let run = || -> Res<_> {
        let launched = daemon.launch_up("agent")?;
        let agent = launched.agent_id.to_string();
        daemon.agent_running(&agent)?;
        let lost = lost(&daemon, &launched)?;
        let resumed = relaunch(&daemon, &lost, "resume", json!({ "fresh": false }))?;
        let fresh = relaunch(&daemon, &lost, "fresh", json!({ "fresh": true }))?;
        daemon.agent_running(&agent)?;
        let after = daemon.shown_agent(&agent)?;
        shows(&daemon, &agent, BANNER)?;
        // Idle on its new session, it is woken for mail with nothing typed into it.
        let mail = daemon.mail(&agent, "after-fresh", "hello, new session")?;
        daemon.message_becomes(&mail, MailboxState::Delivered, TURN)?;
        Ok((
            lost.resumable,
            resumed,
            fresh,
            after.state,
            after.external_ref.map(|r| r.id) == lost.external_ref.map(|r| r.id),
        ))
    };
    assert_eq!(
        daemon.explained(run()).unwrap(),
        (false, 409, 200, AgentState::Running, false),
        "not resumable, so a resume refused and a fresh session started, which takes mail"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn relaunches_a_lost_agent_on_a_new_terminal_on_its_session_with_mail_sent_while_it_was_lost() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = Daemon::start_with(&[("ANTHROPIC_BASE_URL", model.url())]).unwrap();
    let run = || -> Res<_> {
        let launched = daemon.launch_up("agent")?;
        let agent = launched.agent_id.to_string();
        daemon.agent_running(&agent)?;
        daemon.prompt(&launched, "remember this line")?;
        // A session with no turn on disk has nothing to resume.
        wait_within("the turn in its transcript", UP, || {
            Ok(daemon.transcript(&agent)?.contains(r#""type":"assistant""#))
        })?;
        let lost = lost(&daemon, &launched)?;
        let mail = daemon.mail(&agent, "while-lost", "hello again")?;
        let asked = format!("{:.3}", jiff::Timestamp::now());
        daemon.choose_theme("light")?;
        let status = relaunch(&daemon, &lost, "relaunch", json!({}))?;
        daemon.agent_running(&agent)?;
        let relaunched = daemon.shown_agent(&agent)?;
        // The resumed session shows the conversation it had before its terminal ended.
        shows(&daemon, &agent, "remember this line")?;
        // The prompt was typed in a view of 100x30, the size the lost terminal last had. Watching
        // leaves a terminal's size alone, so it is told the one the agent started at.
        let now = daemon.terminal_of(&agent)?;
        let phone = Size { cols: 50, rows: 60 };
        let watching = daemon.attached_view(&now, AttachmentMode::Observe, phone)?;
        daemon.message_becomes(&mail, MailboxState::Delivered, TURN)?;
        Ok((
            (lost.resumable, status, relaunched.state),
            (
                relaunched.terminal_id != lost.terminal_id,
                watching.told_sizes()?,
            ),
            (
                relaunched.generation,
                lost.generation.map(|g| g + 1),
                relaunched.external_ref.map(|r| r.id),
                lost.external_ref.map(|r| r.id),
            ),
            relaunched.theme,
            // What the lost process was last doing is gone with it; only the new one's can show.
            relaunched.activity.filter(|a| a.observed_at < asked),
        ))
    };
    let (started, new_terminal, (generation, next, session, before), theme, stale) =
        daemon.explained(run()).unwrap();
    assert!(before.is_some(), "the lost agent had a session to resume");
    assert_eq!(
        (started, new_terminal, generation, session, theme, stale),
        (
            (true, 200, AgentState::Running),
            (true, vec![(100, 30)]),
            next,
            before,
            TuiTheme::Light,
            None
        ),
        "resumable, relaunched on a new terminal of the lost one's size, at the next generation, \
         on its session, light, and showing nothing its lost process did"
    );
}
