//! Each permission mode on the pinned Codex: the settings it sends are ones that Codex takes,
//! and how an agent reaches the daemon in each: the sandbox refuses the daemon's socket to its
//! commands, so a command reaches it only by an escalation the human approves, while the tools of
//! the `bazhen mcp` server each thread is given reach it unasked.

use std::process::Command;

use bazhen_harness::CODEX_TAKES;
use bazhen_testkit::fake_responses::FakeResponses;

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
    assert_eq!(
        (
            possible_values(&help, "--ask-for-approval <"),
            possible_values(&help, "--sandbox <")
        ),
        (
            CODEX_TAKES
                .approval_policies
                .iter()
                .map(|v| (*v).to_owned())
                .collect::<Vec<_>>(),
            CODEX_TAKES
                .sandbox_modes
                .iter()
                .map(|v| (*v).to_owned())
                .collect::<Vec<_>>()
        ),
        "CODEX_TAKES and the pinned Codex's --help disagree:\n{help}"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_codex_agent_reaches_the_daemon_only_by_an_approved_escalation_and_in_read_only_not_at_all() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let daemon = Daemon::codex_on(&model, "").unwrap();
    let run = || -> Res<_> {
        let mut seen = Vec::new();
        for mode in ["ask", "auto", "readOnly"] {
            for (how, escalated) in [("in its sandbox", false), ("escalated", true)] {
                let tag = format!("{mode}-{}", if escalated { "out" } else { "in" });
                let launched = daemon.launch_codex_in(&tag, mode)?;
                let (output, asked) = daemon.ran_as(
                    &model,
                    &launched,
                    ("../cli/bazhen agents whoami", &tag),
                    escalated,
                )?;
                let known = output.contains(launched.agent_id.as_str())
                    && output.contains(&format!("{tag}=0"));
                seen.push((mode, how, asked, known, output));
            }
        }
        Ok(seen)
    };
    let seen = daemon.explained(run()).unwrap();
    assert_eq!(
        seen.iter()
            .map(|(mode, how, asked, known, _)| (*mode, *how, *asked, *known))
            .collect::<Vec<_>>(),
        [
            ("ask", "in its sandbox", false, false),
            ("ask", "escalated", true, true),
            ("auto", "in its sandbox", false, false),
            ("auto", "escalated", true, true),
            ("readOnly", "in its sandbox", false, false),
            ("readOnly", "escalated", false, false),
        ],
        "(mode, how, asked, known to the daemon): ask and auto reach the daemon only once the \
         human approves the escalation, and readOnly, which never asks, not at all: {seen:?}"
    );
    let unrefused: Vec<_> = seen
        .iter()
        .filter(|(_, how, _, _, output)| {
            *how == "in its sandbox" && !output.contains("Operation not permitted")
        })
        .collect();
    assert_eq!(
        unrefused,
        Vec::<&(&str, &str, bool, bool, String)>::new(),
        "each mode's sandbox refuses the daemon's socket"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_codex_agent_reaches_the_daemon_unasked_through_its_tools_in_every_mode_its_sandbox_still_refusing_the_socket()
 {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let daemon = Daemon::codex_on(&model, "").unwrap();
    let run = || -> Res<_> {
        let mut seen = Vec::new();
        for mode in ["ask", "auto", "readOnly"] {
            let tag = format!("{mode}-tools");
            let launched = daemon.launch_codex_in(&tag, mode)?;
            let (output, asked) = daemon.called(&model, &launched, "agents_whoami")?;
            let known = output.contains(launched.agent_id.as_str());
            let (command, _) = daemon.ran_as(
                &model,
                &launched,
                ("../cli/bazhen agents whoami", &tag),
                false,
            )?;
            let refused = command.contains("Operation not permitted");
            seen.push((mode, asked, known, refused, output));
        }
        Ok(seen)
    };
    let seen = daemon.explained(run()).unwrap();
    assert_eq!(
        seen.iter()
            .map(|(mode, asked, known, refused, _)| (*mode, *asked, *known, *refused))
            .collect::<Vec<_>>(),
        [
            ("ask", false, true, true),
            ("auto", false, true, true),
            ("readOnly", false, true, true),
        ],
        "(mode, asked, known to the daemon through the tool, command refused the socket): in \
         every mode agents_whoami reaches the daemon with no prompt, while the sandbox still \
         refuses a command the socket: {seen:?}"
    );
}
