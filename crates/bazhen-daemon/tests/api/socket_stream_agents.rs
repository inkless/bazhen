//! Streams on the daemon's socket asked for by an agent: refused by the token it presents, or by
//! its process tree when it presents nothing.

use std::fs;
use std::time::Duration;

use bazhen_testkit::fake_anthropic::FakeAnthropic;

use crate::support::{Daemon, Outcome, Res, UP, wait_within};

/// What the daemon says to an agent's upgrade.
const REFUSAL: &str = "an agent can't open a stream";

/// Past a turn that runs a command, once the human has answered it.
const TURN: Duration = Duration::from_secs(60);

/// How the daemon, with `env`, answers upgrades of a program agent's terminal and of the event
/// stream: the agent's to its terminal, the human's to the events, and the agent's to the events.
fn answers(env: &[(&str, &str)]) -> Res<(Outcome, Outcome, Outcome)> {
    let daemon = Daemon::start_with(env)?;
    let run = || -> Res<_> {
        let (agent, terminal) =
            daemon.program(&["sh", "-c", "echo on-the-socket; exec sleep 600"])?;
        let token = daemon.token_of(&agent)?;
        let as_agent = [("bazhen-agent-token", token.as_str())];
        let stream = format!("/v1/terminals/{terminal}/stream");
        let state = daemon.state()?;
        let events = format!("/v1/events?epoch={}&after=0", state.epoch);
        Ok((
            daemon.socket_outcome(&stream, &as_agent)?,
            daemon.socket_outcome(&events, &[])?,
            daemon.socket_outcome(&events, &as_agent)?,
        ))
    };
    daemon.explained(run())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_a_terminal_and_the_events_to_its_agent_by_its_token_with_pairing_auto_or_always() {
    bazhen_test_signal::require_sandbox().unwrap();
    let refused = Outcome::Refused(403, REFUSAL.to_owned());
    for env in [&[][..], &[("BAZHEN_PAIRING", "always")][..]] {
        assert_eq!(
            answers(env).unwrap(),
            (refused.clone(), Outcome::Open, refused.clone()),
            "the agent refused its terminal and the events, which the human opens, with {env:?}"
        );
    }
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_a_stream_to_a_process_an_agent_runs_by_its_process_tree_alone_presenting_nothing() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = Daemon::start_with(&[("ANTHROPIC_BASE_URL", model.url())]).unwrap();
    // Every upgrade passes the same check, and `events follow` needs no terminal of its own.
    // One let in would follow until the daemon stops, printing nothing, so the wait fails.
    let command = "env -u BAZHEN_AGENT_ID -u BAZHEN_AGENT_AUTH_FILE bazhen events follow > follow-probe.txt 2>&1";
    let out = daemon.home.join("work/follow-probe.txt");
    let run = || -> Res<String> {
        let asker = daemon.launch_up("asker")?.agent_id.to_string();
        daemon.mail(&asker, "probe", &format!("[[fake:bash:{command}]]"))?;
        wait_within("the ask to run it", UP, || {
            Ok(daemon.open_naming(command)?.len() == 1)
        })?;
        for item in daemon.open_naming(command)? {
            daemon.answer(&item, "allow-probe", "allow")?;
        }
        let mut printed = String::new();
        wait_within("its output", TURN, || {
            printed = fs::read_to_string(&out).unwrap_or_default();
            Ok(!printed.is_empty())
        })?;
        Ok(printed)
    };
    let printed = daemon.explained(run()).unwrap();
    assert!(printed.contains(REFUSAL), "{printed}");
}
