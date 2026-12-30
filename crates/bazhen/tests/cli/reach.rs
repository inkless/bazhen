//! Which daemon a verb reaches, from `BAZHEN_SOCKET`, `--home`, `BAZHEN_HOME` or the run directory, and
//! what the CLI says when that daemon isn't running, may be stuck, or refuses.

use std::fs;
use std::os::fd::AsRawFd as _;
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use bazhen::bazhen_protocol::{agents, daemon, notices, waits};
use rustix::io::{FdFlags, fcntl_dupfd_cloexec, fcntl_setfd};
use serde_json::json;
use sha2::{Digest as _, Sha256};

use crate::support::fixtures::{
    AGENT, ANOTHER_BUILD, OTHER, TASK, agent, doctor, health, snapshot,
};
use crate::support::{FakeDaemon, Ran, Res, Scene, cli_beside, hold_lock};

const NOT_RUNNING: &str = "bazhen is not running; start it with `bazhen start`\n";

fn stuck(socket: &Path) -> String {
    format!(
        "bazhen doesn't answer on {} and may be stuck or busy (something listens on its socket)\n",
        socket.display()
    )
}

fn conflict(socket: &Path, home: &Path) -> String {
    format!(
        "--home {} names another daemon than BAZHEN_SOCKET {}; run with BAZHEN_SOCKET= to use --home\n",
        home.display(),
        socket.display()
    )
}

/// A command line, its environment, and what the CLI says to its refusal.
type Refusal<'a> = (&'a [&'a str], &'a [(&'a str, &'a str)], String);

fn failed(code: i32, stderr: String) -> Ran {
    Ran {
        code,
        stdout: String::new(),
        stderr,
    }
}

fn state(d: &FakeDaemon) -> Res<()> {
    d.answer::<agents::StateSnapshot>("GET /v1/state", snapshot(json!({})))?;
    Ok(())
}

fn healthy(d: &FakeDaemon) -> Res<()> {
    d.answer::<daemon::HealthResponse>("GET /v1/health", health(json!({})))?;
    Ok(())
}

/// A second daemon, as an agent's own daemon is to a shell whose `BAZHEN_HOME` names another.
fn theirs(s: &Scene) -> Res<(FakeDaemon, PathBuf)> {
    let run = s.dir.join("agent-run");
    fs::create_dir(&run)?;
    let socket = run.join("bazhen.sock");
    Ok((FakeDaemon::listen(&socket)?, socket))
}

fn text(path: &Path) -> String {
    path.display().to_string()
}

#[test]
fn exits_3_saying_how_to_start_it_when_no_daemon_runs() -> Res<()> {
    let mut s = Scene::new()?;
    s.daemon.stop();
    for argv in [&["status"][..], &["tasks", "list"], &["devices", "pair"]] {
        assert_eq!(s.bazhen(argv)?, failed(3, NOT_RUNNING.into()), "{argv:?}");
    }
    Ok(())
}

/// A wedged daemon holds a read past five seconds; asking who calls is such a read too, so the
/// caller isn't taken for the human.
#[test]
fn exits_3_saying_it_may_be_stuck_when_the_daemon_holds_a_read_past_five_seconds() -> Res<()> {
    let s = Scene::new()?;
    s.daemon.hang("GET /v1/state").hang("GET /v1/caller");
    for argv in [&["tasks", "list", "--all"][..], &["agents", "whoami"]] {
        let begun = Instant::now();
        assert_eq!(s.bazhen(argv)?, failed(3, stuck(&s.socket)), "{argv:?}");
        assert!(begun.elapsed() >= Duration::from_millis(4500), "{argv:?}");
    }
    assert_eq!(s.daemon.routes(), ["GET /v1/state", "GET /v1/caller"]);
    Ok(())
}

#[test]
fn fails_stop_and_doctor_saying_it_may_be_stuck_when_it_takes_a_connection_and_holds_its_health()
-> Res<()> {
    let s = Scene::new()?;
    s.daemon.hang("GET /v1/health");
    assert_eq!(s.bazhen(&["stop"])?, failed(1, stuck(&s.socket)));
    assert_eq!(
        s.bazhen(&["doctor"])?,
        Ran {
            code: 1,
            stdout: format!(
                "daemon: not answering on {}; it may be stuck or busy (something listens on its socket)\n",
                s.socket.display()
            ),
            stderr: String::new(),
        }
    );
    Ok(())
}

#[test]
fn says_it_is_stopping_not_that_it_isnt_running_while_it_holds_the_lock_with_no_socket() -> Res<()>
{
    let mut s = Scene::new()?;
    s.daemon.stop();
    let lock = hold_lock(&s.socket)?;
    let held = format!("{}.lock", s.socket.display());
    assert_eq!(
        s.bazhen(&["status"])?,
        failed(
            3,
            format!(
                "bazhen is stopping or still starting: a daemon holds {held} but has no socket; try again in a moment\n"
            )
        )
    );
    assert_eq!(
        s.bazhen(&["doctor"])?,
        Ran {
            code: 1,
            stdout: format!("daemon: stopping or still starting (holds {held}, has no socket)\n"),
            stderr: String::new(),
        }
    );
    drop(lock);
    assert_eq!(s.bazhen(&["status"])?, failed(3, NOT_RUNNING.into()));
    Ok(())
}

/// Each refusal says the path, the status and what the daemon said; one from a daemon of another
/// build, a route it hasn't or an answer this CLI can't read, says to restart it.
#[test]
fn exits_1_on_each_refusal_saying_the_path_the_status_and_what_the_daemon_said() -> Res<()> {
    let s = Scene::new()?;
    let not_found = json!({ "error": "not_found", "message": "no task" });
    let conflict = json!({ "error": "conflict", "message": "the task is done" });
    let forbidden = json!({ "error": "forbidden", "message": "an agent can't pair a device" });
    let unreadable = json!({ "agents": "not a list" }).to_string();
    s.daemon
        .fail(&format!("GET /v1/tasks/{TASK}"), 404, not_found.clone())?
        .fail(
            &format!("POST /v1/tasks/{TASK}/reopen"),
            409,
            conflict.clone(),
        )?
        .fail("POST /v1/pairing/codes", 403, forbidden.clone())?
        .raw("GET /v1/state", 200, &unreadable);
    let in_agent = [("BAZHEN_AGENT_ID", AGENT)];
    let cases: &[Refusal<'_>] = &[
        (
            &["tasks", "show", TASK],
            &[],
            format!("/v1/tasks/{TASK}: HTTP 404: {not_found}\n"),
        ),
        (
            &["tasks", "reopen", TASK],
            &[],
            format!("/v1/tasks/{TASK}/reopen: HTTP 409: {conflict}\n"),
        ),
        (
            &["devices", "pair"],
            &in_agent,
            format!("/v1/pairing/codes: HTTP 403: {forbidden}\n"),
        ),
        (
            &["presets"],
            &[],
            format!("/v1/presets: HTTP 404: 404 Not Found\n{ANOTHER_BUILD}\n"),
        ),
        (
            &["agents", "whoami"],
            &[],
            format!("/v1/caller: HTTP 404: 404 Not Found\n{ANOTHER_BUILD}\n"),
        ),
        (
            &["agents"],
            &[],
            format!("/v1/state: HTTP 200: {unreadable}\n{ANOTHER_BUILD}\n"),
        ),
    ];
    for (argv, env, says) in cases {
        assert_eq!(
            s.bazhen_with(argv, env)?,
            failed(1, says.clone()),
            "{argv:?}"
        );
    }
    Ok(())
}

#[test]
fn looks_for_no_daemon_on_a_command_line_that_names_no_command() -> Res<()> {
    let s = Scene::new()?;
    let elsewhere = s.root.join("elsewhere/bazhen.sock");
    let socket = [("BAZHEN_SOCKET", elsewhere.to_str().ok_or("path")?)];
    let home = text(&s.home);
    assert_eq!(
        s.bazhen_with(&["status", "--home", &home], &socket)?,
        failed(1, conflict(&elsewhere, &s.home))
    );
    for argv in [
        &["send", OTHER, "hi"][..],
        &["events"],
        &["events", "frobnicate"],
        &["agents", "frobnicate"],
    ] {
        let all: Vec<&str> = argv.iter().copied().chain(["--home", &home]).collect();
        let ran = s.bazhen_with(&all, &socket)?;
        assert_eq!((ran.code, ran.stdout.as_str()), (2, ""), "{argv:?}");
    }
    assert_eq!(s.daemon.routes(), Vec::<String>::new());
    Ok(())
}

#[test]
fn reaches_the_callers_daemon_for_every_verb_but_start_never_the_homes() -> Res<()> {
    let s = Scene::new()?;
    let (theirs, socket) = theirs(&s)?;
    healthy(&theirs)?;
    theirs
        .answer::<agents::StateSnapshot>(
            "GET /v1/state",
            snapshot(json!({ "agents": [agent(AGENT, "a", json!({}))] })),
        )?
        .answer::<daemon::DoctorResponse>("GET /v1/daemon/doctor", doctor(json!({})))?
        .answer::<notices::DevicesResponse>("GET /v1/devices", json!({ "devices": [] }))?
        .answer::<notices::PairingCodeResponse>(
            "POST /v1/pairing/codes",
            json!({ "code": "ABCD2345", "expiresAt": "2026-11-16T12:05:00.000Z", "origins": [] }),
        )?
        .answer::<daemon::EnvRefreshResponse>(
            "POST /v1/daemon/env",
            json!({ "shell": "/bin/sh", "capturedAt": "t", "kept": 1, "removed": {}, "refused": [], "unchanged": [] }),
        )?
        .answer::<waits::WaitResponse>(
            "POST /v1/waits",
            json!({ "verdict": "met", "said": "a is running" }),
        )?;
    let env = [("BAZHEN_SOCKET", socket.to_str().ok_or("path")?)];
    for argv in [
        &["tasks", "list", "--all"][..],
        &["status"],
        &["doctor"],
        &["devices", "pair"],
        &["devices"],
        &["env", "refresh"],
        &["shells", "list"],
        &["agents", "wait", AGENT, "running", "--timeout", "1"],
    ] {
        let ran = s.bazhen_with(argv, &env)?;
        assert_eq!(ran.code, 0, "{argv:?}: {}", ran.stderr);
    }
    assert_eq!(s.daemon.routes(), Vec::<String>::new());
    let mut reached = theirs.routes();
    reached.sort();
    reached.dedup();
    assert_eq!(
        reached,
        [
            "GET /v1/daemon/doctor",
            "GET /v1/devices",
            "GET /v1/health",
            "GET /v1/state",
            "POST /v1/daemon/env",
            "POST /v1/pairing/codes",
            "POST /v1/waits",
        ]
    );
    Ok(())
}

#[test]
fn says_no_daemon_answers_on_the_callers_socket_naming_it_and_the_way_to_the_homes() -> Res<()> {
    let s = Scene::new()?;
    state(&s.daemon)?;
    healthy(&s.daemon)?;
    let gone = s.dir.join("gone.sock");
    let env = [("BAZHEN_SOCKET", gone.to_str().ok_or("path")?)];
    let not_running = failed(
        3,
        format!(
            "bazhen is not running on BAZHEN_SOCKET {}; run with BAZHEN_SOCKET= to reach the daemon your home names\n",
            gone.display()
        ),
    );
    assert_eq!(s.bazhen_with(&["tasks", "list"], &env)?, not_running);
    assert_eq!(s.bazhen_with(&["status"], &env)?, not_running);
    assert_eq!(s.daemon.routes(), Vec::<String>::new());
    Ok(())
}

/// A Codex thread's commands may run with the environment its policy left them, without
/// `BAZHEN_SOCKET`; the CLI says so only there.
#[test]
fn says_a_codex_threads_command_may_have_lost_bazhen_socket_when_no_daemon_answers() -> Res<()> {
    let s = Scene::new()?;
    let runtime = text(&s.root.join("xdg"));
    let in_codex = s.bare(
        &["agents", "whoami"],
        &[("CODEX_THREAD_ID", "t-1"), ("XDG_RUNTIME_DIR", &runtime)],
    )?;
    let outside = s.bare(&["agents", "whoami"], &[("XDG_RUNTIME_DIR", &runtime)])?;
    let lines: Vec<&str> = in_codex.stderr.lines().collect();
    assert_eq!(
        (in_codex.code, lines.len(), lines.first()),
        (3, 2, Some(&NOT_RUNNING.trim_end()))
    );
    assert!(
        lines.get(1).is_some_and(|l| l
            .starts_with("this command runs in a Codex thread with no BAZHEN_SOCKET: ")
            && l.contains("shell_environment_policy")),
        "{}",
        in_codex.stderr
    );
    assert_eq!(outside, failed(3, NOT_RUNNING.into()));
    Ok(())
}

#[test]
fn reaches_the_homes_daemon_when_bazhen_socket_is_empty_or_names_it_by_another_spelling() -> Res<()>
{
    let s = Scene::new()?;
    state(&s.daemon)?;
    healthy(&s.daemon)?;
    let empty = [("BAZHEN_SOCKET", "")];
    assert_eq!(s.bazhen_with(&["tasks", "list", "--all"], &empty)?.code, 0);
    assert_eq!(s.bazhen_with(&["status"], &empty)?.code, 0);
    let linked = s.root.join("linked-home");
    symlink(&s.home, &linked)?;
    let other = s.root.join("other-home");
    let socket = [("BAZHEN_SOCKET", s.socket.to_str().ok_or("path")?)];
    let status = |home: &str| -> Res<(i32, String)> {
        let ran = s.bazhen_with(&["status", "--home", home], &socket)?;
        Ok((ran.code, ran.stderr))
    };
    assert_eq!(status(&text(&other))?, (1, conflict(&s.socket, &other)));
    assert_eq!(
        status(&format!("{}/", s.home.display()))?,
        (0, String::new())
    );
    assert_eq!(status(&text(&linked))?, (0, String::new()));
    Ok(())
}

#[test]
fn reaches_none_when_home_names_another_daemon_than_bazhen_socket_refused_on_stderr_alone()
-> Res<()> {
    let s = Scene::new()?;
    let (theirs, socket) = theirs(&s)?;
    state(&theirs)?;
    state(&s.daemon)?;
    let env = [("BAZHEN_SOCKET", socket.to_str().ok_or("path")?)];
    let home = text(&s.home);
    for argv in [
        &["stop"][..],
        &["shells", "list", "--json"],
        &["tasks", "list"],
    ] {
        let all: Vec<&str> = argv.iter().copied().chain(["--home", &home]).collect();
        assert_eq!(
            s.bazhen_with(&all, &env)?,
            failed(1, conflict(&socket, &s.home)),
            "{argv:?}"
        );
    }
    assert_eq!((theirs.routes(), s.daemon.routes()), (vec![], vec![]));
    Ok(())
}

#[test]
fn reaches_none_from_a_bazhen_socket_no_daemon_would_set_relative_or_with_a_stray_newline()
-> Res<()> {
    let s = Scene::new()?;
    let newline = format!("{}\n", s.socket.display());
    for (socket, shown) in [
        ("run/bazhen.sock", "run/bazhen.sock".to_owned()),
        (&newline, format!("{}\\n", s.socket.display())),
    ] {
        assert_eq!(
            s.bazhen_with(&["status"], &[("BAZHEN_SOCKET", socket)])?,
            failed(
                1,
                format!("BAZHEN_SOCKET must be an absolute path, not \"{shown}\"\n")
            )
        );
    }
    assert_eq!(s.daemon.routes(), Vec::<String>::new());
    Ok(())
}

#[test]
fn start_alone_ignores_bazhen_socket_running_the_daemon_of_the_home_named() -> Res<()> {
    let s = Scene::new()?;
    let binary = cli_beside(
        &s.root.join("bin"),
        Some("#!/bin/sh\nprintf \"home=%s\" \"$BAZHEN_HOME\"\n"),
    )?;
    let home = text(&s.home);
    let elsewhere = s.dir.join("agent-run/bazhen.sock");
    for socket in [text(&elsewhere), "relative.sock".into()] {
        assert_eq!(
            s.run_of(
                &binary,
                &["start", "--home", &home],
                &[("BAZHEN_SOCKET", &socket)]
            )?,
            Ran {
                code: 0,
                stdout: format!("home={home}"),
                stderr: String::new()
            },
            "{socket}"
        );
    }
    let status = s.bazhen_with(
        &["status", "--home", &home],
        &[("BAZHEN_SOCKET", &text(&elsewhere))],
    )?;
    assert_eq!(status.code, 1);
    assert_eq!(s.daemon.routes(), Vec::<String>::new());
    Ok(())
}

#[test]
fn start_runs_the_bazhen_daemon_beside_it_through_a_link_too_and_names_the_target_that_builds_one()
-> Res<()> {
    let s = Scene::new()?;
    let script = "#!/bin/sh\nprintf \"%s home=%s port=%s\" \"$*\" \"$BAZHEN_HOME\" \"$BAZHEN_PORT\"\nexit 3\n";
    let built = cli_beside(&s.root.join("with"), Some(script))?;
    // Linked from a directory of its own, as from ~/.local/bin: the daemon is the build's.
    let bin = s.root.join("bin");
    fs::create_dir(&bin)?;
    symlink(&built, bin.join("bazhen"))?;
    let home = text(&s.home);
    let args = ["start", "--home", home.as_str(), "--port", "7999"];
    let started = Ran {
        code: 3,
        stdout: format!("start home={home} port=7999"),
        stderr: String::new(),
    };
    assert_eq!(s.run_of(&built, &args, &[])?, started);
    assert_eq!(s.run_of(&bin.join("bazhen"), &args, &[])?, started);
    let none = cli_beside(&s.root.join("target/release"), None)?;
    assert_eq!(
        s.run_of(&none, &args, &[])?,
        failed(
            1,
            "bazhen start runs the bazhen-daemon built beside it, and finds none: `make build-daemon` builds it\n".into()
        )
    );
    Ok(())
}

#[test]
fn an_install_whose_daemon_isnt_there_says_which_file_and_who_mends_it_never_to_build() -> Res<()> {
    let s = Scene::new()?;
    let cli = cli_beside(&s.root.join("tools/bazhen"), None)?;
    let gone = text(&cli.canonicalize()?.with_file_name("bazhen-daemon"));
    let agent = [("BAZHEN_AGENT_ID", "agent_x")];
    for args in [&["start"][..], &["config", "check"]] {
        let command = args.join(" ");
        let why = format!(
            "bazhen {command} needs its daemon: {gone} isn't there, so this install of Bazhen is \
             broken"
        );
        assert_eq!(
            [s.run_of(&cli, args, &[])?, s.run_of(&cli, args, &agent)?],
            [
                failed(1, format!("{why}: install Bazhen again\n")),
                failed(
                    1,
                    format!("{why}. Only the person can mend that: ask them.\n")
                ),
            ]
        );
    }
    Ok(())
}

/// The daemon's program is all `bazhen` runs, so nothing started from it ever has them.
#[test]
fn start_with_login_env_runs_the_daemons_program_with_none_of_the_desktop_apps_variables() -> Res<()>
{
    let s = Scene::new()?;
    let script = "#!/bin/sh\necho \"$*\"\n/usr/bin/env\nexit 3\n";
    let binary = cli_beside(&s.root.join("bin"), Some(script))?;
    let apps = [
        ("APPDIR", "/tmp/.mount_Bazhen"),
        ("APPIMAGE", "/a/Bazhen.AppImage"),
        ("ELECTRON_RUN_AS_NODE", "1"),
        ("LD_LIBRARY_PATH", "/tmp/.mount_Bazhen/usr/lib"),
        ("XDG_DATA_DIRS", "/tmp/.mount_Bazhen/usr/share:/usr/share"),
        ("BAZHEN_NOTEBOOK", "/the/persons"),
    ];
    let ran = s.run_of(&binary, &["start", "--login-env"], &apps)?;
    let lines: Vec<&str> = ran.stdout.lines().collect();
    assert_eq!((ran.code, lines.first()), (3, Some(&"start --login-env")));
    assert!(lines.contains(&"XDG_DATA_DIRS=/usr/share"), "{lines:?}");
    assert!(lines.contains(&"BAZHEN_NOTEBOOK=/the/persons"), "{lines:?}");
    let left = ["mount_Bazhen", "APPIMAGE", "ELECTRON", "LD_LIBRARY_PATH"];
    assert!(
        !left.iter().any(|name| ran.stdout.contains(name)),
        "{lines:?}"
    );
    // A plain start hands on all it has.
    let plain = s.run_of(&binary, &["start"], &apps)?;
    let has = |name: &&str| plain.stdout.contains(*name);
    assert!(left.iter().all(has), "{}", plain.stdout);
    Ok(())
}

/// Electron leaves what it has open to its children, and the daemon runs on once the app has quit.
#[test]
fn start_with_login_env_hands_the_daemons_program_no_file_or_socket_the_app_has_open() -> Res<()> {
    let s = Scene::new()?;
    let binary = cli_beside(&s.root.join("bin"), Some("#!/bin/sh\nls /dev/fd\n"))?;
    // Numbers no shell and no `ls` uses for itself, open to children as Electron's are.
    let (ours, _theirs) = UnixStream::pair()?;
    let file = fcntl_dupfd_cloexec(fs::File::open(&binary)?, 100)?;
    let socket = fcntl_dupfd_cloexec(&ours, 200)?;
    for fd in [&file, &socket] {
        fcntl_setfd(fd, FdFlags::empty())?;
    }
    let apps = [&file, &socket].map(|fd| fd.as_raw_fd().to_string());
    let has = |args: &[&str]| -> Res<Vec<bool>> {
        let ran = s.run_of(&binary, args, &[])?;
        assert_eq!((ran.code, ran.stderr.as_str()), (0, ""));
        let open: Vec<&str> = ran.stdout.lines().collect();
        assert!(open.contains(&"0"), "{open:?}");
        Ok(apps.iter().map(|fd| open.contains(&fd.as_str())).collect())
    };
    // A plain start hands on all it has.
    assert_eq!(has(&["start"])?, [true, true]);
    assert_eq!(has(&["start", "--login-env"])?, [false, false]);
    Ok(())
}

#[test]
fn start_with_login_env_takes_no_home_and_no_port_and_starts_nothing_with_one() -> Res<()> {
    let s = Scene::new()?;
    let binary = cli_beside(&s.root.join("bin"), Some("#!/bin/sh\necho started\n"))?;
    for (option, value) in [("--home", "/h"), ("--port", "7999")] {
        let ran = s.run_of(&binary, &["start", "--login-env", option, value], &[])?;
        let first = ran.stderr.lines().next().unwrap_or_default();
        assert_eq!(
            (ran.code, ran.stdout.as_str(), first),
            (
                2,
                "",
                &*format!("start takes no {option} with --login-env, which finds both itself")
            )
        );
    }
    Ok(())
}

/// The login shell it asks may leave programs of the person's running, which outlive the app.
#[test]
fn find_with_login_env_asks_with_none_of_the_desktop_apps_variables_or_open_files() -> Res<()> {
    let s = Scene::new()?;
    let script = "#!/bin/sh\necho \"$*\"\n/usr/bin/env\nls /dev/fd\nexit 3\n";
    let binary = cli_beside(&s.root.join("bin"), Some(script))?;
    let file = fcntl_dupfd_cloexec(fs::File::open(&binary)?, 100)?;
    fcntl_setfd(&file, FdFlags::empty())?;
    let env = [
        ("APPDIR", "/tmp/.mount_Bazhen"),
        ("ELECTRON_RUN_AS_NODE", "1"),
        ("XDG_DATA_DIRS", "/tmp/.mount_Bazhen/usr/share:/usr/share"),
        // One that is refused where a daemon has to be reached.
        ("BAZHEN_SOCKET", "relative.sock"),
    ];
    let ran = s.run_of(&binary, &["find", "--login-env"], &env)?;
    let lines: Vec<&str> = ran.stdout.lines().collect();
    assert_eq!((ran.code, lines.first()), (3, Some(&"find --login-env")));
    assert!(lines.contains(&"XDG_DATA_DIRS=/usr/share"), "{lines:?}");
    let open = file.as_raw_fd().to_string();
    let left: Vec<_> = lines
        .iter()
        .filter(|line| {
            line.contains("mount_Bazhen") || line.starts_with("ELECTRON") || **line == open
        })
        .collect();
    assert_eq!(left, Vec::<&&str>::new());
    Ok(())
}

#[test]
fn find_asks_no_shell_for_a_line_it_doesnt_take_or_for_its_help() -> Res<()> {
    let s = Scene::new()?;
    let binary = cli_beside(&s.root.join("bin"), Some("#!/bin/sh\necho asked\n"))?;
    let said = |args: &[&str]| -> Res<(i32, String)> {
        let ran = s.run_of(&binary, args, &[])?;
        let all = format!("{}{}", ran.stdout, ran.stderr);
        Ok((ran.code, all.lines().next().unwrap_or_default().to_owned()))
    };
    let no_more = "find takes --login-env, and no more".to_owned();
    assert_eq!(
        [
            said(&["find"])?,
            said(&["find", "--login-env", "--home", "/h"])?,
            said(&["find", "all", "--login-env"])?,
            said(&["find", "--help"])?,
        ],
        [
            (2, no_more.clone()),
            (2, no_more),
            (2, "find takes no all".to_owned()),
            (0, "usage: bazhen find --login-env".to_owned()),
        ]
    );
    // Nobody but the app runs it, so nobody is told of it unasked.
    assert!(
        !s.run_of(&binary, &["--help"], &[])?
            .stdout
            .contains("bazhen find")
    );
    Ok(())
}

#[test]
fn config_check_runs_the_bazhen_daemon_beside_it_whatever_bazhen_socket_holds() -> Res<()> {
    let s = Scene::new()?;
    let script = "#!/bin/sh\nprintf \"%s home=%s\" \"$*\" \"$BAZHEN_HOME\"\nexit 1\n";
    let binary = cli_beside(&s.root.join("bin"), Some(script))?;
    let home = text(&s.home);
    let args = ["config", "check", "--home", home.as_str()];
    let socket = [("BAZHEN_SOCKET", "relative.sock")];
    assert_eq!(
        s.run_of(&binary, &args, &socket)?,
        Ran {
            code: 1,
            stdout: format!("check home={home}"),
            stderr: String::new()
        }
    );
    let none = cli_beside(&s.root.join("target/release"), None)?;
    assert_eq!(
        s.run_of(&none, &args, &socket)?,
        failed(
            1,
            "bazhen config check runs the bazhen-daemon built beside it, and finds none: `make build-daemon` builds it\n".into()
        )
    );
    assert_eq!(s.daemon.routes(), Vec::<String>::new());
    Ok(())
}

#[test]
fn tasks_links_check_runs_the_bazhen_daemon_beside_it_on_its_own_stdin_and_exits_as_it_does()
-> Res<()> {
    let s = Scene::new()?;
    let script = "#!/bin/sh\nprintf \"%s\" \"$*\"\nexit 1\n";
    let binary = cli_beside(&s.root.join("bin"), Some(script))?;
    let socket = [("BAZHEN_SOCKET", "relative.sock")];
    assert_eq!(
        s.run_of(&binary, &["tasks", "links", "check"], &socket)?,
        Ran {
            code: 1,
            stdout: "check-links".to_owned(),
            stderr: String::new()
        }
    );
    assert_eq!(s.daemon.routes(), Vec::<String>::new());
    Ok(())
}

#[test]
fn reaches_the_home_of_home_over_bazhen_home_given_with_a_trailing_slash_too_refusing_a_relative_one()
-> Res<()> {
    let s = Scene::new()?;
    state(&s.daemon)?;
    let home = text(&s.home);
    let other = text(&s.dir.join("other"));
    let flag = s.bazhen_with(
        &["tasks", "list", "--all", "--home", &home],
        &[("BAZHEN_HOME", &other)],
    )?;
    let slash = s.bazhen_with(
        &["tasks", "list", "--all"],
        &[("BAZHEN_HOME", &format!("{home}/"))],
    )?;
    assert_eq!((flag.code, slash.code), (0, 0));
    assert_eq!(s.daemon.routes(), ["GET /v1/state", "GET /v1/state"]);
    let relative = s.bazhen(&["tasks", "list", "--home", "relative/home"])?;
    assert_eq!((relative.code, relative.stdout.as_str()), (1, ""));
    assert!(
        relative.stderr.contains("absolute path"),
        "{}",
        relative.stderr
    );
    assert_eq!(s.daemon.routes().len(), 2);
    Ok(())
}

/// `XDG_RUNTIME_DIR` is Linux's: macOS has none, and keeps the socket in `TMPDIR`.
#[cfg(target_os = "linux")]
#[test]
fn reaches_the_daemon_under_xdg_runtime_dir_with_no_home_given() -> Res<()> {
    let s = Scene::new()?;
    let runtime = s.root.join("xdg");
    fs::create_dir_all(runtime.join("bazhen"))?;
    let theirs = FakeDaemon::listen(&runtime.join("bazhen/bazhen.sock"))?;
    state(&theirs)?;
    let ran = s.bare(
        &["tasks", "list", "--all"],
        &[("XDG_RUNTIME_DIR", &text(&runtime))],
    )?;
    assert_eq!(
        (ran.code, theirs.routes()),
        (0, vec!["GET /v1/state".to_owned()])
    );
    Ok(())
}

/// The first 8 hex digits of `text`'s SHA-256, computed apart from the CLI's own hash.
fn short_hash(text: &str) -> String {
    let [a, b, c, d, ..]: [u8; 32] = Sha256::digest(text.as_bytes()).into();
    format!("{:08x}", u32::from_be_bytes([a, b, c, d]))
}

/// Removes a directory of `/tmp` when it drops.
struct Made(PathBuf);

impl Drop for Made {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn reaches_a_short_directory_of_its_own_under_tmp_when_the_homes_socket_path_is_too_long() -> Res<()>
{
    let s = Scene::new()?;
    let home = s.root.join("h".repeat(100));
    let uid = rustix::process::getuid().as_raw();
    let run = PathBuf::from(format!(
        "/tmp/bazhen-{uid}-{}",
        short_hash(&text(&home.join("run")))
    ));
    fs::create_dir(&run)?;
    let made = Made(run);
    fs::set_permissions(&made.0, fs::Permissions::from_mode(0o700))?;
    let theirs = FakeDaemon::listen(&made.0.join("bazhen.sock"))?;
    state(&theirs)?;
    let ran = s.bazhen_with(
        &["tasks", "list", "--all"],
        &[("BAZHEN_HOME", &text(&home))],
    )?;
    assert_eq!(
        (ran.code, theirs.routes()),
        (0, vec!["GET /v1/state".to_owned()])
    );
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn reaches_tmp_bazhen_uids_with_no_home_and_no_absolute_xdg_runtime_dir() -> Res<()> {
    let s = Scene::new()?;
    let socket = format!(
        "/tmp/bazhen-{}/bazhen.sock",
        rustix::process::getuid().as_raw()
    );
    // A daemon may be listening there; then this says nothing of the CLI.
    if Path::new(&socket).exists() {
        return Ok(());
    }
    let ran = s.bare(&["doctor"], &[("XDG_RUNTIME_DIR", "relative/is/ignored")])?;
    assert_eq!(
        (ran.code, ran.stdout),
        (1, format!("daemon: not running (no answer on {socket})\n"))
    );
    Ok(())
}

/// macOS keeps the socket in `TMPDIR`, whatever `XDG_RUNTIME_DIR` says.
#[cfg(target_os = "macos")]
#[test]
fn reaches_the_daemon_under_tmpdir_on_macos_with_no_home_given() -> Res<()> {
    let s = Scene::new()?;
    let tmp = s.root.join("tmp");
    let runtime = s.root.join("xdg");
    fs::create_dir_all(tmp.join("bazhen"))?;
    fs::create_dir_all(runtime.join("bazhen"))?;
    let ours = FakeDaemon::listen(&tmp.join("bazhen/bazhen.sock"))?;
    let theirs = FakeDaemon::listen(&runtime.join("bazhen/bazhen.sock"))?;
    state(&ours)?;
    state(&theirs)?;
    let ran = s.bare(
        &["tasks", "list", "--all"],
        &[
            ("TMPDIR", &text(&tmp)),
            ("XDG_RUNTIME_DIR", &text(&runtime)),
        ],
    )?;
    assert_eq!(
        (ran.code, ours.routes(), theirs.routes()),
        (0, vec!["GET /v1/state".to_owned()], vec![])
    );
    Ok(())
}
