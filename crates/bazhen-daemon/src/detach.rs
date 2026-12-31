//! `bazhen-daemon start`: the daemon in a session of its own, outliving the terminal
//! that started it, with its output in the state directory.

use std::fs::OpenOptions;
use std::io::{Read as _, Seek as _, SeekFrom, Write};
use std::os::fd::AsFd as _;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

use bazhen_protocol::daemon::AppStart;
use rustix::process::Pid;

use crate::env::login::Failed;
use crate::env::{Env, EnvRules, Fallback, hand_off};
use crate::port::Chosen;
use crate::port::LOOPBACK;
use crate::probe::{Answer, page_port, probe, silence};
use crate::serve::HELD_EXIT;
use crate::session::in_own_session;
use crate::starting::Step;

/// The argument the started daemon is run with: it serves only as the leader of the session it
/// was started in.
pub(crate) const SESSION_ARG: &str = "--session";

/// How long `start` waits on a daemon that is alive but doesn't answer yet.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Waits {
    /// After it, a wait for the login shell is said.
    pub(crate) patience: Duration,
    /// After it, any wait is.
    pub(crate) notice_after: Duration,
    /// After it, the start is given up: a loaded machine's stays well inside.
    pub(crate) give_up_after: Duration,
}

pub(crate) const WAITS: Waits = Waits {
    patience: Duration::from_millis(1500),
    notice_after: Duration::from_secs(10),
    give_up_after: Duration::from_secs(120),
};

const POLL: Duration = Duration::from_millis(200);
const LOG_TAIL_LINES: usize = 20;

/// Said of a daemon of another build, which this one can't speak to.
pub(crate) const ANOTHER_BUILD: &str =
    "the daemon runs another build of Bazhen: restart it with `bazhen restart`";

/// What starting needs.
pub(crate) struct Detach<'a> {
    /// This program, run again to serve.
    pub(crate) exe: &'a Path,
    pub(crate) socket: &'a Path,
    pub(crate) state: &'a Path,
    /// The port the daemon would serve on, by the settings this start read.
    pub(crate) port: u16,
    pub(crate) protocol_id: &'a str,
    pub(crate) env: &'a Env,
    pub(crate) rules: &'a EnvRules,
    pub(crate) waits: Waits,
    /// Set where the desktop app started it, which reads what came of it.
    pub(crate) app: Option<App<'a>>,
}

/// What moves a home, or its socket, in words to show.
const MOVES_HOME: &str = if cfg!(target_os = "macos") {
    "BAZHEN_HOME, an XDG folder or TMPDIR"
} else {
    "BAZHEN_HOME or an XDG folder"
};

/// What a start for the desktop app has found before the daemon is looked for.
#[derive(Debug, Clone, Copy)]
pub(crate) struct App<'a> {
    pub(crate) shell: &'a str,
    /// Why that login shell didn't say where the person's home is.
    pub(crate) failed: Option<Failed>,
    pub(crate) data_folder: &'a str,
}

/// Its environment by name alone: a value may be a secret of the user's.
impl std::fmt::Debug for Detach<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Detach")
            .field("exe", &self.exe)
            .field("socket", &self.socket)
            .field("state", &self.state)
            .field("port", &self.port)
            .field("protocol_id", &self.protocol_id)
            .field("env", &self.env.keys().collect::<Vec<_>>())
            .field("rules", &self.rules)
            .field("waits", &self.waits)
            .field("app", &self.app)
            .finish()
    }
}

/// Starts the daemon unless one answers already, and says whether it came up: it fails as soon as
/// the daemon exits with nothing answering, unless it exited because another daemon holds the
/// start-up lock, and otherwise waits for an answer as `o.waits` says, naming the step of the
/// start-up the daemon is in when it says it waits on and when it gives up.
/// Output that can't be written has no one to tell.
pub(crate) fn detach(o: &Detach<'_>, out: &mut dyn Write, err: &mut dyn Write) -> ExitCode {
    match probe(o.socket) {
        Answer::Nothing => {}
        Answer::Silent { seen } => {
            let _ = writeln!(err, "{}", silence(&o.socket.display().to_string(), &seen));
            return ExitCode::FAILURE;
        }
        Answer::Daemon { protocol_id } => {
            let another = protocol_id.as_deref() != Some(o.protocol_id);
            if let Some(app) = &o.app {
                tell(o, app, Found::Running, out);
                if another {
                    let _ = writeln!(err, "warning: {ANOTHER_BUILD}");
                }
                return ExitCode::SUCCESS;
            }
            let _ = writeln!(out, "bazhen is already running at {}", served_at(o));
            if another {
                let _ = writeln!(out, "  warning: {ANOTHER_BUILD}");
            }
            return ExitCode::SUCCESS;
        }
    }
    let log = o.state.join("daemon.log");
    let (mut daemon, from) = match spawn(o, &log) {
        Ok(spawned) => spawned,
        Err(e) => {
            let _ = writeln!(err, "bazhen can't start the daemon: {e}");
            return ExitCode::FAILURE;
        }
    };
    let begun = Instant::now();
    let mut noticed = false;
    let mut asking = false;
    loop {
        // Read before the probe: a daemon that lost a race with another start exits only once
        // the winner answers, so the probe after its exit finds the winner. One that found the
        // lock held throughout its wait exits HELD_EXIT, and the holder may yet answer, so the
        // start waits on for it. A wait that errs reads as no exit.
        let exited = daemon
            .try_wait()
            .ok()
            .flatten()
            .filter(|status| status.code() != Some(HELD_EXIT.into()));
        if matches!(probe(o.socket), Answer::Daemon { .. }) {
            let own = is_served_by(o.socket, &mut daemon);
            say_started(o, own, &ours_in(&log, from), out, err);
            return ExitCode::SUCCESS;
        }
        if let Some(status) = exited {
            let _ = writeln!(
                err,
                "bazhen's daemon exited ({status}) before it answered; {}",
                log_tail(&log)
            );
            return ExitCode::FAILURE;
        }
        let waited = begun.elapsed();
        if waited >= o.waits.give_up_after {
            let at = step_in(&log, from).map_or_else(
                || "it had begun no step".to_owned(),
                |step| format!("it was still {}", step.name()),
            );
            let _ = writeln!(
                err,
                "bazhen did not start within {:?}: {at}, and runs on, so may yet answer \
                 (`bazhen status` says); {}",
                o.waits.give_up_after,
                log_tail(&log)
            );
            return ExitCode::FAILURE;
        }
        if !asking && waited >= o.waits.patience && step_in(&log, from) == Some(Step::Environment) {
            asking = true;
            let _ = writeln!(
                err,
                "bazhen waits for your login shell, which says what environment a new terminal \
                 has; it gives it {:?}",
                crate::env::login::LIMIT
            );
        }
        if !noticed && waited >= o.waits.notice_after {
            noticed = true;
            let at = step_in(&log, from).map_or("it has begun no step yet", Step::name);
            let _ = writeln!(
                err,
                "bazhen is still starting after {:?}: {at}; it waits up to {:?}",
                o.waits.notice_after, o.waits.give_up_after
            );
        }
        std::thread::sleep(POLL);
    }
}

/// Whether `daemon` is what listens on `socket`, by the process the kernel names there. One that lost
/// the race to another start's runs on for a while, so that it runs doesn't say. Not known is no.
fn is_served_by(socket: &Path, daemon: &mut Child) -> bool {
    let listener =
        UnixStream::connect(socket).and_then(|stream| bazhen_pid::peer_pid(stream.as_fd()));
    // Asked after: until it is waited for, no other process has its pid.
    matches!(daemon.try_wait(), Ok(None))
        && listener.is_ok_and(|pid| pid == Pid::from_child(daemon))
}

/// Says that Bazhen came up, what `said`, the daemon's own log, has of the start, and to the desktop
/// app where it answers. It is this start's `own` unless another's came first.
fn say_started(o: &Detach<'_>, own: bool, said: &str, out: &mut dyn Write, err: &mut dyn Write) {
    let fallback = Fallback::last_in(said);
    if let Some(app) = &o.app {
        let found = if own {
            Found::Started(fallback)
        } else {
            Found::Running
        };
        tell(o, app, found, out);
    } else {
        let _ = writeln!(out, "bazhen is running at {}", served_at(o));
    }
    if let Some(chosen) = Chosen::last_in(said) {
        let beside: &mut dyn Write = if o.app.is_some() { err } else { out };
        let _ = writeln!(beside, "{}", chosen.text());
    }
    if let Some(fallback) = fallback {
        let advice = match &o.app {
            None => fallback.advice().to_owned(),
            // A terminal may look for another home, which `bazhen start` there would begin on.
            Some(_) => format!(
                "Once it answers, stop this Bazhen with `BAZHEN_SOCKET={} bazhen stop`, then open \
                 the app again. Agents and shells keep running.",
                crate::harnesses::word(&o.socket.display().to_string())
            ),
        };
        let _ = writeln!(
            err,
            "warning: your login shell gave no environment: {}. {advice}",
            fallback.text()
        );
    }
    if let Some(App {
        failed: Some(_),
        data_folder,
        ..
    }) = o.app
        && own
    {
        let _ = writeln!(
            err,
            "Bazhen keeps its data in {data_folder}. If your shell's files set {MOVES_HOME}, this \
             isn't the Bazhen your terminals use"
        );
    }
}

/// The daemon that answers a start for the desktop app.
#[derive(Debug, Clone, Copy)]
enum Found {
    /// This start's own, with what it fell back on.
    Started(Option<Fallback>),
    /// Another start's, whose data folder this one can't know: the socket may be the same for two.
    Running,
}

/// Tells the desktop app where Bazhen answers, in one line.
fn tell(o: &Detach<'_>, app: &App<'_>, found: Found, out: &mut dyn Write) {
    let (data_folder, already, failed) = match found {
        Found::Started(fallback) => {
            let failed = app.failed.or(fallback.map(|f| f.why));
            (Some(app.data_folder), false, failed)
        }
        Found::Running => (None, true, app.failed),
    };
    let told = AppStart {
        socket: o.socket.display().to_string(),
        page: served_at(o),
        data_folder: data_folder.map(str::to_owned),
        already,
        shell: app.shell.to_owned(),
        failed: failed.map(|why| why.why().to_owned()),
    };
    // A message of strings always serializes.
    if let Ok(line) = serde_json::to_string(&told) {
        let _ = writeln!(out, "{line}");
    }
}

/// Where the daemon that answers serves its page, which may be on another port than this start's
/// settings say.
fn served_at(o: &Detach<'_>) -> String {
    let port = page_port(o.socket).unwrap_or(o.port);
    format!("http://{LOOPBACK}:{port}")
}

/// The step the daemon last said began, in what it appended to `log` past `from`: the log keeps
/// the lines of every start before this one.
fn step_in(log: &Path, from: u64) -> Option<Step> {
    Step::last_in(&ours_in(log, from))
}

/// What the daemon appended to `log` past `from`; nothing where it can't be read.
fn ours_in(log: &Path, from: u64) -> String {
    let mut ours = Vec::new();
    let read = std::fs::File::open(log).and_then(|mut file| {
        file.seek(SeekFrom::Start(from))?;
        file.read_to_end(&mut ours)
    });
    read.map_or_else(
        |_| String::new(),
        |_| String::from_utf8_lossy(&ours).into_owned(),
    )
}

/// `log`, named, then its last lines.
fn log_tail(log: &Path) -> String {
    let text = std::fs::read(log).unwrap_or_default();
    format!(
        "{} ends:\n{}",
        log.display(),
        tail(&String::from_utf8_lossy(&text), LOG_TAIL_LINES)
    )
}

/// The daemon, run with its output appended to `log`, from `/` rather than the starting shell's
/// directory, which it would otherwise hold open, in a session of its own from the fork, and with
/// the environment handed off, and how long `log` was before it. It outlives this process, which
/// drops the `Child` without waiting once the daemon answers.
fn spawn(o: &Detach<'_>, log: &PathBuf) -> std::io::Result<(Child, u64)> {
    let out = OpenOptions::new().create(true).append(true).open(log)?;
    let from = out.metadata()?.len();
    let err = out.try_clone()?;
    let at = jiff::Timestamp::now();
    in_own_session(&mut Command::new(o.exe))
        .arg(SESSION_ARG)
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(out)
        .stderr(err)
        .env_clear()
        .envs(hand_off(
            o.env,
            o.rules,
            at,
            o.app.and_then(|app| app.failed),
        ))
        .spawn()
        .map(|child| (child, from))
}

/// The last `lines` lines of `text`, without its trailing newlines.
fn tail(text: &str, lines: usize) -> String {
    let all: Vec<&str> = text.trim_end().split('\n').collect();
    all.get(all.len().saturating_sub(lines)..)
        .unwrap_or_default()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use crate::testing::Made as _;
    use std::process::Stdio;

    use rustix::process::{Pid, getsid};

    use super::*;

    #[test]
    fn a_detach_shows_its_environment_by_name_alone() {
        let env = Env::from([("API_KEY".into(), "s3cret".into())]);
        let detach = Detach {
            exe: Path::new("/opt/bazhen/bazhen-daemon"),
            socket: Path::new("/run/bazhen.sock"),
            state: Path::new("/var/lib/bazhen"),
            port: 1,
            protocol_id: "this-build",
            env: &env,
            rules: &EnvRules::default(),
            waits: WAITS,
            app: None,
        };
        for shown in [format!("{detach:?}"), format!("{detach:#?}")] {
            assert!(!shown.contains("s3cret"), "{shown}");
            assert!(shown.contains(r#""API_KEY""#), "{shown}");
            assert!(shown.contains("/run/bazhen.sock"), "{shown}");
        }
    }

    /// The session `command`'s child is in, read while it waits on its stdin, then let end by
    /// closing that.
    fn session_of(command: &mut Command) -> (Pid, Pid) {
        let mut child = command
            .args(["-c", "read line || true"])
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        let pid = Pid::from_child(&child);
        let sid = getsid(Some(pid)).unwrap();
        drop(child.stdin.take());
        assert!(child.wait().unwrap().success());
        (sid, pid)
    }

    #[test]
    fn the_daemon_leads_a_session_of_its_own_from_the_fork_and_a_plain_child_does_not() {
        let (session, leader) = session_of(in_own_session(&mut Command::new("/bin/sh")));
        let (inherited, child) = session_of(&mut Command::new("/bin/sh"));
        assert_eq!(session, leader);
        assert_ne!(inherited, child);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn refuses_a_socket_something_holds_without_answering_and_starts_nothing() {
        let dir = crate::testing::TempDir::new("detach-silent");
        let socket = dir.path().join("bazhen.sock");
        let _stuck = crate::testing::FullBacklog::at(&socket);
        // A daemon started from here fails at once, and the wait for it says so.
        let exe = dir.path().join("no-such-daemon");
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = detach(
            &Detach {
                exe: &exe,
                socket: &socket,
                state: dir.path(),
                port: 1,
                protocol_id: "this-build",
                env: &Env::new(),
                rules: &EnvRules::default(),
                waits: WAITS,
                app: None,
            },
            &mut out,
            &mut err,
        );
        let err = String::from_utf8(err).unwrap();
        assert_eq!(code, ExitCode::FAILURE);
        assert!(
            err.starts_with(&format!(
                "bazhen won't start over {}: something may hold it",
                socket.display()
            )),
            "{err}"
        );
        assert_eq!(out, b"");
    }

    const URL: &str = "http://127.0.0.1:1";
    /// What a lingering stand-in waits for before it ends: made once `detach` has returned.
    const RELEASE: &str = "release";
    const PROTOCOL: &str = "this-build";

    /// A daemon in `dir` that writes its pid to `dir/pid`, then runs `script` in place of serving,
    /// which must end by itself.
    fn stand_in(dir: &Path, script: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt as _;
        let exe = dir.join("daemon");
        let pid = dir.join("pid");
        std::fs::write(
            &exe,
            format!("#!/bin/sh\necho $$ > '{}'\n{script}\n", pid.display()),
        )
        .unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        exe
    }

    /// A stand-in's wait, of at most 30 s, for `path` to appear.
    fn until_there(path: &Path) -> String {
        format!(
            "i=0\nwhile [ ! -e '{}' ] && [ $i -lt 600 ]; do sleep 0.05; i=$((i+1)); done",
            path.display()
        )
    }

    /// Waits for the stand-in in `dir` to end, which `detach` leaves to run once it answers, so
    /// that no test leaves it running. One `detach` waited for already is no child to wait for.
    fn ended(dir: &Path) {
        let pid = std::fs::read_to_string(dir.join("pid")).unwrap();
        let pid = Pid::from_raw(pid.trim().parse().unwrap()).unwrap();
        let _ = rustix::process::waitpid(Some(pid), rustix::process::WaitOptions::empty());
    }

    fn appeared(path: &Path) {
        while !path.exists() {
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn health() -> String {
        format!(r#"{{"status":"ok","protocolId":"{PROTOCOL}"}}"#)
    }

    /// Answers every health probe on `socket` as a daemon of this build, from a thread, once
    /// `first` returns, then creates `answering`.
    fn answers(socket: PathBuf, answering: PathBuf, first: impl FnOnce() + Send + 'static) {
        use std::io::Read as _;
        std::thread::spawn(move || {
            first();
            let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
            std::fs::write(&answering, b"").unwrap();
            let body = health();
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut asked = Vec::new();
                let mut byte = [0; 1];
                while !asked.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap() == 1 {
                    asked.push(byte[0]);
                }
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n{body}",
                    body.len()
                );
            }
        });
    }

    /// `detach` of `exe` with its state in `dir`: its exit, what it said on each stream, and how
    /// long it took.
    fn started(exe: &Path, dir: &Path) -> (ExitCode, String, String, Duration) {
        started_waiting(exe, dir, WAITS)
    }

    /// As `started`, waiting as `waits` says.
    fn started_waiting(
        exe: &Path,
        dir: &Path,
        waits: Waits,
    ) -> (ExitCode, String, String, Duration) {
        started_for(None, exe, dir, waits)
    }

    /// As `started_waiting`, for the desktop app where `app` is given.
    fn started_for(
        app: Option<App<'_>>,
        exe: &Path,
        dir: &Path,
        waits: Waits,
    ) -> (ExitCode, String, String, Duration) {
        let env: Env = [("PATH".into(), "/usr/bin:/bin".into())].into();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let begun = Instant::now();
        let code = detach(
            &Detach {
                exe,
                socket: &dir.join("bazhen.sock"),
                state: dir,
                port: 1,
                protocol_id: PROTOCOL,
                env: &env,
                rules: &EnvRules::default(),
                waits,
                app,
            },
            &mut out,
            &mut err,
        );
        let took = begun.elapsed();
        std::fs::write(dir.join(RELEASE), b"").unwrap();
        ended(dir);
        let text = |bytes| String::from_utf8(bytes).unwrap();
        (code, text(out), text(err), took)
    }

    #[test]
    fn fails_as_soon_as_its_daemon_exits_without_answering_with_the_reason_from_its_log() {
        let dir = crate::testing::TempDir::new("detach-exited");
        let exe = stand_in(
            dir.path(),
            "echo \"bazhen can't listen on http://127.0.0.1:1: Address already in use\" >&2\nexit 1",
        );
        let (code, out, err, took) = started(&exe, dir.path());
        assert_eq!((code, out.as_str()), (ExitCode::FAILURE, ""));
        assert!(took < Duration::from_secs(2), "took {took:?}: {err}");
        assert_eq!(
            err,
            format!(
                "bazhen's daemon exited (exit status: 1) before it answered; {} ends:\n\
                 bazhen can't listen on http://127.0.0.1:1: Address already in use\n",
                dir.path().join("daemon.log").display()
            )
        );
    }

    const APP: App<'_> = App {
        shell: "/bin/zsh",
        failed: None,
        data_folder: "/data/bazhen",
    };

    /// What `app` is told by a start in `dir` that succeeds, its socket left out once it is seen to
    /// be the one there, and what the start said beside it.
    fn told(app: App<'_>, exe: &Path, dir: &Path) -> (AppStart, String) {
        let (code, out, err, _) = started_for(Some(app), exe, dir, WAITS);
        assert_eq!((code, out.lines().count()), (ExitCode::SUCCESS, 1), "{err}");
        let told: AppStart = serde_json::from_str(&out).unwrap();
        assert_eq!(told.socket, dir.join("bazhen.sock").display().to_string());
        let socket = String::new();
        (AppStart { socket, ..told }, err)
    }

    /// Answers `ARGV[2]` on the socket `ARGV[0]` until `ARGV[1]` is there, for 30 s at most.
    const SERVES: &str = r#"use IO::Socket::UNIX; $SIG{PIPE} = "IGNORE";
        my ($path, $release, $body) = @ARGV;
        my $socket = IO::Socket::UNIX->new(Local => $path, Listen => 8) or die "$path: $!";
        my $end = time + 30;
        until (-e $release || time > $end) {
            my $ready = ""; vec($ready, fileno($socket), 1) = 1;
            next unless select($ready, undef, undef, 0.02) > 0;
            my $client = $socket->accept or next;
            my $asked = "";
            while ($asked !~ /\r\n\r\n$/) { sysread($client, my $byte, 1) or last; $asked .= $byte }
            print $client "HTTP/1.1 200 OK\r\ncontent-length: ", length $body, "\r\n\r\n$body";
        }"#;

    /// The same of a start whose own daemon runs `script`, then answers.
    fn told_once_up(name: &str, app: App<'_>, script: &str) -> (AppStart, String) {
        let dir = crate::testing::TempDir::new(name);
        let dir = dir.path();
        let serves = format!(
            "{script}\nexec perl -e '{SERVES}' '{}' '{}' '{}'",
            dir.join("bazhen.sock").display(),
            dir.join(RELEASE).display(),
            health()
        );
        let (told, err) = told(app, &stand_in(dir, &serves), dir);
        (told, err.replace(&dir.display().to_string(), "/run"))
    }

    /// The same of a start that another's daemon came before, its own still alive.
    fn told_after_losing(name: &str, app: App<'_>) -> (AppStart, String) {
        let dir = crate::testing::TempDir::new(name);
        let dir = dir.path();
        let up = dir.join("up");
        let release = until_there(&dir.join(RELEASE));
        let exe = stand_in(dir, &format!("touch '{}'\n{release}", up.display()));
        answers(dir.join("bazhen.sock"), dir.join("answering"), move || {
            appeared(&up);
        });
        told(app, &exe, dir)
    }

    fn told_of(data_folder: Option<&str>, already: bool, failed: Option<&str>) -> AppStart {
        AppStart {
            socket: String::new(),
            page: URL.to_owned(),
            data_folder: data_folder.map(str::to_owned),
            already,
            shell: APP.shell.to_owned(),
            failed: failed.map(str::to_owned),
        }
    }

    #[test]
    fn tells_the_app_in_one_line_where_its_bazhen_answers_and_keeps_its_data() {
        assert_eq!(
            told_once_up("detach-app", APP, "true"),
            (told_of(Some(APP.data_folder), false, None), String::new())
        );
    }

    #[test]
    fn warns_the_app_whose_login_shell_gave_no_answer_that_a_terminal_may_use_another_home() {
        let fallback = Fallback {
            why: Failed::TimedOut,
            inside: None,
        };
        let app = App {
            failed: Some(fallback.why),
            ..APP
        };
        let logs = format!("cat >&2 <<'END'\n{}\nEND", fallback.logged());
        let (told, err) = told_once_up("detach-app-fell-back", app, &logs);
        let why = "it didn't answer within 10 s";
        assert_eq!(told, told_of(Some(APP.data_folder), false, Some(why)));
        let moves = if cfg!(target_os = "macos") {
            "BAZHEN_HOME, an XDG folder or TMPDIR"
        } else {
            "BAZHEN_HOME or an XDG folder"
        };
        assert_eq!(
            err,
            format!(
                "warning: your login shell gave no environment: {why}, so agents get the \
                 environment it was started in. Once it answers, stop this Bazhen with \
                 `BAZHEN_SOCKET='/run/bazhen.sock' bazhen stop`, then open the app again. Agents and \
                 shells keep running.\nBazhen keeps its data in /data/bazhen. If your shell's files \
                 set {moves}, this isn't the Bazhen your terminals use\n"
            )
        );
    }

    /// A daemon that lost the race runs on for a while before it sees that and exits.
    #[test]
    fn claims_no_other_starts_daemon_while_its_own_still_runs_and_says_why_its_shell_failed() {
        let app = App {
            failed: Some(Failed::TimedOut),
            ..APP
        };
        let why = Failed::TimedOut.why();
        assert_eq!(
            told_after_losing("detach-app-lost", app),
            (told_of(None, true, Some(why)), String::new())
        );
    }

    #[test]
    fn says_why_the_shell_it_asked_failed_though_its_daemons_log_does_not() {
        let app = App {
            failed: Some(Failed::Unanswered),
            ..APP
        };
        let (told, _) = told_once_up("detach-app-unlogged", app, "true");
        let why = Failed::Unanswered.why();
        assert_eq!(told, told_of(Some(APP.data_folder), false, Some(why)));
    }

    /// Its login shell may name another folder than the one that daemon uses, on the same socket.
    #[test]
    fn tells_the_app_of_a_bazhen_that_ran_already_and_claims_no_data_folder_for_it() {
        let dir = crate::testing::TempDir::new("detach-app-already");
        let dir = dir.path();
        let answering = dir.join("answering");
        answers(dir.join("bazhen.sock"), answering.clone(), || ());
        appeared(&answering);
        // No child is waited for: a start that made one would write its own.
        std::fs::write(dir.join("pid"), i32::MAX.to_string()).unwrap();
        let found = told(APP, &stand_in(dir, "exit 1"), dir);
        assert_eq!(found, (told_of(None, true, None), String::new()));
        assert_eq!(
            std::fs::read_to_string(dir.join("pid")).unwrap(),
            i32::MAX.to_string()
        );
    }

    #[test]
    fn waits_for_a_daemon_that_is_alive_but_slow_to_answer() {
        let dir = crate::testing::TempDir::new("detach-slow");
        let ready = dir.path().join("started");
        let exe = stand_in(
            dir.path(),
            &format!(
                "touch '{}'\n{}",
                ready.display(),
                until_there(&dir.path().join("answering"))
            ),
        );
        answers(
            dir.path().join("bazhen.sock"),
            dir.path().join("answering"),
            move || {
                appeared(&ready);
                std::thread::sleep(Duration::from_secs(1));
            },
        );
        let (code, out, err, took) = started(&exe, dir.path());
        assert_eq!(
            (code, out, err),
            (
                ExitCode::SUCCESS,
                format!("bazhen is running at {URL}\n"),
                String::new()
            )
        );
        assert!(took >= Duration::from_secs(1), "took {took:?}");
    }

    /// The line a daemon logs as `step` begins, quoted for the shell whatever the name holds.
    fn begins(step: Step) -> String {
        let line = format!("bazhen: starting: {}", step.name());
        format!("printf '%s\\n' '{}' >&2", line.replace('\'', r"'\''"))
    }

    /// What a stand-in that has logged `steps` runs until the test lets it end, once `detach` has
    /// returned: it neither answers nor exits while `detach` waits.
    fn logs_then_lingers(dir: &Path, steps: &[Step]) -> String {
        let logged: Vec<String> = steps.iter().map(|&step| begins(step)).collect();
        format!("{}\n{}", logged.join("\n"), until_there(&dir.join(RELEASE)))
    }

    #[test]
    fn says_a_slow_start_is_still_starting_and_in_which_step_once_then_waits_on_for_it() {
        let dir = crate::testing::TempDir::new("detach-notice");
        let ready = dir.path().join("started");
        let exe = stand_in(
            dir.path(),
            &format!(
                "{}\n{}\ntouch '{}'\n{}",
                begins(Step::Lock),
                begins(Step::Holder),
                ready.display(),
                until_there(&dir.path().join("answering"))
            ),
        );
        let waits = Waits {
            patience: Duration::from_secs(1),
            notice_after: Duration::from_secs(2),
            give_up_after: Duration::from_secs(60),
        };
        // Answered at least 4 s after the stand-in logs its steps, which it does in far less than
        // the 2 s before the notice: the notice comes first and names the stand-in's last step.
        answers(
            dir.path().join("bazhen.sock"),
            dir.path().join("answering"),
            move || {
                appeared(&ready);
                std::thread::sleep(Duration::from_secs(4));
            },
        );
        let (code, out, err, _) = started_waiting(&exe, dir.path(), waits);
        assert_eq!(
            (code, out, err),
            (
                ExitCode::SUCCESS,
                format!("bazhen is running at {URL}\n"),
                "bazhen is still starting after 2s: installing its holder build; it waits up to \
                 60s\n"
                    .to_owned()
            )
        );
    }

    #[test]
    fn says_it_waits_for_the_login_shell_and_then_what_agents_get_where_that_gave_nothing() {
        let dir = crate::testing::TempDir::new("detach-asking");
        let ready = dir.path().join("started");
        let fallback = Fallback {
            why: crate::env::login::Failed::TimedOut,
            inside: Some(bazhen_protocol::daemon::StartedInside::Agent),
        };
        let exe = stand_in(
            dir.path(),
            &format!(
                "{}\nprintf '%s\\n' '{}' >&2\ntouch '{}'\n{}",
                begins(Step::Environment),
                fallback.logged().replace('\'', r"'\''"),
                ready.display(),
                until_there(&dir.path().join("answering"))
            ),
        );
        let waits = Waits {
            patience: Duration::from_secs(1),
            notice_after: Duration::from_secs(30),
            give_up_after: Duration::from_secs(60),
        };
        answers(
            dir.path().join("bazhen.sock"),
            dir.path().join("answering"),
            move || {
                appeared(&ready);
                std::thread::sleep(Duration::from_secs(3));
            },
        );
        let (code, _, err, _) = started_waiting(&exe, dir.path(), waits);
        assert_eq!(
            (code, err),
            (
                ExitCode::SUCCESS,
                "bazhen waits for your login shell, which says what environment a new terminal \
                 has; it gives it 10s\n\
                 warning: your login shell gave no environment: it didn't answer within 10 s, so \
                 agents get the environment of the agent it was started in. Once it answers, \
                 Bazhen has to be restarted. Only the person can do that: ask them.\n"
                    .to_owned()
            )
        );
    }

    #[test]
    fn gives_up_on_a_daemon_still_starting_at_the_bound_saying_in_which_step_and_that_it_runs() {
        let dir = crate::testing::TempDir::new("detach-give-up");
        let exe = stand_in(
            dir.path(),
            &logs_then_lingers(dir.path(), &[Step::Lock, Step::Store]),
        );
        let waits = Waits {
            patience: Duration::from_secs(1),
            notice_after: Duration::from_secs(1),
            give_up_after: Duration::from_secs(3),
        };
        let (code, out, err, took) = started_waiting(&exe, dir.path(), waits);
        // The notice may come before the stand-in has logged a step, on a loaded machine.
        let (notice, gave_up) = err.split_once('\n').unwrap_or_default();
        assert_eq!(
            (
                code,
                out,
                notice.starts_with("bazhen is still starting after 1s: "),
                gave_up
            ),
            (
                ExitCode::FAILURE,
                String::new(),
                true,
                format!(
                    "bazhen did not start within 3s: it was still opening its store, and runs on, \
                     so may yet answer (`bazhen status` says); {} ends:\n\
                     bazhen: starting: taking the start-up lock\n\
                     bazhen: starting: opening its store\n",
                    dir.path().join("daemon.log").display()
                )
                .as_str()
            ),
            "{err}"
        );
        assert!(took >= waits.give_up_after, "took {took:?}");
    }

    #[test]
    fn says_so_of_a_daemon_that_began_no_step_by_the_bound_whatever_an_earlier_start_logged() {
        let dir = crate::testing::TempDir::new("detach-no-step");
        std::fs::write(
            dir.path().join("daemon.log"),
            "bazhen: starting: starting its layers\n",
        )
        .unwrap();
        let exe = stand_in(dir.path(), &logs_then_lingers(dir.path(), &[]));
        let waits = Waits {
            patience: Duration::from_secs(1),
            notice_after: Duration::from_secs(1),
            give_up_after: Duration::from_secs(3),
        };
        let (code, _, err, _) = started_waiting(&exe, dir.path(), waits);
        assert_eq!(code, ExitCode::FAILURE);
        assert!(
            err.starts_with(
                "bazhen is still starting after 1s: it has begun no step yet; it waits up to 3s\n\
                 bazhen did not start within 3s: it had begun no step, and runs on, so may yet \
                 answer (`bazhen status` says); "
            ),
            "{err}"
        );
    }

    #[test]
    fn says_running_when_its_daemon_exits_because_another_start_won_and_answers() {
        let dir = crate::testing::TempDir::new("detach-lost");
        let ready = dir.path().join("started");
        let answering = dir.path().join("answering");
        let exe = stand_in(
            dir.path(),
            &format!(
                "touch '{}'\n{}\necho 'bazhen is already running on bazhen.sock' >&2\nexit 1",
                ready.display(),
                until_there(&answering)
            ),
        );
        answers(dir.path().join("bazhen.sock"), answering, move || {
            appeared(&ready);
        });
        let (code, out, err, _) = started(&exe, dir.path());
        assert_eq!(
            (code, out, err),
            (
                ExitCode::SUCCESS,
                format!("bazhen is running at {URL}\n"),
                String::new()
            )
        );
    }

    #[test]
    fn waits_on_when_its_daemon_exits_because_another_holds_the_lock_and_answers_later() {
        let dir = crate::testing::TempDir::new("detach-held");
        let exited = dir.path().join("exited");
        let exe = stand_in(
            dir.path(),
            &format!(
                "echo \"bazhen won't start: another daemon holds bazhen.sock.lock\" >&2\n\
                 touch '{}'\nexit {HELD_EXIT}",
                exited.display()
            ),
        );
        answers(
            dir.path().join("bazhen.sock"),
            dir.path().join("answering"),
            move || {
                appeared(&exited);
                std::thread::sleep(POLL * 5);
            },
        );
        let (code, out, err, took) = started(&exe, dir.path());
        assert_eq!(
            (code, out, err),
            (
                ExitCode::SUCCESS,
                format!("bazhen is running at {URL}\n"),
                String::new()
            )
        );
        assert!(took >= POLL * 5, "took {took:?}");
    }

    #[test]
    fn the_log_tail_is_its_last_lines_without_trailing_newlines() {
        let log = (1..=25).fold(String::new(), |log, n| log + &format!("line {n}\n"));
        assert_eq!(
            [tail(&log, 20), tail("one\ntwo\n\n", 20), tail("", 20)],
            [
                (6..=25)
                    .map(|n| format!("line {n}"))
                    .collect::<Vec<_>>()
                    .join("\n"),
                "one\ntwo".to_owned(),
                String::new()
            ]
        );
    }
}
