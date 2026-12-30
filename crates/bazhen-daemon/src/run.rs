//! What the binary does with its arguments: serve in the foreground with none; `start` to detach
//! a daemon that serves in a session of its own; `check` to say what is wrong with the config file.

use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::path::Path;
use std::process::{Command, ExitCode, ExitStatus};

use bazhen_client::layout;
use bazhen_client::paths::Inputs;
use bazhen_host_guard::Kept;

use crate::config::check::check;
use crate::config::{InvalidConfig, OriginsFrom, Settings, load_settings};
use crate::detach::{App, Detach, SESSION_ARG, WAITS, detach};
use crate::env::login::{PRINT_ARG, print};
use crate::env::{Env, Here, on_login};
use crate::installed::{INSTEAD_ARG, Installed};
use crate::layer::Layer;
use crate::private_dir::ensure_private_dir;
use crate::serve::{Startup, serve};
use crate::session::{in_own_session, leads_own_session, left_terminal};

const USAGE: &str = "usage: bazhen-daemon [start [--login-env] | check]";
/// Has `start` look for the home by what the login shell says, for the desktop app.
const LOGIN_ENV_ARG: &str = "--login-env";
const NOT_DETACHED: &str = "bazhen-daemon --session serves only as the daemon `bazhen-daemon start` starts, which leads a \
     session of its own";

/// What the arguments ask for.
#[derive(Debug, PartialEq, Eq)]
enum Verb {
    Serve,
    /// Serve as the daemon `start` detached, which leads a session of its own from the fork.
    Detached,
    Start,
    /// The same for the desktop app, whose environment isn't a terminal's.
    StartOnLogin,
    /// Say what is wrong with the config file, and start nothing.
    Check,
    /// Print the environment, for the login shell a daemon asks for it.
    Environment,
}

fn verb(args: &[OsString]) -> Option<Verb> {
    match args {
        [] => Some(Verb::Serve),
        [one] if one == SESSION_ARG => Some(Verb::Detached),
        [one] if one == "start" => Some(Verb::Start),
        [one, by] if one == "start" && by == LOGIN_ENV_ARG => Some(Verb::StartOnLogin),
        [one] if one == "check" => Some(Verb::Check),
        [one] if one == PRINT_ARG => Some(Verb::Environment),
        _ => None,
    }
}

/// The arguments but for [`INSTEAD_ARG`], and whether that ended them.
fn without_instead(args: &[OsString]) -> (&[OsString], bool) {
    match args.split_last() {
        Some((last, others)) if last == INSTEAD_ARG => (others, true),
        _ => (args, false),
    }
}

/// Runs the daemon with `args`, this program's arguments after its name, as the build `version`, and
/// `layers` beside its core. Output that can't be written has no one to tell.
pub fn run(args: &[OsString], version: &str, layers: &'static [Layer]) -> ExitCode {
    crate::log::init();
    // The log is the daemon's stderr, so a panic is told there once.
    bazhen_panic::log_panics(bazhen_panic::Also::Nowhere);
    // Before any thread starts or any big buffer is freed: glibc raises its trim threshold with the
    // first big free, and pinning the mmap threshold after that would leave the trim threshold
    // raised, so the arenas would still keep what they once held.
    #[cfg(target_os = "linux")]
    if !bazhen_malloc::pin_mmap_threshold() {
        tracing::warn!(
            "bazhen: glibc refused the mmap threshold, so the daemon may hold more memory each day it runs"
        );
    }
    let mut err = std::io::stderr();
    let (args, instead) = without_instead(args);
    let Some(verb) = verb(args) else {
        let _ = writeln!(err, "{USAGE}");
        return ExitCode::from(2);
    };
    if verb == Verb::Environment {
        let printed = print(std::env::vars_os(), &mut std::io::stdout());
        return ExitCode::from(u8::from(printed.is_err()));
    }
    let uid = rustix::process::getuid().as_raw();
    if verb == Verb::StartOnLogin {
        return start_on_login(uid, &mut err).unwrap_or_else(|message| {
            let _ = writeln!(err, "{message}");
            ExitCode::FAILURE
        });
    }
    let inputs = Inputs::current(None, uid);
    if verb == Verb::Check {
        return match check(&inputs, &variable) {
            Ok(report) => {
                let _ = write!(std::io::stdout(), "{report}");
                ExitCode::from(u8::from(!report.is_clean()))
            }
            Err(InvalidConfig(message)) => {
                let _ = writeln!(err, "{message}");
                ExitCode::FAILURE
            }
        };
    }
    let settings = match load_settings(&inputs, &variable) {
        Ok(settings) => settings,
        Err(InvalidConfig(message)) => {
            let _ = writeln!(err, "{message}");
            return ExitCode::FAILURE;
        }
    };
    match verb {
        Verb::Start => start(
            &settings,
            uid,
            &std::env::vars_os().collect(),
            None,
            &mut err,
        ),
        _ if !may_serve(&verb, leads_own_session()) => {
            let _ = writeln!(err, "{NOT_DETACHED}");
            ExitCode::FAILURE
        }
        _ => {
            #[cfg(target_os = "linux")]
            if let Some(profile) = bazhen_pid::lax_profile() {
                tracing::info!(
                    "bazhen: runs in the AppArmor profile of what started it: {profile}"
                );
            }
            let mut startup = startup(settings, uid, inputs, version, layers);
            let program = layout::program().ok();
            startup.installed = program.and_then(|program| Installed::of(&program, instead));
            serve(&startup)
        }
    }
}

/// Whether `verb` may serve here: one run detached only as the leader of a session of its own, as
/// `start` makes it, so no signal to the terminal that started it can reach it.
fn may_serve(verb: &Verb, leads_own_session: bool) -> bool {
    *verb != Verb::Detached || leads_own_session
}

/// A variable as Node's `process.env` gives it: bytes that aren't UTF-8 read as U+FFFD, so the
/// config refuses a value that isn't text as it refuses any other it can't take, never reads it as
/// unset.
fn as_node_reads(value: &OsStr) -> String {
    value.to_string_lossy().into_owned()
}

/// The variable `name` of this process's environment.
fn variable(name: &str) -> Option<String> {
    std::env::var_os(name).as_deref().map(as_node_reads)
}

/// What serving needs, from the settings and what they were found from.
fn startup(
    settings: Settings,
    uid: u32,
    inputs: Inputs,
    version: &str,
    layers: &'static [Layer],
) -> Startup {
    let config = settings.config.clone();
    let port = settings.port();
    // One that can't tell where it runs doesn't look for a newer one.
    let program = layout::program().ok();
    let started = crate::started::started(program.as_deref(), variable);
    let this = program.map(|program| bazhen_install::who::this(&program, version));
    Startup {
        paths: settings.paths.clone(),
        settings,
        version: version.to_owned(),
        home: inputs.home.clone(),
        inputs,
        env: variable,
        uid,
        writers: bazhen_fs_trust::Writers::of_user(uid, rustix::process::getgid().as_raw()),
        port,
        external_origins: config.external_origins,
        external_origins_from: config.external_origins_from.map(OriginsFrom::as_str),
        layers,
        this,
        started,
        installed: None,
    }
}

/// `start` with the home and the settings of the daemon's own that a terminal of the person's would
/// give it, as their login shell says.
fn start_on_login(uid: u32, err: &mut dyn Write) -> Result<ExitCode, String> {
    // Before the shell is started: it is ended by its group, which only an unreaped child holds.
    let _: Kept = bazhen_host_guard::keep_exited_children()
        .map_err(|e| format!("bazhen can't keep its exited children: {e}"))?;
    let printer = layout::program().map_err(|e| format!("bazhen can't find itself: {e}"))?;
    if !left_terminal() {
        let mut again = Command::new(&printer);
        return in_own_session(again.args(["start", LOGIN_ENV_ARG]))
            .status()
            .map(exits_as)
            .map_err(|e| format!("bazhen can't run itself away from the terminal: {e}"));
    }
    let found = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("bazhen can't start its runtime: {e}"))?
        .block_on(on_login(std::env::vars_os().collect(), &Here::new(printer)));
    let given = |name: &str| found.env.get(OsStr::new(name));
    let inputs = Inputs::of(None, uid, |name| given(name)?.to_str().map(str::to_owned));
    let settings = load_settings(&inputs, &|name| given(name).map(|v| as_node_reads(v)))
        .map_err(|InvalidConfig(message)| message)?;
    let app = App {
        shell: &found.shell,
        failed: found.failed,
        data_folder: &settings.paths.data,
    };
    Ok(start(&settings, uid, &found.env, Some(app), err))
}

/// As `status` says, or a failure where a signal ended it.
fn exits_as(status: ExitStatus) -> ExitCode {
    let code = status.code().and_then(|code| u8::try_from(code).ok());
    code.map_or(ExitCode::FAILURE, ExitCode::from)
}

fn start(
    settings: &Settings,
    uid: u32,
    env: &Env,
    app: Option<App<'_>>,
    err: &mut dyn Write,
) -> ExitCode {
    let paths = &settings.paths;
    // So the kernel keeps the daemon once it exits, for the wait on it to see why the start failed.
    let ready = bazhen_host_guard::keep_exited_children()
        .map_err(|e| format!("bazhen can't keep its exited children: {e}"))
        .and_then(|_: Kept| {
            std::fs::create_dir_all(&paths.state)
                .map_err(|e| format!("bazhen can't make {}: {e}", paths.state))
        })
        .and_then(|()| ensure_private_dir(Path::new(&paths.run), uid).map_err(|e| e.to_string()));
    let exe = layout::program().map_err(|e| format!("bazhen can't find itself: {e}"));
    let exe = match ready.and(exe) {
        Ok(exe) => exe,
        Err(message) => {
            let _ = writeln!(err, "{message}");
            return ExitCode::FAILURE;
        }
    };
    detach(
        &Detach {
            exe: &exe,
            socket: Path::new(&paths.socket),
            state: Path::new(&paths.state),
            port: settings.port(),
            protocol_id: bazhen_protocol::id::protocol_id(),
            env,
            rules: &settings.config.env_rules,
            waits: WAITS,
            app,
        },
        &mut std::io::stdout(),
        err,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_variable_that_isnt_utf8_as_node_does_never_as_unset() {
        use std::os::unix::ffi::OsStringExt;
        let port = OsString::from_vec(b"79\xff0".to_vec());
        assert_eq!(as_node_reads(&port), "79\u{fffd}0");
    }

    #[test]
    fn serves_detached_only_as_the_leader_of_its_own_session() {
        assert_eq!(
            [
                may_serve(&Verb::Detached, true),
                may_serve(&Verb::Detached, false),
                may_serve(&Verb::Serve, false),
            ],
            [true, false, true]
        );
    }

    #[test]
    fn serves_with_no_argument_starts_with_start_checks_with_check_and_takes_nothing_else() {
        let args = |list: &[&str]| list.iter().map(OsString::from).collect::<Vec<_>>();
        assert_eq!(
            [
                verb(&args(&[])),
                verb(&args(&["start"])),
                verb(&args(&["--session"])),
                verb(&args(&["check"])),
                verb(&args(&["--environment"])),
                verb(&args(&["check", "now"])),
                verb(&args(&["start", "--login-env"])),
                verb(&args(&["--login-env"])),
                verb(&args(&["start", "now"])),
                verb(&args(&["stop"])),
            ],
            [
                Some(Verb::Serve),
                Some(Verb::Start),
                Some(Verb::Detached),
                Some(Verb::Check),
                Some(Verb::Environment),
                None,
                Some(Verb::StartOnLogin),
                None,
                None,
                None
            ]
        );
        let (given, instead) = (args(&["--session", INSTEAD_ARG]), args(&["--session"]));
        assert_eq!(without_instead(&given), (instead.as_slice(), true));
        assert_eq!(without_instead(&instead), (instead.as_slice(), false));
    }
}
