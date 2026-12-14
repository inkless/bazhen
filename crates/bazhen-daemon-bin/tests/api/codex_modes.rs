//! Each permission mode on the pinned Codex: the settings it sends are ones that Codex takes,
//! and an agent's command reaches the daemon from the sandbox each gives it.

use std::process::Command;

use bazhen_testkit::fake_responses::FakeResponses;
use serde_json::Value;

use crate::support::{CODEX, Daemon, Res};

/// The values the pinned Codex's `--help` says `flag` takes, as clap lists them.
fn possible_values(help: &str, flag: &str) -> Vec<String> {
    let Some(after) = help.split(flag).nth(1) else {
        return Vec::new();
    };
    let section = after.split("\n  -").next().unwrap_or_default();
    if let Some(listed) = section
        .split("[possible values: ")
        .nth(1)
        .and_then(|rest| rest.split(']').next())
    {
        return listed.split(", ").map(str::to_owned).collect();
    }
    section
        .lines()
        .filter_map(|line| line.trim().strip_prefix("- "))
        .filter_map(|value| value.split(':').next())
        .map(str::to_owned)
        .collect()
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn the_pinned_codex_takes_each_value_its_list_holds_and_no_other() {
    bazhen_test_signal::require_sandbox().unwrap();
    let help = Command::new(CODEX).arg("--help").output().unwrap();
    let help = String::from_utf8_lossy(&help.stdout);
    let takes: Value = serde_json::from_str(include_str!("codex-takes.json")).unwrap();
    let listed = |key: &str| -> Vec<String> {
        takes[key]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect()
    };
    assert_eq!(
        (
            possible_values(&help, "--ask-for-approval <"),
            possible_values(&help, "--sandbox <")
        ),
        (listed("approval_policy"), listed("sandbox_mode")),
        "codex-takes.json and the pinned Codex's --help disagree:\n{help}"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_codex_agent_reaches_the_daemon_from_its_sandbox_in_each_mode_it_takes() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let daemon = Daemon::codex_on(&model, "").unwrap();
    let run = || -> Res<_> {
        let mut reached = Vec::new();
        for mode in ["ask", "auto", "readOnly"] {
            let launched = daemon.launch_codex_in(mode, mode)?;
            let (output, asked) =
                daemon.ran_sandboxed(&model, &launched, ("../cli/bazhen agents whoami", mode))?;
            reached.push((
                mode,
                asked,
                output.contains(launched.agent_id.as_str()),
                output.contains(&format!("{mode}=0")),
                output,
            ));
        }
        Ok(reached)
    };
    let reached = daemon.explained(run()).unwrap();
    assert_eq!(
        reached
            .iter()
            .map(|(mode, asked, known, ok, _)| (*mode, *asked, *known, *ok))
            .collect::<Vec<_>>(),
        [
            ("ask", false, true, true),
            ("auto", false, true, true),
            ("readOnly", false, true, true)
        ],
        "in each mode the agent's sandboxed command reaches the daemon's socket unasked, is \
         known as itself and exits 0: {reached:?}"
    );
}
