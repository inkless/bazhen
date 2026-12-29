//! `bazhen start --login-env`, as the desktop app runs it: Bazhen in the person's own environment
//! and on their own home, though the app has neither; and Look again, from a paired page.

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use bazhen_protocol::daemon::{AppStart, EnvRefreshResponse};
use serde_json::json;

use crate::support::{Daemon, Ran, Reply, Res, UP, ran, wait_until};

const MOUNT: &str = "/tmp/.mount_Bazhen";
const DATA_DIRS: &str = "/opt/persons/share";

/// Starts Bazhen as the desktop app does from an `AppImage`, `env` over what that adds.
fn from_appimage(daemon: &mut Daemon, env: &[(&str, &str)]) -> Res<Ran> {
    let path = format!("{MOUNT}:{MOUNT}/usr/sbin:{}", daemon.path()?);
    let dirs = format!("{MOUNT}/usr/share/:{DATA_DIRS}");
    let libraries = format!("{MOUNT}/usr/lib:");
    let apps = [
        ("APPDIR", MOUNT),
        ("APPIMAGE", "/a/Bazhen.AppImage"),
        ("ARGV0", "Bazhen.AppImage"),
        ("OWD", "/a"),
        ("CHROME_DESKTOP", "bazhen.desktop"),
        ("ELECTRON_RUN_AS_NODE", "1"),
        ("FC_FONTATIONS", "1"),
        ("NO_AT_BRIDGE", "1"),
        ("DBUS_SESSION_BUS_ADDRESS", "disabled:"),
        ("PATH", &path),
        ("XDG_DATA_DIRS", &dirs),
        ("LD_LIBRARY_PATH", &libraries),
        ("GSETTINGS_SCHEMA_DIR", &libraries),
    ];
    daemon.app_start(&[&apps, env].concat())
}

/// Each line of `env`, a `NAME=value` one, that an `AppImage`'s start gave it.
fn of_the_app(env: impl IntoIterator<Item = String>) -> Vec<String> {
    let starts = [
        "APPDIR=",
        "APPIMAGE=",
        "ARGV0=",
        "OWD=",
        "CHROME_DESKTOP=",
        "ELECTRON_",
        "FC_FONTATIONS=",
        "NO_AT_BRIDGE=",
        "DBUS_SESSION_BUS_ADDRESS=disabled:",
        "LD_LIBRARY_PATH=",
        "GSETTINGS_SCHEMA_DIR=",
    ];
    env.into_iter()
        .filter(|line| line.contains(MOUNT) || starts.iter().any(|start| line.starts_with(start)))
        .collect()
}

/// A `busctl` that finds no session, and writes the environment of each run of it to a file.
fn helper(daemon: &Daemon) -> Res<PathBuf> {
    let (busctl, wrote) = (
        daemon.home.join("cli/busctl"),
        daemon.home.join("helper-env"),
    );
    std::fs::write(
        &busctl,
        format!("#!/bin/sh\nenv >> '{}'\nexit 1\n", wrote.display()),
    )?;
    std::fs::set_permissions(&busctl, std::fs::Permissions::from_mode(0o755))?;
    Ok(wrote)
}

/// Fails where the daemon, a new agent or shell of its own, or a helper of its start has anything of
/// the app's, or where the agent or the shell lacks what the person has beside it.
fn has_nothing_of_the_app(daemon: &Daemon, helper: &Path) -> Res<()> {
    let lines = |env: std::collections::BTreeMap<String, String>| {
        env.into_iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect::<Vec<_>>()
    };
    let agent = daemon.launch_agent("app")?.agent_id.to_string();
    let shell = daemon.open_shell(json!({}))?;
    wait_until("the shell's terminal", || daemon.terminal_open(&shell))?;
    let agent = lines(daemon.agent_env(&agent)?);
    let shell = lines(daemon.terminal_env(&shell)?);
    // Beside what this computer's own login files add to it.
    let persons = |line: &String| {
        line.strip_prefix("XDG_DATA_DIRS=")
            .is_some_and(|dirs| dirs.split(':').any(|dir| dir == DATA_DIRS))
    };
    for (what, env) in [("agent", &agent), ("shell", &shell)] {
        assert!(env.iter().any(persons), "{what}: {env:?}");
    }
    let written = std::fs::read_to_string(helper)?;
    assert!(written.contains("PATH="), "no helper ran: {written}");
    let all = [
        agent,
        shell,
        written.lines().map(str::to_owned).collect(),
        lines(daemon.own_env()?),
    ];
    assert_eq!(all.map(of_the_app), [const { Vec::<String>::new() }; 4]);
    Ok(())
}

/// What a start that went well told the app.
fn told(ran: &Ran) -> Res<AppStart> {
    if ran.code != Some(0) || ran.stdout.lines().count() != 1 {
        return Err(format!("{ran:?}").into());
    }
    Ok(serde_json::from_str(&ran.stdout)?)
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn starts_from_an_appimage_on_the_home_an_rc_file_names_with_nothing_of_the_apps() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    // Its login files set `BAZHEN_HOME`, as `by_cli` has them, and the app's environment doesn't.
    let mut daemon = Daemon::by_cli("")?;
    let helper = helper(&daemon)?;
    let ran = from_appimage(&mut daemon, &[])?;
    let first = told(&ran)?;
    let data = daemon.home.join("data").display().to_string();
    assert_eq!(
        (first.socket, first.page, first.data_folder, first.already),
        (
            daemon.socket().display().to_string(),
            daemon.url(),
            Some(data),
            false
        )
    );
    assert_eq!(first.failed, None);
    // A login shell slower than a second and a half, as on a busy computer, is rightly said to be
    // waited for.
    let waited = "bazhen waits for your login shell, which says what environment a new terminal \
                  has; it gives it 10s\n";
    assert!(["", waited].contains(&ran.stderr.as_str()), "{ran:?}");
    has_nothing_of_the_app(&daemon, &helper)
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn starts_with_nothing_of_the_apps_where_the_login_shell_hangs_which_it_asks_once_and_says_so()
-> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let mut daemon = Daemon::by_cli("")?;
    let helper = helper(&daemon)?;
    let asked = daemon.home.join("asked");
    for file in [".profile", ".zprofile"] {
        let hangs = format!("echo asked >> '{}'\nsleep 600\n", asked.display());
        std::fs::write(daemon.home.join(file), hangs)?;
    }
    let home = daemon.home.display().to_string();
    let ran = from_appimage(&mut daemon, &[("BAZHEN_HOME", &home)])?;
    let told = told(&ran)?;
    let why = "it didn't answer within 10 s";
    assert_eq!((told.already, told.failed.as_deref()), (false, Some(why)));
    let data = format!("Bazhen keeps its data in {home}/data. If your shell's files set");
    assert!(
        ran.stderr.contains(why) && ran.stderr.contains(&data),
        "{ran:?}"
    );
    assert_eq!(std::fs::read_to_string(&asked)?, "asked\n");
    // The daemon didn't ask it, and says what came of it all the same.
    let log = std::fs::read_to_string(daemon.home.join("state/daemon.log"))?;
    let doctor = daemon.bazhen(&["doctor"])?.out();
    assert!(log.contains(why), "{log}");
    assert!(doctor.contains(why), "{doctor}");
    has_nothing_of_the_app(&daemon, &helper)
}

/// A terminal of the person's, whose login files alone say where Bazhen's home is. The socket is
/// under `run`, and the Bazhen there is stopped when this drops.
struct Terminal {
    cli: PathBuf,
    home: PathBuf,
    path: String,
    run: String,
}

impl Terminal {
    /// On `daemon`'s folder, with no Bazhen started yet.
    fn on(daemon: &Daemon) -> Res<Self> {
        let run = daemon.home.join("rt");
        std::fs::create_dir(&run)?;
        Ok(Self {
            cli: daemon.cli.clone(),
            home: daemon.home.clone(),
            path: daemon.path()?.to_owned(),
            run: run.display().to_string(),
        })
    }

    /// Has the login files keep Bazhen's data under `data`, and say no more.
    fn keeps_data_in(&self, data: &str) -> Res<()> {
        let line = format!("export XDG_DATA_HOME='{data}'\n");
        for file in [".profile", ".zprofile"] {
            std::fs::write(self.home.join(file), &line)?;
        }
        Ok(())
    }

    fn runs(&self, port: u16, args: &[&str]) -> Res<Ran> {
        let mut command = Command::new("/bin/sh");
        command
            .args(["-l", "-c", r#"exec "$0" "$@""#])
            .arg(&self.cli)
            .args(args)
            .env_clear()
            .env("HOME", &self.home)
            .env("PATH", &self.path)
            .env("BAZHEN_PORT", port.to_string())
            .env("XDG_RUNTIME_DIR", &self.run);
        ran(&mut command, UP, "bazhen from a terminal")
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.runs(0, &["stop"]);
    }
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn keeps_one_store_with_a_terminal_where_an_rc_file_moves_the_data_folder() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let mut daemon = Daemon::by_cli("")?;
    let home = daemon.home.clone();
    let at = |name: &str| home.join(name).display().to_string();
    let (moved, elsewhere) = (at("moved"), at("elsewhere"));
    let terminal = Terminal::on(&daemon)?;
    let run = terminal.run.clone();
    terminal.keeps_data_in(&moved)?;
    let first = told(&daemon.app_start(&[("XDG_RUNTIME_DIR", &run)])?)?;
    assert_eq!(first.data_folder, Some(format!("{moved}/bazhen")));
    assert_eq!(first.socket, format!("{run}/bazhen/bazhen.sock"));
    let task = ["tasks", "create", "--title", "Kept", "--brief", "b"];
    let made = terminal.runs(daemon.port, &task)?;
    assert_eq!(made.code, Some(0), "{made:?}");

    // Another folder, on the same socket: it is the Bazhen that runs, and no second one.
    terminal.keeps_data_in(&elsewhere)?;
    let again = told(&daemon.app_start(&[("XDG_RUNTIME_DIR", &run)])?)?;
    assert_eq!(
        (again.already, again.data_folder, again.socket),
        (true, None, first.socket)
    );
    assert!(!Path::new(&elsewhere).exists());

    terminal.keeps_data_in(&moved)?;
    for verb in ["stop", "start"] {
        let ran = terminal.runs(daemon.port, &[verb])?;
        assert_eq!(ran.code, Some(0), "{ran:?}");
    }
    let listed = terminal.runs(daemon.port, &["tasks", "list"])?;
    assert!(listed.stdout.contains("Kept"), "{listed:?}");
    assert!(!home.join(".local/share/bazhen").exists());
    Ok(())
}

/// Starts Bazhen with `program`, typed in a terminal by someone whose login shell is `shell`, and
/// fails where it isn't on the data folder that shell's files name.
fn starts_in_a_terminal(program: impl Fn(&Daemon) -> PathBuf, shell: &str) -> Res<()> {
    let mut daemon = Daemon::by_cli("")?;
    let moved = daemon.home.join("moved").display().to_string();
    let terminal = Terminal::on(&daemon)?;
    terminal.keeps_data_in(&moved)?;
    let env = [("XDG_RUNTIME_DIR", terminal.run.as_str()), ("SHELL", shell)];
    let ran = daemon.app_start_in_terminal(&program(&daemon), &env)?;
    let told = told(&ran)?;
    assert_eq!(
        (told.shell.as_str(), told.failed, told.data_folder),
        (shell, None, Some(format!("{moved}/bazhen"))),
        "{}",
        ran.stderr
    );
    Ok(())
}

/// A shell with job control stops itself where it finds itself in a terminal's background.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn asks_the_login_shell_away_from_the_terminal_it_is_typed_in() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    starts_in_a_terminal(|daemon| daemon.cli.clone(), "/bin/bash")
}

/// The daemon's program then leads the terminal's session, so it can't leave that itself.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn asks_the_login_shell_away_from_a_terminal_whose_session_it_leads() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    starts_in_a_terminal(|daemon| daemon.binary.clone(), "/bin/sh")
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn starts_nothing_on_a_home_that_is_no_full_path_and_says_so_as_in_a_terminal() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let mut daemon = Daemon::by_cli("")?;
    daemon.login_env(&[("BAZHEN_HOME", "rel")])?;
    let refused = daemon.app_start(&[])?;
    let words = "BAZHEN_HOME must be an absolute path, not rel\n";
    assert_eq!(
        (
            refused.code,
            refused.stdout.as_str(),
            refused.stderr.as_str()
        ),
        (Some(1), "", words)
    );
    let typed = daemon.bazhen_with(&["start"], &[("BAZHEN_HOME", "rel")])?;
    assert_eq!((typed.code, typed.stderr.as_str()), (Some(1), words));
    assert!(!daemon.home.join("data/bazhen.db").exists());
    assert!(!daemon.home.join(".local").exists());
    Ok(())
}

/// What `POST /v1/daemon/env/ask` answers the browser that sends `shows`.
fn look_again(daemon: &Daemon, shows: &[(&str, &str)]) -> Res<Reply> {
    let url = daemon.url();
    let headers = [&[("Origin", url.as_str())], shows].concat();
    daemon.browser("POST", "/v1/daemon/env/ask", &headers, None::<&()>)
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_paired_page_alone_has_the_login_shell_asked_again_and_new_agents_have_its_answer() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let mut daemon = Daemon::by_cli("")?;
    told(&daemon.app_start(&[])?)?;
    let phone = daemon.pair_browser("Phone", &daemon.url())?;
    let agent = daemon.launch_agent("before")?.agent_id.to_string();
    let token = daemon.token_of(&agent)?;
    let added = |key: &str| -> Res<Option<String>> {
        let agent = daemon.launch_agent(key)?.agent_id.to_string();
        Ok(daemon.agent_env(&agent)?.remove("ADDED"))
    };

    daemon.login_env(&[("ADDED", "since")])?;
    let path = "/v1/daemon/env/ask";
    let by_token = [("bazhen-agent-token", token.as_str())];
    let agents = daemon.call_with("POST", path, &by_token, None::<&()>)?;
    let refused = [
        agents.status,
        look_again(&daemon, &by_token)?.status,
        look_again(&daemon, &[])?.status,
    ];
    assert_eq!((refused, added("refused")?), ([403, 401, 401], None));

    let phones = [("authorization", phone.as_str())];
    let answers = std::thread::scope(|scope| {
        [(); 2]
            .map(|()| scope.spawn(|| look_again(&daemon, &phones).map_err(|e| e.to_string())))
            .map(std::thread::ScopedJoinHandle::join)
    });
    for answer in answers {
        let answer = answer.map_err(|_| "a press panicked")??;
        assert_eq!(answer.status, 200, "{answer:?}");
        assert!(
            answer
                .json::<EnvRefreshResponse>()?
                .unchanged
                .iter()
                .any(|id| id.as_str() == agent)
        );
    }
    assert_eq!(added("after")?.as_deref(), Some("since"));
    Ok(())
}

/// What the page is told where no program is found, and why a start of Codex under `key` failed.
fn without_codex(daemon: &Daemon, key: &str) -> Res<(Option<serde_json::Value>, String)> {
    let listed: serde_json::Value = daemon.call("GET", "/v1/launchers", None::<&()>)?.json()?;
    let asked = json!({ "idempotencyKey": key, "harness": "codex", "cwd": daemon.work() });
    let started = daemon.call("POST", "/v1/agents", Some(&asked))?;
    Ok((listed.get("noneFound").cloned(), started.error()?.message))
}

/// The stand-in only says that it ran, so each start of it fails.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_codex_installed_since_is_found_and_run_once_a_paired_page_looks_again() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let mut daemon = Daemon::by_cli("")?;
    let bare = ("PATH", "/usr/bin:/bin");
    daemon.login_env(&[bare])?;
    told(&daemon.app_start(&[bare])?)?;
    let phone = daemon.pair_browser("Phone", &daemon.url())?;
    let phones = [("authorization", phone.as_str())];
    let looked = || -> Res<u16> { Ok(look_again(&daemon, &phones)?.status) };
    let none = Some(json!({}));
    assert_eq!(without_codex(&daemon, "none")?.0, none);
    assert_eq!((looked()?, without_codex(&daemon, "still")?.0), (200, none));

    let bin = daemon.home.join("installed");
    std::fs::create_dir(&bin)?;
    let codex = bin.join("codex");
    std::fs::write(&codex, "#!/bin/sh\necho the stand-in ran >&2\nexit 3\n")?;
    std::fs::set_permissions(&codex, std::fs::Permissions::from_mode(0o755))?;
    daemon.login_env(&[("PATH", &format!("{}:/usr/bin:/bin", bin.display()))])?;
    let refreshed = daemon.bazhen(&["env", "refresh"])?;
    assert_eq!(refreshed.code, Some(0), "{refreshed:?}");
    let (found, why) = without_codex(&daemon, "refreshed")?;
    assert_eq!(found, None);
    assert!(why.contains("No such file or directory"), "{why}");

    assert_eq!(looked()?, 200);
    let (found, why) = without_codex(&daemon, "looked")?;
    assert_eq!(found, None);
    assert!(why.contains("the stand-in ran"), "{why}");
    Ok(())
}
