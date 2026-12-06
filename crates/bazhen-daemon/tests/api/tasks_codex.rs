//! What a launched Codex agent is told about the fleet.

use bazhen_testkit::fake_responses::FakeResponses;

use crate::support::{Daemon, Res, UP, wait_within};

/// A line of the instructions every agent Bazhen launches is given.
const FLEET_LINE: &str = "You are an agent in a Bazhen fleet";

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn tells_codex_about_the_fleet_in_its_threads_first_item() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let daemon = Daemon::codex_on(&model, "").unwrap();
    let run = || -> Res<()> {
        let launched = daemon.launch_codex("codex", None)?;
        daemon.mail(launched.agent_id.as_str(), "hello", "Say hello.")?;
        wait_within("the fleet's instructions sent to the model", UP, || {
            Ok(model.requests().iter().any(|r| r.contains(FLEET_LINE)))
        })
    };
    daemon.explained(run()).unwrap();
}
