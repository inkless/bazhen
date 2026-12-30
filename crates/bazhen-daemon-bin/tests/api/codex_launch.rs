//! A Codex agent as it starts: in the theme chosen, bound to a thread, with plugins off,
//! and known to doctor. Linux only, as it reads the agent's command line from `/proc`.

use std::time::Duration;

use bazhen_harness::CODEX_TAKES;
use bazhen_holder_proto::body::Theme;
use bazhen_protocol::agents::{ExternalRefKind, HarnessId, LaunchAgentResponse};
use bazhen_protocol::daemon::ErrorCode;
use bazhen_protocol::shells::TuiTheme;
use bazhen_testkit::fake_responses::FakeResponses;
use serde_json::{Value, json};

use crate::support::{CODEX_BANNER, Daemon, Res, terminal, wait_within};

/// The prompt background Codex draws over a terminal of `theme` (`r;g;b`): white at 12% over a
/// dark background, black at 4% over a light one, each channel cut to a byte as Codex blends it.
fn codex_tint(theme: Theme) -> String {
    let (top, alpha) = match theme {
        Theme::Dark => (255.0_f32, 0.12_f32),
        Theme::Light => (0.0, 0.04),
    };
    let blend = |bg: u8| {
        (top * alpha + f32::from(bg) * (1.0 - alpha))
            .trunc()
            .to_string()
    };
    theme.colours().background.map(blend).join(";")
}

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
fn starts_bound_to_its_thread_in_the_theme_chosen_with_plugins_off_known_to_doctor() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let daemon = Daemon::codex_on_new_home(&model, "").unwrap();
    let run = || -> Res<_> {
        let dark = daemon.launch_codex("codex", None)?;
        daemon.choose_theme("light")?;
        let light = daemon.launch_agent_with(json!({
            "idempotencyKey": "codex-light",
            "harness": "codex",
            "cwd": daemon.work(),
        }))?;
        daemon.agent_shows(&light, CODEX_BANNER)?;
        let agent = light.agent_id.as_str();
        let told = daemon
            .agent_command(agent)?
            .contains(&r#"tui.theme="ansi""#.to_owned());
        // Codex tints its prompt from the background it was told: darker on light. The one
        // launched before the choice was told dark, and keeps its lighter one.
        let (light_terminal, dark_terminal) = (terminal(&light)?, terminal(&dark)?);
        let mut dark_tint = false;
        wait_within("Codex's prompts tinted", Duration::from_secs(15), || {
            dark_tint = tinted(
                &daemon.styled_screen(&dark_terminal)?,
                &codex_tint(Theme::Dark),
            );
            Ok(dark_tint
                && tinted(
                    &daemon.styled_screen(&light_terminal)?,
                    &codex_tint(Theme::Light),
                ))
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
            daemon.codex_installed_its_server(),
        ))
    };
    assert_eq!(
        daemon.explained(run()).unwrap(),
        (
            (true, TuiTheme::Light, true),
            (HarnessId::Codex, Some(ExternalRefKind::CodexThread)),
            false,
            Some(json!("marked")),
            true
        ),
        "told and drawn light once light is chosen, dark before; bound to a Codex thread; no \
         curated plugins synced; doctor knowing Codex's app-server, which \
         Codex installed on the new home"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn starts_full_screen_or_inline_and_colours_code_as_the_users_codex_config_says() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let daemon = Daemon::codex_on(&model, "").unwrap();
    let run = || -> Res<_> {
        // Set first and then taken out: a Codex that has run may have written a `[tui]` of its own,
        // and a second one is an error.
        let never = "alternate_screen = \"never\"\n";
        daemon.edit_codex_config(|config| format!("{config}\n[tui]\n{never}"))?;
        let inline = daemon.launch_codex("codex-never", None)?;
        let theme = "theme = \"dracula\"\n";
        daemon.edit_codex_config(|config| config.replace(never, theme))?;
        let by_default = daemon.launch_codex("codex-default", None)?;
        let coloured = |launched: &LaunchAgentResponse| -> Res<bool> {
            let command = daemon.agent_command(launched.agent_id.as_str())?;
            Ok(command.iter().any(|arg| arg.starts_with("tui.theme=")))
        };
        Ok((
            [coloured(&inline)?, coloured(&by_default)?],
            daemon.on_alternate_screen(&terminal(&by_default)?)?,
            daemon.on_alternate_screen(&terminal(&inline)?)?,
        ))
    };
    assert_eq!(
        daemon.explained(run()).unwrap(),
        ([true, false], true, false),
        "given the terminal's colours of code but where the config names a theme; on the \
         alternate screen by default, on the normal one where the config says never"
    );
}

/// Codex's releases have its program alone too. Codex's own words stand in what is said, so a Codex
/// that words it otherwise, for which the advice would go missing, fails this.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_to_start_codex_from_its_program_alone_saying_what_to_install_as_doctor_does() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let daemon = Daemon::codex_alone_on_new_home(&model).unwrap();
    let run = || -> Res<_> {
        let before = daemon.bazhen(&["doctor"])?.stdout;
        let asked = json!({ "idempotencyKey": "alone", "harness": "codex", "cwd": daemon.work() });
        let refused = daemon.call("POST", "/v1/agents", Some(&asked))?;
        let error = refused.error()?;
        Ok((before, refused.status, error.error, error.message))
    };
    let (doctor, status, error, message) = daemon.explained(run()).unwrap();
    let why = "Codex's server can't start: this CLI has no complete local package; install a \
               packaged Codex CLI or use the standalone installer. This is the `codex` program \
               alone: install Codex with npm, Homebrew or its own installer in its place";
    assert_eq!(
        (status, error, message.as_str()),
        (502, ErrorCode::LaunchFailed, why)
    );
    let own: Vec<_> = doctor
        .lines()
        .skip_while(|line| !line.starts_with("codex:"))
        .take_while(|line| line.starts_with("codex:") || line.contains("odex"))
        .collect();
    let line = format!("codex: app-server not connected, cli {}", CODEX_TAKES.codex);
    assert_eq!(own, [line, format!("  warning: {why}")]);
}
