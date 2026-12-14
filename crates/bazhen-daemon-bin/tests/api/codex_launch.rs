//! A Codex agent as it starts: in the theme its launch names, bound to a thread, with plugins off,
//! and known to doctor. Linux only, as it reads the agent's command line from `/proc`.

use std::time::Duration;

use bazhen_protocol::agents::{ExternalRefKind, HarnessId};
use bazhen_protocol::shells::TuiTheme;
use bazhen_testkit::fake_responses::FakeResponses;
use serde_json::{Value, json};

use crate::support::{CODEX_BANNER, Daemon, Res, terminal, wait_within};

/// Whether `styled` draws a 24-bit background of `rgb` (`r;g;b`), as an SGR sets it among any
/// other attributes.
fn tinted(styled: &str, rgb: &str) -> bool {
    let background = format!("48;2;{rgb}m");
    ["[", ";"]
        .iter()
        .any(|before| styled.contains(&format!("{before}{background}")))
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn starts_bound_to_its_thread_in_the_theme_its_launch_names_with_plugins_off_known_to_doctor() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let daemon = Daemon::codex_on(&model, "").unwrap();
    let run = || -> Res<_> {
        let dark = daemon.launch_codex("codex", None)?;
        let light = daemon.launch_agent_with(json!({
            "idempotencyKey": "codex-light",
            "harness": "codex",
            "cwd": daemon.work(),
            "theme": "light",
        }))?;
        daemon.agent_shows(&light, CODEX_BANNER)?;
        let agent = light.agent_id.as_str();
        let told = daemon
            .agent_command(agent)?
            .contains(&r#"tui.theme="one-half-light""#.to_owned());
        // Codex tints its prompt from the background it was told: a light grey on light. An agent
        // launched without a theme is told dark, and draws a dark grey.
        let (light_terminal, dark_terminal) = (terminal(&light)?, terminal(&dark)?);
        let mut dark_tint = false;
        wait_within("Codex's prompts tinted", Duration::from_secs(15), || {
            dark_tint = tinted(&daemon.styled_screen(&dark_terminal)?, "43;43;44");
            Ok(dark_tint && tinted(&daemon.styled_screen(&light_terminal)?, "242;242;242"))
        })?;
        let doctor: Value = daemon
            .call("GET", "/v1/daemon/doctor", None::<&()>)?
            .json()?;
        Ok((
            (told, daemon.shown_agent(agent)?.theme, dark_tint),
            daemon
                .shown_agent(dark.agent_id.as_str())
                .map(|a| (a.harness, a.external_ref.map(|r| r.kind)))?,
            daemon.codex_dir().join(".tmp/plugins.sync.lock").exists(),
            doctor.pointer("/codex/toolCalls").cloned(),
        ))
    };
    assert_eq!(
        daemon.explained(run()).unwrap(),
        (
            (true, TuiTheme::Light, true),
            (HarnessId::Codex, Some(ExternalRefKind::CodexThread)),
            false,
            Some(json!("marked"))
        ),
        "told and drawn light when launched light, dark otherwise; bound to a Codex thread; no \
         curated plugins synced; doctor knowing Codex's app-server"
    );
}
