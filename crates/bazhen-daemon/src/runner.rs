//! The terminals the daemon runs, set up before it serves: the environment captured, the holder
//! installed and its old builds pruned, a start refused when the default runtime can't run, and
//! the runtime over the holders, with the budget its new terminals open under.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use bazhen_client::layout::{self, Layout};
use bazhen_host_guard::ptys::PtyReader;
use bazhen_host_guard::scope;
use bazhen_runtime_holder::{HolderRoot, HolderRuntime, RuntimeOptions};

use crate::agent_cli;
use crate::budget::Budget;
use crate::commands::Commands;
use crate::doctor::{self, Settled};
use crate::env::{self, Env};
use crate::harnesses::{self, World};
use crate::holder::{self, Holder, no_holder_refusal, runtime_env};
use crate::hook_link;
use crate::in_force::{InForce, Live};
use crate::kept_program;
use crate::launchers::Launchers;
use crate::serve::{Refused, Startup};
use crate::starting::Step;
use crate::terminals::Terminals;

/// The shell `SHELL` names, as a new terminal tab would run it; a relative or missing one is
/// `/bin/sh`.
pub(crate) fn login_shell(env: &Env) -> String {
    env.get(std::ffi::OsStr::new("SHELL"))
        .and_then(|shell| shell.to_str())
        .filter(|shell| shell.starts_with('/'))
        .unwrap_or("/bin/sh")
        .to_owned()
}

/// What the daemon's shells run on, and what doctor says of it.
#[derive(Debug)]
pub(crate) struct Runner {
    pub(crate) terminals: Arc<dyn Terminals>,
    pub(crate) budget: Arc<Budget>,
    pub(crate) doctor: Settled,
    /// The shell a new terminal tab would run.
    pub(crate) shell: String,
    /// The holder runtime its terminals' views stream from; none for a fake's.
    pub(crate) streams: Option<Arc<HolderRuntime>>,
    /// What hooks are given to run, or none when no hook client is built.
    pub(crate) hook: Option<String>,
    /// Why there is none, where there is none.
    pub(crate) no_hook: Option<hook_link::NoHook>,
    /// The harnesses agents run in, over that hook client, or over where its link would be.
    pub(crate) harnesses: bazhen_harness::Harnesses,
    /// The settings that count at once, those the daemon started with.
    pub(crate) live: Live,
    /// What runs the harnesses' own commands, in the environment captured for agents.
    pub(crate) commands: Arc<Commands>,
    /// The desktop notifier found at start, or none where there is none.
    pub(crate) notifier: Option<bazhen_host_guard::notify::Notifier>,
}

/// Keeps the daemon's own program, `exe`, in `dir`, and has `here` run that copy from then on. It is
/// the largest of Bazhen's programs, and run only as a shell is asked again: no start waits for it. Nor
/// does a stop, which would for a thread of the runtime's: a copy it cuts off is pruned by a later start.
fn keep_own(here: Arc<env::Here>, exe: PathBuf, dir: PathBuf, uid: u32) {
    let copying = std::thread::Builder::new()
        .name("own-copy".to_owned())
        .spawn(move || {
            here.run_kept(kept_program::keep("bazhen-daemon", &exe, &dir, uid).path);
        });
    if let Err(err) = copying {
        tracing::warn!("bazhen: the daemon's own program isn't kept: {err}");
    }
}

/// The holder runtime, with the build installed for its new terminals, or why the daemon can't
/// start with the runtime configured.
pub(crate) async fn holders(startup: &Startup) -> Result<Runner, Refused> {
    let settings = &startup.settings;
    let config = &settings.config;
    let exe = layout::program()
        .map_err(|err| Refused::Said(format!("bazhen can't find itself: {err}")))?;
    let layout = Layout::of(&exe);
    // Taken once: agents get what a new terminal of the person's would have, and shells what that
    // terminal starts its own shell with.
    let source: Vec<_> = std::env::vars_os().collect();
    let here = Arc::new(env::Here::new(exe.clone()));
    let asks: Arc<dyn env::Asks> = Arc::<env::Here>::clone(&here);
    let state = Path::new(&settings.paths.state);
    let uid = startup.uid;
    // Copied while the login shell is asked.
    let (beside, dir) = (layout.clone(), state.join("cli"));
    let cli = tokio::task::spawn_blocking(move || agent_cli::keep(&beside, &dir, uid));
    let captured = env::at_start(&source, &config.env_rules, &*asks).await;
    let cli = cli
        .await
        .map_err(|err| Refused::Said(format!("bazhen: {}", crate::joined::said(&err))))?;
    Step::Holder.begins();
    // Without a holder the start is refused, and whoever ran it reads why.
    let reader = captured.starter.whence.reader();
    let install = holder::install(&layout, state, startup.uid, reader);
    if let Some(refused) = no_holder_refusal(&install) {
        return Err(Refused::Said(format!("bazhen: {refused}")));
    }
    let root = HolderRoot::of(Path::new(&settings.paths.run), startup.uid);
    root.make_private(startup.uid)
        .map_err(|err| Refused::Said(err.to_string()))?;
    let mut options = RuntimeOptions::new(root);
    options.binary = install.installed().map(|i| i.binary.clone());
    options.unavailable = install.reason().map(str::to_owned);
    options.install_dir = Some(state.join("holder"));
    options.env = runtime_env(&captured.env);
    options.shell_env = runtime_env(&captured.shells);
    options.caps = Some(scope::TerminalCaps {
        terminal: config.terminal_caps.terminal.clone(),
        total: config.terminal_caps.total.clone(),
        swap: config.terminal_caps.swap.clone(),
    });
    let runtime = HolderRuntime::new(options);
    let ptys = PtyReader::machine().await;
    let budget = Budget::new(
        config.max_open_terminals,
        Arc::new(ptys),
        Box::new(|message| tracing::warn!("bazhen: {message}")),
    );
    // With none built, a link an earlier start made is left as it is.
    let (hook, no_hook) = hook_link::install(&layout, &state.join("hook"), startup.uid);
    // Found once, at start: one installed later is picked up by a restart.
    let notifier = crate::notifier::found(std::env::consts::OS);
    let holder = Holder::new(runtime, config.history_lines);
    let hook_path = hook
        .as_ref()
        .map(|hook| hook.path.to_string_lossy().into_owned());
    // Served without a client too, so agents an earlier start launched are still described;
    // no launch gives a hook to run until one is built.
    let harnesses = harnesses::served(
        World {
            hook: hook_path.clone().unwrap_or_else(|| {
                hook_link::link_in(&state.join("hook"))
                    .to_string_lossy()
                    .into_owned()
            }),
            user_env: captured.env.clone(),
            home: startup.home.clone(),
            socket: startup.paths.socket.clone(),
            agent_cli: cli.path,
        },
        &config.launchers,
    );
    let launchers = Launchers::new(
        &config.launchers,
        &harnesses,
        &captured.env,
        config.login_shell.is_some(),
        &state.join("launchers"),
        startup.uid,
    );
    let live = Live::new(InForce::of(config, settings.config_file.found, launchers));
    let doctor = Settled::of(doctor::Settings {
        exe: &exe,
        config: settings,
        install,
        capture: &captured,
        asks,
        live: live.clone(),
        hook: hook.as_ref(),
        kept_cli: cli.kept,
        notifies: notifier.is_some(),
        logout: doctor::Logout::of(startup.uid),
    });
    keep_own(here, exe, state.join("daemon"), uid);
    Ok(Runner {
        commands: doctor.current.commands(),
        streams: Some(holder.runtime()),
        terminals: Arc::new(holder),
        budget: Arc::new(budget),
        doctor,
        shell: login_shell(&captured.shells),
        hook: hook_path,
        no_hook,
        harnesses,
        live,
        notifier,
    })
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::testing::TempDir;

    #[test]
    fn a_daemon_that_stops_doesnt_wait_until_its_own_program_is_copied() {
        let home = TempDir::new("own-copy");
        let (exe, dir) = (home.path().join("exe"), home.path().join("daemon"));
        // A copy of it stands still as it opens this, as on a disk that doesn't answer.
        let made = std::process::Command::new("mkfifo").arg(&exe).status();
        assert!(made.unwrap().success());
        let here = Arc::new(env::Here::new(exe.clone()));
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let uid = rustix::process::getuid().as_raw();
        runtime.block_on(async { keep_own(here, exe.clone(), dir.clone(), uid) });
        let started = Instant::now();
        let copying = || std::fs::read_dir(&dir).is_ok_and(|mut copies| copies.next().is_some());
        while !copying() {
            assert!(started.elapsed() < Duration::from_secs(5), "no copy began");
            std::thread::sleep(Duration::from_millis(5));
        }
        let (stopped, stop) = mpsc::channel();
        std::thread::spawn(move || {
            drop(runtime);
            let _ = stopped.send(());
        });
        let stop = stop.recv_timeout(Duration::from_secs(2));
        let still = copying();
        // Lets the copy end, which refuses what isn't a regular file.
        std::fs::OpenOptions::new().write(true).open(&exe).unwrap();
        assert!(stop.is_ok(), "the runtime waited for the copy");
        assert!(
            still,
            "the copy had ended, so nothing was there to wait for"
        );
    }

    #[test]
    fn runs_the_shell_shell_names_and_sh_for_one_that_isnt_a_full_path() {
        let with = |shell: Option<&str>| -> Env {
            shell
                .map(|s| (OsString::from("SHELL"), OsString::from(s)))
                .into_iter()
                .collect()
        };
        assert_eq!(
            [
                login_shell(&with(Some("/usr/bin/fish"))),
                login_shell(&with(Some("zsh"))),
                login_shell(&with(None)),
            ],
            ["/usr/bin/fish", "/bin/sh", "/bin/sh"]
        );
    }
}
