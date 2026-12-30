//! The daemon as the CLI reaches it: its Unix socket, `bazhen start`, `status`, `stop`,
//! `doctor`, `events follow` and `env refresh`.

use std::io::Read as _;
#[cfg(target_os = "linux")]
use std::os::unix::fs::PermissionsExt as _;
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use bazhen_protocol::agents::StateSnapshot;
use bazhen_protocol::daemon::{DaemonStarted, STARTED_WITH};
use bazhen_test_signal::Signal;
use bazhen_testkit::fake_anthropic::FakeAnthropic;
use bazhen_work::ProjectCommandResponse;
use serde_json::json;

use crate::support::{BOUND, Daemon, Ran, Res, UP, wait_until, wait_within};
#[cfg(target_os = "linux")]
use crate::support::{but_for_waits, terminal};

/// Past a turn that runs a command, once the human has answered it.
const TURN: Duration = Duration::from_secs(60);

/// Past a stop and a start on a loaded machine, and the look at what started.
#[cfg(target_os = "linux")]
const RESTART: Duration = Duration::from_secs(150);

/// Both of what a run printed, as a user's terminal shows them.
fn printed(ran: &Ran) -> String {
    format!("{}{}", ran.stdout, ran.stderr)
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn serves_its_socket_as_http_but_for_stop_and_takes_no_approval_from_an_agent() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let pass = daemon.pair_browser("Laptop", &daemon.url()).unwrap();
    let over_http: StateSnapshot = daemon
        .browser("GET", "/v1/state", &[("authorization", &pass)], None::<&()>)
        .unwrap()
        .json()
        .unwrap();
    let as_owner = daemon.state().unwrap();
    let stop_over_http = daemon
        .browser(
            "POST",
            "/v1/daemon/stop",
            &[("authorization", &pass)],
            None::<&()>,
        )
        .unwrap();
    let answer = "/v1/attention/attn_0190a0b0c0d07e0f8a9b0c1d2e3f4a5b/answer";
    let body = json!({ "idempotencyKey": "k", "decision": "allow" });
    let as_agent = daemon
        .call_with(
            "POST",
            answer,
            &[("bazhen-agent-id", "agent_x")],
            Some(&body),
        )
        .unwrap();
    let as_user = daemon.call("POST", answer, Some(&body)).unwrap();
    assert_eq!(as_owner, over_http, "the state over each");
    assert_eq!(
        (
            stop_over_http.status,
            (as_agent.status, as_agent.error().unwrap().error),
            as_user.status != 403,
        ),
        (
            404,
            (403, bazhen_protocol::daemon::ErrorCode::Forbidden),
            true
        ),
        "stop over HTTP, and an answer from an agent and from the user"
    );
}

/// `bazhen events follow`, left running: what it has printed, kept as it comes.
struct Following {
    child: Child,
    printed: Arc<Mutex<String>>,
}

impl Following {
    fn start(daemon: &Daemon) -> Res<Self> {
        let mut child = daemon
            .cli_command(&["events", "follow"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let printed = Arc::new(Mutex::new(String::new()));
        for mut from in [
            Box::new(child.stdout.take().ok_or("no stdout")?) as Box<dyn std::io::Read + Send>,
            Box::new(child.stderr.take().ok_or("no stderr")?),
        ] {
            let printed = Arc::clone(&printed);
            thread::spawn(move || {
                let mut chunk = [0u8; 4096];
                while let Ok(n @ 1..) = from.read(&mut chunk) {
                    printed
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push_str(&String::from_utf8_lossy(chunk.get(..n).unwrap_or_default()));
                }
            });
        }
        Ok(Self { child, printed })
    }

    fn printed(&self) -> String {
        self.printed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl Drop for Following {
    fn drop(&mut self) {
        let _ = bazhen_test_signal::end_within(&mut self.child, std::time::Duration::ZERO);
    }
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn follows_its_events_with_bazhen_events_follow_until_ctrl_c_which_ends_it_with_0() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let mut follow = Following::start(&daemon).unwrap();
    // The stream carries only what happens once it is open: open a shell a second until one
    // shows.
    let mut opened = 0;
    let mut last: Option<Instant> = None;
    wait_until("an event printed by bazhen events follow", || {
        if last.is_none_or(|at| at.elapsed() >= Duration::from_secs(1)) {
            opened += 1;
            daemon.open_shell(json!({ "idempotencyKey": format!("follow-{opened}") }))?;
            last = Some(Instant::now());
        }
        Ok(follow.printed().contains(" terminal "))
    })
    .unwrap();
    bazhen_test_signal::signal(follow.child.id(), Signal::INT).unwrap();
    let status = bazhen_test_signal::end_within(&mut follow.child, BOUND).unwrap();
    assert_eq!(
        status.map(|s| s.code()),
        Some(Some(0)),
        "{}",
        follow.printed()
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn starts_detached_says_it_runs_and_stops_it_then_fails_doctor_saying_it_isnt_running() {
    bazhen_test_signal::require_sandbox().unwrap();
    let mut daemon = Daemon::by_cli("").unwrap();
    let started = daemon.cli_start(&[]).unwrap();
    let run = |args: &[&str]| {
        let ran = daemon.bazhen(args).unwrap();
        (ran.code, printed(&ran))
    };
    let runs = [
        (started.code, printed(&started)),
        run(&["start"]),
        run(&["status"]),
        run(&["stop"]),
        run(&["status"]),
        run(&["doctor"]),
    ];
    let said = [
        "is running at http://",
        "already running",
        "agents: none",
        "",
        "not running",
        "daemon: not running",
    ];
    assert_eq!(
        runs.iter()
            .zip(said)
            .map(|((code, out), says)| (*code, out.contains(says)))
            .collect::<Vec<_>>(),
        [0, 0, 0, 0, 3, 1].map(|code| (Some(code), true)),
        "start, start again, status, stop, status and doctor: {runs:#?}"
    );
    let log = std::fs::read_to_string(daemon.home.join("state/daemon.log")).unwrap();
    let steps: Vec<&str> = log
        .lines()
        .take_while(|line| !line.starts_with("bazhen daemon listening on "))
        .filter_map(|line| line.strip_prefix("bazhen: starting: "))
        .collect();
    assert_eq!(
        steps,
        [
            "taking the start-up lock",
            "opening its store",
            "asking your login shell for its environment",
            "installing its holder build",
            "resuming its terminals",
            "resuming its agents' mail",
            "starting its layers",
        ],
        "the steps the daemon said it began, in order, before it listened:\n{log}"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn start_fails_when_its_daemon_exits_on_a_taken_port_saying_so() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::by_cli("").unwrap();
    let held = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = held.local_addr().unwrap().port();
    let ran = daemon.cli_start_on(port).unwrap();
    let out = printed(&ran);
    assert_eq!(ran.code, Some(1), "{out}");
    assert!(out.contains("bazhen's daemon exited"), "{out}");
    assert!(bazhen_testkit::port::taken(&out, port), "{out}");
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_daemon_refused_its_port_installs_no_holder_build() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::by_cli("").unwrap();
    let held = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = held.local_addr().unwrap().port();
    let ran = daemon.cli_start_on(port).unwrap();
    let out = printed(&ran);
    assert!(bazhen_testkit::port::taken(&out, port), "{out}");
    let installed: Vec<_> = match std::fs::read_dir(daemon.home.join("state/holder")) {
        Ok(entries) => entries.map(|e| e.unwrap().file_name()).collect(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => panic!("{e}"),
    };
    assert_eq!(installed, Vec::<std::ffi::OsString>::new(), "{out}");
}

/// Once the store's files are removed from under a running daemon, `status` says the store can't be
/// read, and an agent still stops it with `bazhen stop` in its terminal, known there only by its
/// process tree.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn stops_through_the_cli_for_an_agent_a_daemon_whose_store_was_removed() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let mut daemon = Daemon::by_cli("").unwrap();
    daemon
        .login_env(&[("ANTHROPIC_BASE_URL", model.url())])
        .unwrap();
    let started = daemon.cli_start(&[]).unwrap();
    assert_eq!(started.code, Some(0), "{}", printed(&started));
    // Run in the agent's terminal, it waits for `go`, then stops the daemon with no credential, so
    // only its process tree says it is the agent's. It holds no `]`, which would end the fake
    // model's marker.
    let command = format!(
        "touch waiting; while test ! -e go; do sleep 0.1; done; env -u BAZHEN_AGENT_ID -u \
         BAZHEN_AGENT_AUTH_FILE BAZHEN_HOME={} bazhen stop > stop.txt 2>&1; touch stopped",
        daemon.home.display()
    );
    let run = || -> Res<_> {
        let agent = daemon.launch_up("stopper")?.agent_id.to_string();
        daemon.mail(&agent, "stop", &format!("[[fake:bash:{command}]]"))?;
        wait_within("the ask to run it", UP, || {
            Ok(daemon.open_naming(&command)?.len() == 1)
        })?;
        for item in daemon.open_naming(&command)? {
            daemon.answer(&item, "allow-stop", "allow")?;
        }
        wait_within("the command to wait", TURN, || {
            Ok(daemon.in_work("waiting").exists())
        })?;
        std::fs::remove_dir_all(daemon.home.join("data"))?;
        let status = daemon.bazhen(&["status"])?;
        std::fs::write(daemon.in_work("go"), "")?;
        wait_within("the agent's stop to end", TURN, || {
            Ok(daemon.in_work("stopped").exists())
        })?;
        let stop = std::fs::read_to_string(daemon.in_work("stop.txt"))?;
        let after = daemon.bazhen(&["status"])?;
        Ok((status, stop, after))
    };
    let (status, stop, after) = daemon.explained(run()).unwrap();
    assert_eq!(
        (
            status.code,
            printed(&status).contains("store: can't be read (unable to open database file: "),
            stop.as_str(),
            (after.code, printed(&after).contains("not running")),
        ),
        (
            Some(1),
            true,
            "bazhen stopped; agents keep running\n",
            (Some(3), true),
        ),
        "status, then after the agent's stop: {}\n{}",
        printed(&status),
        printed(&after)
    );
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn runs_in_slash_keeps_a_parent_sessions_variables_from_agents_and_leaves_agents_at_stop() {
    bazhen_test_signal::require_sandbox().unwrap();
    // From inside a parent Claude Code session, with a name the denylist drops unless passed
    // (not TERM_PROGRAM, which tmux sets in every pane itself).
    let mut daemon = Daemon::by_cli("[agents.env]\npassthrough = [\"ITERM_PROFILE\"]\n").unwrap();
    let started = daemon
        .cli_start(&[
            ("CLAUDECODE", "sentinel-value-never-shown"),
            ("GIT_EDITOR", "sentinel-value-never-shown"),
            ("ITERM_PROFILE", "kept-by-config"),
            ("SSH_CONNECTION", "192.0.2.1 50000 192.0.2.2 22"),
        ])
        .unwrap();
    assert_eq!(started.code, Some(0), "{}", printed(&started));
    let cwd = daemon.daemon_cwd().unwrap();
    let launched = daemon.launch_agent("env").unwrap();
    let agent = launched.agent_id.to_string();
    let terminal = terminal(&launched).unwrap();
    wait_until("the agent's terminal", || daemon.terminal_open(&terminal)).unwrap();
    let mut env = daemon.agent_env(&agent).unwrap();
    let doctor = daemon.bazhen(&["doctor"]).unwrap();
    let out = printed(&doctor);
    let stopped = daemon.bazhen(&["stop"]).unwrap();
    assert_eq!(
        (
            cwd,
            env.remove("CLAUDECODE"),
            env.remove("GIT_EDITOR"),
            env.remove("ITERM_PROFILE"),
            env.remove("SSH_CONNECTION"),
            doctor.code,
            [
                format!("config: {}/config/config.toml\n", daemon.home.display()),
                "external origins: none (loopback only)\n".to_owned(),
                "web app: not built;".to_owned(),
            ]
            .map(|line| out.contains(&line)),
            out.contains("sentinel-value-never-shown"),
            stopped.code,
            daemon.terminal_open(&terminal).unwrap(),
        ),
        (
            "/".into(),
            None,
            None,
            Some("kept-by-config".to_owned()),
            None,
            Some(0),
            [true; 3],
            false,
            Some(0),
            true
        ),
        "the daemon's directory, the variables an agent got, doctor's lines and no value, then \
         the agent's terminal past stop: {out}"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn tells_the_person_and_an_agent_the_settings_it_was_started_with_and_nobody_over_http() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start_with(&[("GH_TOKEN", "never-told")]).unwrap();
    let (agent, _) = daemon.program(&["sleep", "60"]).unwrap();
    let token = daemon.token_of(&agent).unwrap();
    let path = "/v1/daemon/started";
    let person = daemon.call("GET", path, None::<&()>).unwrap();
    let headers = [("bazhen-agent-token", token.as_str())];
    let as_agent = daemon
        .call_with("GET", path, &headers, None::<&()>)
        .unwrap();
    let pass = daemon.pair_browser("Laptop", &daemon.url()).unwrap();
    let over_http = daemon
        .browser("GET", path, &[("authorization", &pass)], None::<&()>)
        .unwrap();
    assert_eq!(
        (person.status, as_agent.status, over_http.status),
        (200, 200, 404)
    );
    assert_eq!(person.text(), as_agent.text());
    assert!(!person.text().contains("never-told"), "{}", person.text());
    let told: DaemonStarted = person.json().unwrap();
    let named: Vec<_> = told.settings.entries().iter().map(|(n, _)| n).collect();
    assert!(named.iter().any(|n| *n == "BAZHEN_HOME"), "{named:?}");
    assert!(
        named.iter().all(|n| STARTED_WITH.contains(&n.as_str())),
        "{named:?}"
    );
}

/// Typed in one of its own shells, whose environment names another port, and a permission
/// mode that the daemon was started without.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn restarts_from_a_shell_of_its_own_as_it_was_started_and_the_shell_runs_on() {
    bazhen_test_signal::require_sandbox().unwrap();
    let mut daemon = Daemon::by_cli("").unwrap();
    let started = daemon.cli_start(&[]).unwrap();
    assert_eq!(started.code, Some(0), "{}", printed(&started));
    let shell = daemon.open_shell(json!({})).unwrap();
    wait_until("the shell's terminal", || daemon.terminal_open(&shell)).unwrap();
    let settings = |daemon: &Daemon| {
        let mut env = daemon.own_env().unwrap();
        env.retain(|name, _| STARTED_WITH.contains(&name.as_str()));
        env
    };
    let before = (
        settings(&daemon),
        daemon.daemon_pid().unwrap(),
        daemon.terminal_pid(&shell).unwrap(),
    );
    let said = daemon.home.join("said");
    let line = daemon.cli_line(&["restart"]);
    let typed = format!(
        "BAZHEN_PORT=1 BAZHEN_CLAUDE_PERMISSION_MODE=plan {line} >'{0}' 2>&1; echo \"it ended: $?\" >>'{0}'\r",
        said.display()
    );
    daemon.type_on_holder(&shell, &typed).unwrap();
    let mut told = String::new();
    wait_within("the restart to say how it went", RESTART, || {
        told = std::fs::read_to_string(&said).unwrap_or_default();
        Ok(told.contains("it ended: ") && told.ends_with('\n'))
    })
    .unwrap();
    assert_eq!(
        but_for_waits(&told),
        format!(
            "bazhen restarted, at {}; agents and shells keep running\nit ended: 0\n",
            daemon.url()
        )
    );
    assert_ne!(daemon.daemon_pid().unwrap(), before.1);
    assert_eq!(
        (settings(&daemon), daemon.terminal_pid(&shell).unwrap()),
        (before.0, before.2)
    );
    assert!(daemon.terminal_open(&shell).unwrap());
}

/// Whether a `bazhen restart` of this daemon's still runs.
#[cfg(target_os = "linux")]
fn restarts(daemon: &Daemon) -> bool {
    let cli = daemon.cli.display().to_string();
    let is_one = |line: Vec<u8>| {
        let mut words = line.split(|byte| *byte == 0);
        words.next() == Some(cli.as_bytes()) && words.next() == Some(b"restart")
    };
    let entries = std::fs::read_dir("/proc").into_iter().flatten().flatten();
    entries
        .map(|entry| entry.path().join("cmdline"))
        .any(|line| std::fs::read(line).is_ok_and(is_one))
}

/// As where the connection drops that the terminal came over. The terminal's first process ends while
/// `restart` runs in its group, and the kernel hangs that whole group up. Nothing it says on stderr
/// can be written, as on a terminal whose window is gone: that it waits for a slow login shell, too.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn finishes_a_restart_whose_terminal_closes_once_the_stop_has_begun() {
    bazhen_test_signal::require_sandbox().unwrap();
    let mut daemon = Daemon::by_cli("").unwrap();
    let started = daemon.cli_start(&[]).unwrap();
    assert_eq!(started.code, Some(0), "{}", printed(&started));
    let before = daemon.daemon_pid().unwrap();
    let shell = daemon.open_shell(json!({})).unwrap();
    wait_until("the shell's terminal", || daemon.terminal_open(&shell)).unwrap();
    // Slow enough that the start says it waits for it.
    for file in [".profile", ".zprofile"] {
        let file = daemon.home.join(file);
        let lines = std::fs::read_to_string(&file).unwrap();
        std::fs::write(file, format!("{lines}sleep 2\n")).unwrap();
    }
    let said = daemon.home.join("said");
    let script = daemon.home.join("closes.sh");
    let lines = format!(
        "{} >'{}' 2>/dev/full &\nwhile [ -S '{}' ]; do sleep 0.02; done\n",
        daemon.cli_line(&["restart"]),
        said.display(),
        daemon.socket().display()
    );
    std::fs::write(&script, lines).unwrap();
    let typed = format!("exec sh '{}'\r", script.display());
    daemon.type_on_holder(&shell, &typed).unwrap();
    let mut told = String::new();
    let ended = wait_within("the restart to say how it went", RESTART, || {
        // Asked first: one that has just ended has said it, and one not yet begun has stopped
        // nothing.
        let goes_on = restarts(&daemon) || daemon.socket().exists();
        told = std::fs::read_to_string(&said).unwrap_or_default();
        Ok(told.ends_with('\n') || !goes_on)
    });
    assert!(
        ended.is_ok() && told.starts_with("bazhen restarted, at "),
        "{ended:?}: it said {told:?}, and the daemon:\n{}",
        std::fs::read_to_string(daemon.home.join("state/daemon.log")).unwrap_or_default()
    );
    assert_ne!(daemon.daemon_pid().unwrap(), before);
    // Its holder keeps how it ended for the next daemon, which then closes it.
    wait_until("the terminal to close", || {
        Ok(!daemon.terminal_open(&shell)?)
    })
    .unwrap();
}

/// A stand-in for the user's login shell, for `agents.shell = "login"`: it records how it was
/// started, exports what an rc file would, then runs its command string with the arguments it was
/// handed, as a real shell's -c does.
#[cfg(target_os = "linux")]
const LOGIN_SHELL: &str = r#"#!/bin/sh
BZ_LOGIN_SHELL_ARGS="$1 $2 $3"
FROM_RC=1
export BZ_LOGIN_SHELL_ARGS FROM_RC
shift 3
script=$1
shift
exec /bin/sh -c "$script" "$@"
"#;

#[cfg(target_os = "linux")]
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn starts_each_agent_through_the_users_login_shell_which_hands_over_to_the_tui() {
    bazhen_test_signal::require_sandbox().unwrap();
    let mut daemon = Daemon::by_cli("[agents]\nshell = \"login\"\n").unwrap();
    let shell = daemon.home.join("login-shell.sh");
    std::fs::write(&shell, LOGIN_SHELL).unwrap();
    std::fs::set_permissions(&shell, std::fs::Permissions::from_mode(0o755)).unwrap();
    let started = daemon
        .cli_start(&[("SHELL", &shell.display().to_string())])
        .unwrap();
    assert_eq!(started.code, Some(0), "{}", printed(&started));
    let launched = daemon.launch_agent("login").unwrap();
    let agent = launched.agent_id.to_string();
    let terminal = terminal(&launched).unwrap();
    wait_until("the agent's terminal", || daemon.terminal_open(&terminal)).unwrap();
    // The terminal's process is the TUI itself, with its own arguments, not a shell left
    // waiting on it; it is the stand-in's `/bin/sh -c` for a moment before then.
    let shells = ["sh", "bash", "zsh", "fish", "login-shell.sh"];
    crate::support::wait_within("the handover to the TUI", crate::support::UP, || {
        let command = daemon.agent_command(&agent)?;
        Ok(command
            .first()
            .is_some_and(|first| !shells.contains(&first.rsplit('/').next().unwrap_or_default())))
    })
    .unwrap();
    let mut env = daemon.agent_env(&agent).unwrap();
    assert_eq!(
        (
            env.remove("BZ_LOGIN_SHELL_ARGS"),
            env.remove("FROM_RC"),
            daemon
                .agent_command(&agent)
                .unwrap()
                .contains(&"--settings".to_owned()),
        ),
        (Some("-l -i -c".to_owned()), Some("1".to_owned()), true)
    );
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn gives_agents_started_after_bazhen_env_refresh_the_login_shells_environment_and_says_so_in_doctor()
 {
    bazhen_test_signal::require_sandbox().unwrap();
    let mut daemon = Daemon::by_cli("").unwrap();
    daemon.login_env(&[("BZ_STALE", "from-start")]).unwrap();
    let started = daemon.cli_start(&[]).unwrap();
    assert_eq!(started.code, Some(0), "{}", printed(&started));
    let launch = |key: &str| -> Res<String> {
        let launched = daemon.launch_agent(key)?;
        let terminal = terminal(&launched)?;
        wait_until("the agent's terminal", || daemon.terminal_open(&terminal))?;
        Ok(launched.agent_id.to_string())
    };
    let first = launch("before").unwrap();
    // A value that would end the command, or run another, if a runtime ever read it as code.
    let fresh = r#"it's "x" $HOME; run-shell 'id' #{pane_id} a\b"#;
    daemon
        .login_env(&[("BZ_FRESH", fresh), ("BZ_MULTI", "one\ntwo")])
        .unwrap();
    let refreshed = daemon
        .bazhen_with(
            &["env", "refresh"],
            &[("BZ_ONLY_HERE", "1"), ("CLAUDECODE", "1")],
        )
        .unwrap();
    let second = launch("after").unwrap();
    let mut env = daemon.agent_env(&second).unwrap();
    let doctor = printed(&daemon.bazhen(&["doctor"]).unwrap());
    let by_agent = daemon.as_agent(&second, &["env", "refresh"]).unwrap();
    let out = printed(&refreshed);
    assert_eq!(
        (
            refreshed.code,
            out.contains("left as they were"),
            out.contains(&first),
            [
                "BZ_FRESH",
                "BZ_STALE",
                "BZ_MULTI",
                "BZ_ONLY_HERE",
                "CLAUDECODE"
            ]
            .map(|name| env.remove(name)),
            // The agent already running keeps what it started with.
            daemon.agent_env(&first).unwrap().remove("BZ_STALE"),
            doctor.contains("by bazhen env refresh"),
            by_agent.code,
        ),
        (
            Some(0),
            false,
            true,
            [
                Some(fresh.to_owned()),
                None,
                Some("one\ntwo".to_owned()),
                None,
                None
            ],
            Some("from-start".to_owned()),
            true,
            Some(0),
        ),
        "{out}\n{}",
        printed(&by_agent)
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn makes_moves_and_forgets_projects_for_the_human_and_changes_them_for_an_agent() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let daemon = Daemon::start()?;
    let (agent, _terminal) = daemon.program(&["sh", "-c", "exec sleep 600"])?;
    let said = |args: &[&str]| -> Res<(Option<i32>, String)> {
        let ran = daemon.bazhen_within(args, &[], UP)?;
        Ok((ran.code, printed(&ran)))
    };
    let added = said(&["projects", "add", "My app", "/tmp"])?;
    let moved = said(&["projects", "folder", "my APP", "/"])?;
    let chosen = said(&["projects", "prefix", "my app", "lk"])?;
    let turned = said(&["projects", "worktrees", "my app", "off"])?;
    let listed = said(&["projects"])?;
    let by_agent = daemon.as_agent(&agent, &["projects", "add", "Theirs", "/tmp"])?;
    let chosen_by_agent = daemon.as_agent(&agent, &["projects", "prefix", "My app", "AB"])?;
    let turned_by_agent = daemon.as_agent(&agent, &["projects", "worktrees", "My app", "on"])?;
    let changed = said(&["projects"])?;
    let forgot = said(&["projects", "forget", "My app"])?;
    let left = said(&["projects"])?;
    assert_eq!(added.0, Some(0), "{}", added.1);
    assert_eq!(moved, (Some(0), "My app now starts in /\n".to_owned()));
    assert!(
        listed.1.starts_with("My app  proj_")
            && listed.1.ends_with("  /  tasks LK-  worktrees off\n"),
        "{}",
        listed.1
    );
    assert_eq!(
        chosen,
        (
            Some(0),
            "new tasks of My app are LK-<number>; those there are keep their ids\n".to_owned()
        )
    );
    assert_eq!(
        turned,
        (
            Some(0),
            "worktrees are now off for My app; those there are stay\n".to_owned()
        )
    );
    for by_agent in [by_agent, chosen_by_agent, turned_by_agent] {
        assert_eq!(by_agent.code, Some(0), "{}", printed(&by_agent));
    }
    assert!(
        changed.1.contains("  /  tasks AB-  worktrees on\n") && changed.1.contains("Theirs  proj_"),
        "{}",
        changed.1
    );
    assert_eq!(forgot, (Some(0), "forgot My app\n".to_owned()));
    assert!(
        left.1.starts_with("Theirs  proj_") && !left.1.contains("My app"),
        "{}",
        left.1
    );
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn keeps_the_projects_in_the_order_they_were_moved_to_over_a_restart() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let mut daemon = Daemon::start()?;
    let mut ids = Vec::new();
    for name in ["alpha", "beta", "gamma"] {
        let asked = json!({ "idempotencyKey": name, "name": name, "folder": "/tmp" });
        let made: ProjectCommandResponse =
            daemon.call("POST", "/v1/projects", Some(&asked))?.json()?;
        ids.push(made.project_id);
    }
    let asked = json!({ "idempotencyKey": "move", "before": ids[0] });
    let moved = daemon.call("POST", "/v1/projects/gamma/move", Some(&asked))?;
    daemon.crash()?;
    daemon.restart()?;
    let listed = daemon.bazhen_within(&["projects"], &[], UP)?;
    let names: Vec<&str> = listed
        .stdout
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .collect();
    assert_eq!(moved.status, 200);
    assert_eq!(names, ["gamma", "alpha", "beta"], "{}", printed(&listed));
    Ok(())
}
