//! The environment agents and shells get: what a new terminal of the person's would have, whoever
//! ran `bazhen start` or `bazhen env refresh`, and from where.

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt as _;

use serde_json::json;

use crate::support::{Daemon, Ran, Res, wait_until};

type Env = BTreeMap<String, String>;

fn said(ran: &Ran) -> String {
    ran.out()
}

/// The environment a new agent and a new shell of `daemon`'s start with.
fn started_with(daemon: &Daemon, key: &str) -> Res<[Env; 2]> {
    let agent = daemon.launch_agent(key)?.agent_id.to_string();
    let shell = daemon.open_shell(json!({}))?;
    wait_until("the shell's terminal", || daemon.terminal_open(&shell))?;
    Ok([daemon.agent_env(&agent)?, daemon.terminal_env(&shell)?])
}

fn of<'a>(env: &'a Env, names: &[&str]) -> Vec<Option<&'a str>> {
    let value = |name: &&str| env.get(*name).map(String::as_str);
    names.iter().map(value).collect()
}

/// A `busctl` that says a desktop session has `env`.
fn desktop(daemon: &Daemon, env: &[&str]) -> Res<()> {
    let busctl = daemon.home.join("cli/busctl");
    let said = json!({ "type": "as", "data": env });
    std::fs::write(&busctl, format!("#!/bin/sh\ncat <<'END'\n{said}\nEND\n"))?;
    std::fs::set_permissions(&busctl, std::fs::Permissions::from_mode(0o755))?;
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn gives_agents_and_shells_the_persons_settings_where_an_agent_or_its_shell_started_bazhen()
-> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    for inside in ["CLAUDECODE", "BAZHEN_TERMINAL_ID"] {
        let mut daemon = Daemon::by_cli("")?;
        daemon.login_env(&[("GIT_EDITOR", "the-persons")])?;
        let ran = daemon.cli_start(&[
            (inside, "1"),
            ("GIT_EDITOR", "the-agents"),
            ("NEXT_HARNESS_SETTING", "the-agents"),
        ])?;
        assert_eq!(ran.code, Some(0), "{}", said(&ran));
        let [agent, shell] = started_with(&daemon, "after")?;
        let names = ["GIT_EDITOR", "NEXT_HARNESS_SETTING"];
        assert_eq!(
            (of(&agent, &names), of(&shell, &names)),
            (
                vec![Some("the-persons"), None],
                vec![Some("the-persons"), None]
            ),
            "{inside}"
        );
        let doctor = said(&daemon.bazhen(&["doctor"])?);
        assert!(doctor.contains(" from your login shell ("), "{doctor}");
    }
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn keeps_nothing_of_an_ssh_login_with_a_desktop_session_beside_it_and_without() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let names = ["SSH_AUTH_SOCK", "SSH_CONNECTION", "SSH_TTY", "DISPLAY"];
    let login = [
        ("SSH_AUTH_SOCK", "/tmp/forwarded"),
        ("SSH_CONNECTION", "192.0.2.1 50000 192.0.2.2 22"),
        ("SSH_TTY", "/dev/pts/0"),
        ("DISPLAY", "localhost:10.0"),
    ];
    for desk in [false, true] {
        let mut daemon = Daemon::by_cli("")?;
        if desk {
            desktop(&daemon, &["SSH_AUTH_SOCK=/run/desk", "DISPLAY=:0"])?;
        }
        let ran = daemon.cli_start(&login)?;
        assert_eq!(ran.code, Some(0), "{}", said(&ran));
        let expected = if desk {
            vec![Some("/run/desk"), None, None, Some(":0")]
        } else {
            vec![None; 4]
        };
        for env in started_with(&daemon, "after")? {
            assert_eq!(of(&env, &names), expected, "a desktop session: {desk}");
        }
    }
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn starts_all_the_same_where_the_login_shell_fails_and_start_and_doctor_say_whose_settings_it_has()
-> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let mut daemon = Daemon::by_cli("")?;
    for file in [".profile", ".zprofile"] {
        std::fs::write(daemon.home.join(file), "exec true\n")?;
    }
    let ran = daemon.cli_start(&[("CLAUDECODE", "1"), ("OF_THE_AGENT", "kept")])?;
    let out = said(&ran);
    assert_eq!(ran.code, Some(0), "{out}");
    assert!(
        out.contains(
            "warning: your login shell gave no environment: it ended without answering, so agents \
             get the environment of the agent it was started in"
        ),
        "{out}"
    );
    let doctor = said(&daemon.bazhen(&["doctor"])?);
    assert!(
        doctor.contains("so agents get the one of the agent Bazhen was started in"),
        "{doctor}"
    );
    let agent = daemon.launch_agent("after")?.agent_id.to_string();
    let env = daemon.agent_env(&agent)?;
    assert_eq!(
        of(&env, &["CLAUDECODE", "OF_THE_AGENT"]),
        [None, Some("kept")]
    );
    // Once it answers, a refresh gives agents the person's own.
    daemon.login_env(&[])?;
    let refreshed = daemon.bazhen(&["env", "refresh"])?;
    assert_eq!(refreshed.code, Some(0), "{}", said(&refreshed));
    let agent = daemon.launch_agent("refreshed")?.agent_id.to_string();
    assert_eq!(of(&daemon.agent_env(&agent)?, &["OF_THE_AGENT"]), [None]);
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn asks_sh_bash_zsh_and_fish_alike() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let daemon = Daemon::start()?;
    let fish = daemon.home.join(".config/fish");
    std::fs::create_dir_all(&fish)?;
    let path = daemon.path()?;
    for shell in ["/bin/sh", "/bin/bash", "/usr/bin/zsh", "/usr/bin/fish"] {
        daemon.login_env(&[("FROM_LOGIN", shell)])?;
        std::fs::write(
            fish.join("config.fish"),
            format!(
                "echo hello\nset -gx FROM_LOGIN {shell}\nset -gx PATH (string split : '{path}')\n"
            ),
        )?;
        let ran = daemon.bazhen_with(&["env", "refresh"], &[("SHELL", shell)])?;
        let out = said(&ran);
        assert_eq!(ran.code, Some(0), "{shell}: {out}");
        assert!(
            out.contains(&format!("asked your login shell ({shell})")),
            "{out}"
        );
        let agent = daemon.launch_agent(shell)?.agent_id.to_string();
        let env = daemon.agent_env(&agent)?;
        assert_eq!(of(&env, &["FROM_LOGIN"]), [Some(shell)]);
    }
    Ok(())
}
