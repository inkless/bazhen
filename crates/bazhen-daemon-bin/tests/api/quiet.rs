//! An agent whose model goes quiet in the middle of its work is told of once, and one that is
//! silent for a reason of its own never is, by the real harnesses.

use std::fs::OpenOptions;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::process::Command;

use bazhen_protocol::agents::{ActivityValue, LaunchAgentResponse};
use bazhen_protocol::mail::{Attention, AttentionCloseReason, AttentionKind, AttentionState};
use bazhen_protocol::stream::AttachmentMode;
use bazhen_testkit::fake_anthropic::FakeAnthropic;
use bazhen_testkit::fake_responses::FakeResponses;

use crate::support::{Daemon, Res, UP, terminal, wait_within};

/// Sets the time after which an agent has gone quiet, past what a step of one that goes on takes.
const AFTER: &str = "BAZHEN_QUIET_AFTER_MS";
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

/// Of each item that said an agent had gone quiet, whether it was of the one whose model did, its
/// state and why it closed.
type Told = Vec<(bool, AttentionState, Option<AttentionCloseReason>)>;

/// One item, of the agent whose model went quiet, closed as it went on.
fn told_once() -> Told {
    let superseded = Some(AttentionCloseReason::Superseded);
    vec![(true, AttentionState::Closed, superseded)]
}

/// Has one agent finish a turn, one run a command by `runs`, one wait for the human's leave to
/// run `asked`, and one wait for its model until after it has gone quiet and then go on. Answers the
/// second and the third too.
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
    Ok((told, [busy, asking]))
}

/// Has the human stop the agent's turn with Esc, which Codex's server would otherwise wait for as it
/// stops.
fn interrupted(daemon: &Daemon, launched: &LaunchAgentResponse) -> Res<()> {
    let view = daemon.view(&terminal(launched)?, AttachmentMode::Interactive)?;
    view.drive()?;
    view.type_text("\u{1b}")?;
    let idle = daemon.doing_becomes(launched.agent_id.as_str(), ActivityValue::Idle, UP);
    view.close();
    idle
}

/// Waits until each command `RUNS` started has ended. Codex leaves them running once their turn is
/// over, so each time the pipe opens here, and closes, those that read it find its end.
fn ended(daemon: &Daemon) -> Res<()> {
    let held = Path::new(&daemon.work()).join(HELD);
    wait_within("the commands to end", UP, || {
        let opened = OpenOptions::new()
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(&held);
        match opened {
            Ok(_) => Ok(false),
            Err(err) if err.raw_os_error() == Some(libc::ENXIO) => Ok(true),
            Err(err) => Err(err.into()),
        }
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn tells_once_of_a_claude_code_agent_whose_model_goes_quiet_and_of_no_other() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon =
        Daemon::start_with(&[("ANTHROPIC_BASE_URL", model.url()), (AFTER, "8000")]).unwrap();
    let ran = told_of(
        &daemon,
        |key| daemon.launch_up(key),
        (
            &format!("[[fake:bash:{RUNS}]]"),
            "[[fake:bash:touch asked-for]]",
        ),
    );
    let (told, [busy, _]) = daemon.explained(ran).unwrap();
    let doing = daemon.doing(busy.agent_id.as_str()).unwrap();
    assert_eq!((told, doing), (told_once(), Some(ActivityValue::Working)));
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn tells_once_of_a_codex_agent_whose_model_goes_quiet_and_of_no_other() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let daemon = Daemon::codex_on_with(&model, &[(AFTER, "6000")], "").unwrap();
    let ran = told_of(
        &daemon,
        |key| daemon.launch_codex(key, None),
        (
            &format!("[[fake:sandboxed:{RUNS}]]"),
            "[[fake:shell:touch asked-for]]",
        ),
    );
    // Codex hands a command back to its model after 10 s, well past the time to go quiet, and the
    // turn of the agent that runs one ends then.
    let (told, [_, asking]) = daemon.explained(ran).unwrap();
    assert_eq!(told, told_once());
    daemon.explained(interrupted(&daemon, &asking)).unwrap();
    daemon.explained(ended(&daemon)).unwrap();
}
