//! An agent whose model goes quiet in the middle of its work is told of once, and one that is
//! silent for a reason of its own never is, by the real harnesses.

use std::path::Path;
use std::process::Command;

use bazhen_protocol::agents::{ActivityValue, LaunchAgentResponse};
use bazhen_protocol::mail::{Attention, AttentionCloseReason, AttentionKind, AttentionState};
use bazhen_protocol::stream::AttachmentMode;
use bazhen_testkit::fake_anthropic::FakeAnthropic;
use bazhen_testkit::fake_responses::FakeResponses;

use crate::support::{Daemon, Res, UP, terminal, wait_within};

/// The time after which these agents have gone quiet: past what a step of one that goes on takes.
const AFTER: (&str, &str) = ("BAZHEN_QUIET_AFTER_MS", "8000");
/// A reply that comes well after its agent has gone quiet.
const LATE: &str = "[[fake:slow:20000]] go";

/// A command that never ends: it reads the pipe `HELD` in the work directory, which nobody writes.
const RUNS: &str = "cat held";
const HELD: &str = "held";

/// The items that say an agent has gone quiet, open or closed.
fn quiet(daemon: &Daemon) -> Res<Vec<Attention>> {
    let items = daemon.state()?.attention.into_iter();
    Ok(items.filter(|a| a.kind == AttentionKind::Quiet).collect())
}

/// What was told of the agents: of each item that said one had gone quiet, whether it was of the
/// one whose model did, its state and why it closed; and what the one running a command is doing.
type Told = (
    Vec<(bool, AttentionState, Option<AttentionCloseReason>)>,
    Option<ActivityValue>,
);

/// One item, of the agent whose model went quiet, closed as it went on.
fn told_once() -> Told {
    let superseded = Some(AttentionCloseReason::Superseded);
    (
        vec![(true, AttentionState::Closed, superseded)],
        Some(ActivityValue::Working),
    )
}

/// Has one agent finish a turn, one run a command by `runs`, one wait for the human's leave to
/// run `asked`, and one wait for its model until after it has gone quiet and then go on. The second
/// and the third are still in their turns.
fn told_of(
    daemon: &Daemon,
    launch: impl Fn(&str) -> Res<LaunchAgentResponse>,
    (runs, asked): (&str, &str),
) -> Res<(Told, [LaunchAgentResponse; 2])> {
    let held = Path::new(&daemon.work()).join(HELD);
    let made = Command::new("mkfifo").arg(&held).status()?;
    if !made.success() {
        return Err(format!("mkfifo {}: {made}", held.display()).into());
    }
    let [done, busy, asking, late] = [
        launch("done")?,
        launch("busy")?,
        launch("asking")?,
        launch("late")?,
    ];
    let busy_id = busy.agent_id.as_str();
    daemon.prompt(&done, "hello from bazhen")?;
    daemon.prompt(&busy, runs)?;
    daemon.doing_becomes(busy_id, ActivityValue::Working, UP)?;
    daemon.prompt(&asking, asked)?;
    wait_within("the agent to ask for leave", UP, || {
        Ok(!daemon.open_naming("asked-for")?.is_empty())
    })?;
    daemon.prompt(&late, LATE)?;
    let of_late = |state| {
        let mut items = quiet(daemon)?.into_iter();
        Ok(items.any(|a| a.agent_id == late.agent_id && a.state == state))
    };
    wait_within("the item to open", UP, || of_late(AttentionState::Open))?;
    wait_within("the item to close", UP, || of_late(AttentionState::Closed))?;
    let told = quiet(daemon)?
        .into_iter()
        .map(|a| (a.agent_id == late.agent_id, a.state, a.close_reason))
        .collect();
    let doing = daemon.doing(busy_id)?;
    Ok(((told, doing), [busy, asking]))
}

/// Has the human stop the agent's turn with Esc, which Codex's server would otherwise wait for as it
/// stops. Ctrl-C only asks what to do with a command that runs.
fn interrupted(daemon: &Daemon, launched: &LaunchAgentResponse) -> Res<()> {
    let view = daemon.view(&terminal(launched)?, AttachmentMode::Interactive)?;
    view.drive()?;
    view.type_text("\u{1b}")?;
    let idle = daemon.doing_becomes(launched.agent_id.as_str(), ActivityValue::Idle, UP);
    view.close();
    idle
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn tells_once_of_a_claude_code_agent_whose_model_goes_quiet_and_of_no_other() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = Daemon::start_with(&[("ANTHROPIC_BASE_URL", model.url()), AFTER]).unwrap();
    let ran = told_of(
        &daemon,
        |key| daemon.launch_up(key),
        (
            &format!("[[fake:bash:{RUNS}]]"),
            "[[fake:bash:touch asked-for]]",
        ),
    );
    let (told, _) = daemon.explained(ran).unwrap();
    assert_eq!(told, told_once());
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn tells_once_of_a_codex_agent_whose_model_goes_quiet_and_of_no_other() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let daemon = Daemon::codex_on_with(&model, &[AFTER], "").unwrap();
    let ran = told_of(
        &daemon,
        |key| daemon.launch_codex(key, None),
        (
            &format!("[[fake:sandboxed:{RUNS}]]"),
            "[[fake:shell:touch asked-for]]",
        ),
    );
    let (told, in_turns) = daemon.explained(ran).unwrap();
    assert_eq!(told, told_once());
    for launched in &in_turns {
        daemon.explained(interrupted(&daemon, launched)).unwrap();
    }
}
