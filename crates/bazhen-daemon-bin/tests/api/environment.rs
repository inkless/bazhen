//! The environment agents and shells get: what a new terminal of the person's would have, whoever
//! ran `bazhen start` or `bazhen env refresh`, and from where.

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt as _;

use bazhen_protocol::daemon::DoctorResponse;
use serde_json::json;

use crate::support::{Daemon, Ran, Res, UP, wait_until, wait_within};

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

/// The system's command `name`, as the daemon finds it, answering with the shell `script`.
fn stand_in(daemon: &Daemon, name: &str, script: &str) -> Res<()> {
    let command = daemon.home.join("cli").join(name);
    std::fs::write(&command, format!("#!/bin/sh\n{script}\n"))?;
    std::fs::set_permissions(&command, std::fs::Permissions::from_mode(0o755))?;
    Ok(())
}

/// A `busctl` that says a desktop session has `env`.
fn desktop(daemon: &Daemon, env: &[&str]) -> Res<()> {
    let said = json!({ "type": "as", "data": env });
    stand_in(daemon, "busctl", &format!("cat <<'END'\n{said}\nEND"))
}

/// The daemon runs where this test does: under no user manager in a container, and under the user's
/// own on a machine whose systemd starts the suite.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn asks_whether_the_user_lingers_only_where_bazhen_runs_under_the_users_own_manager() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let daemon = Daemon::start()?;
    let asked = daemon.home.join("asked-loginctl");
    stand_in(
        &daemon,
        "loginctl",
        &format!(": > '{}'; echo no", asked.display()),
    )?;
    let doctor: DoctorResponse = daemon
        .call("GET", "/v1/daemon/doctor", None::<&()>)?
        .json()?;
    let manager = format!("/user@{}.service/", rustix::process::getuid().as_raw());
    let under =
        std::fs::read_to_string("/proc/self/cgroup").is_ok_and(|cgroup| cgroup.contains(&manager));
    assert_eq!(
        (doctor.lingering, asked.exists()),
        (under.then_some(false), under),
        "under the user's own manager: {under}"
    );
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
            ("LC_ALL", "C"),
        ])?;
        assert_eq!(ran.code, Some(0), "{}", said(&ran));
        let [agent, shell] = started_with(&daemon, "after")?;
        let names = ["GIT_EDITOR", "NEXT_HARNESS_SETTING", "LC_ALL"];
        assert_eq!(
            (of(&agent, &names), of(&shell, &names)),
            // The shell runs the login files itself.
            (vec![Some("the-persons"), None, None], vec![None; 3]),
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

/// A program an rc file starts in the background, holding the output it was given, costs no time and
/// runs on, as in a terminal: it writes its file after the refresh is over. It ends once its `held`
/// file is gone, or after some six seconds, and the test sees it end before it asserts anything.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn waits_for_no_program_an_rc_file_leaves_running_and_ends_none_in_each_shell() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let daemon = Daemon::start()?;
    let fish = daemon.home.join(".config/fish");
    std::fs::create_dir_all(&fish)?;
    daemon.login_env(&[])?;
    let written = |name: &str| std::fs::read_to_string(daemon.home.join(name));
    let (profile, zprofile) = (written(".profile")?, written(".zprofile")?);
    for (at, shell) in ["/bin/sh", "/bin/bash", "/usr/bin/zsh", "/usr/bin/fish"]
        .into_iter()
        .enumerate()
    {
        let lived = daemon.home.join(format!("lived-{at}"));
        let held = daemon.home.join(format!("held-{at}"));
        std::fs::write(&held, "")?;
        let line = format!(
            "sh -c 'n=0; while [ -e {} ] && [ $n -lt 60 ]; do sleep 0.1; n=$((n+1)); done; \
             echo lived > {}' &\n",
            held.display(),
            lived.display()
        );
        for (file, own) in [
            (".profile", profile.as_str()),
            (".zprofile", zprofile.as_str()),
            (".config/fish/config.fish", ""),
        ] {
            std::fs::write(daemon.home.join(file), format!("{own}{line}"))?;
        }
        let ran = daemon.bazhen_with(&["env", "refresh"], &[("SHELL", shell)])?;
        let waited = lived.exists();
        std::fs::remove_file(&held)?;
        let ended = wait_within("the program an rc file left running", UP, || {
            Ok(lived.exists())
        });
        assert_eq!(ran.code, Some(0), "{shell}: {}", said(&ran));
        assert!(!waited, "{shell}: the refresh waited for the program");
        ended?;
    }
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
