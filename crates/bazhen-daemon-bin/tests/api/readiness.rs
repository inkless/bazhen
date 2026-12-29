//! Claude Code launched in a folder it hasn't been told to trust stops at its trust question,
//! which only the human answers: the daemon waits, says so past its deadline, and types nothing.

use std::fs;
use std::time::{Duration, Instant};

use bazhen_protocol::agents::AgentState;
use bazhen_protocol::mail::{Attention, AttentionCloseReason, AttentionKind, AttentionState};
use bazhen_protocol::stream::AttachmentMode;
use bazhen_testkit::fake_anthropic::FakeAnthropic;
use serde_json::json;

use crate::support::{Daemon, Res, UP, View, terminal, wait_within};

/// The trust question, and its answer that trusts the folder, chosen.
const QUESTION: &str = "trust this folder";
const TRUSTING: &str = "❯ Yes, I trust this folder";
/// The question's first answer, chosen.
const LEAVING: &str = "❯ No, exit";

/// How many times the human presses Down, and how long each press is given to move the choice.
const PRESSES: u32 = 3;
const MOVES_WITHIN: Duration = Duration::from_secs(5);

/// Presses Down in `view` until the dialog on `terminal` has the trusting answer chosen. Claude Code
/// now and then takes no notice of a Down the terminal has handed it, about one press in 40 under
/// load, so the human presses again while the first answer is still chosen, `PRESSES` times at
/// most.
fn choose_trusting(daemon: &Daemon, terminal: &str, view: &View) -> Res<()> {
    let started = Instant::now();
    let mut presses = 0;
    let mut last_press = started;
    let mut screen = String::new();
    while started.elapsed() < UP {
        screen = daemon.screen(terminal)?;
        if screen.contains(TRUSTING) {
            return Ok(());
        }
        let unmoved = screen.contains(LEAVING) && last_press.elapsed() >= MOVES_WITHIN;
        if presses == 0 || (unmoved && presses < PRESSES) {
            view.type_text("\x1b[B")?;
            presses += 1;
            last_press = Instant::now();
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(format!("{presses} Down presses never chose {TRUSTING:?}, showing:\n{screen}").into())
}

/// The agent's open or closed `stuck_starting` items.
fn stuck(daemon: &Daemon, agent: &str) -> Res<Vec<Attention>> {
    Ok(daemon
        .state()?
        .attention
        .into_iter()
        .filter(|a| a.agent_id.as_str() == agent && a.kind == AttentionKind::StuckStarting)
        .collect())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn waits_at_the_trust_question_says_so_past_its_deadline_and_runs_once_the_human_answers() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = Daemon::configured_with(
        &[("ANTHROPIC_BASE_URL", model.url())],
        "[agents]\nstart_deadline_seconds = 2\n",
    )
    .unwrap();
    // Beside the work directory, which no harness has been told to trust. It is a repository of its
    // own, as Claude Code asks about the one a folder is in, and Codex's sandbox leaves an empty
    // `.git` in the temporary folder above.
    let elsewhere = daemon.home.join("claude-elsewhere");
    fs::create_dir_all(elsewhere.join(".git")).unwrap();
    let launched = daemon
        .launch_agent_with(json!({ "idempotencyKey": "untrusted", "cwd": elsewhere }))
        .unwrap();
    let agent = launched.agent_id.to_string();
    daemon.agent_shows(&launched, QUESTION).unwrap();
    wait_within("the agent said stuck", Duration::from_secs(15), || {
        Ok(stuck(&daemon, &agent)?.len() == 1)
    })
    .unwrap();
    let item = stuck(&daemon, &agent).unwrap().remove(0);
    let waiting = (
        daemon.shown_agent(&agent).unwrap().state,
        item.state,
        // What it says whether or not the terminal had answered by the deadline, as a slow
        // computer's may not have: the daemon's own tests hold each text.
        item.summary.contains("for a dialog to answer"),
        // Nothing answered it while the daemon waited.
        daemon
            .screen(&terminal(&launched).unwrap())
            .unwrap()
            .contains(QUESTION),
    );

    let view = daemon
        .view(&terminal(&launched).unwrap(), AttachmentMode::Interactive)
        .unwrap();
    view.drive().unwrap();
    // The question's first answer, the one a bare Enter takes, is "No, exit": a blind Enter ends
    // the agent. The human moves to trusting the folder first.
    choose_trusting(&daemon, &terminal(&launched).unwrap(), &view).unwrap();
    view.type_text("\r").unwrap();
    daemon.agent_running(&agent).unwrap();
    let item = stuck(&daemon, &agent).unwrap().remove(0);
    view.close();
    assert_eq!(
        (waiting, (item.state, item.close_reason)),
        (
            (AgentState::Starting, AttentionState::Open, true, true),
            (
                AttentionState::Closed,
                Some(AttentionCloseReason::AnsweredInTui)
            )
        )
    );
}
