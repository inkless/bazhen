//! Fish's completions generated from man pages, under the fish integration: a generation a close
//! cut short is run again at the next start, one shell at a time, and one that fails waits a day.
//!
//! The man pages are the test's own, one of them a FIFO. Fish's generator reads the pages in
//! order, so it writes the pages before the FIFO and then waits on it until the test writes the
//! page into it: a generator is found mid-run, and one started beside it waits there too.

#![cfg(target_os = "linux")]

use std::fs;
use std::io::Write as _;
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde_json::json;

use crate::support::{Daemon, Kind, RcShell, Res, wait_until, wait_within};

/// The pages the generator writes before it reaches the FIFO.
const BEFORE: [&str; 2] = ["aa", "ab"];
/// The page the FIFO holds once the test writes it.
const BLOCKING: &str = "m";
/// Every page, each as the completions file the generator writes for it.
const EVERY: [&str; 5] = ["aa.fish", "ab.fish", "m.fish", "za.fish", "zb.fish"];

/// A man page the generator makes completions of.
fn page(name: &str) -> String {
    format!(
        ".TH {name} 1\n.SH NAME\n{name} \\- a page of the test's\n.SH OPTIONS\n.TP\n\
         \\fB\\-q\\fR, \\fB\\-\\-quiet\\fR\nSay nothing.\n"
    )
}

/// The man pages a fish's `MANPATH` names, the blocking one a FIFO.
struct ManPages {
    dir: PathBuf,
    fifo: PathBuf,
}

impl ManPages {
    fn lay_out(dir: &Path) -> Res<Self> {
        let section = dir.join("man1");
        fs::create_dir_all(&section)?;
        for name in BEFORE.iter().chain(&["za", "zb"]) {
            fs::write(section.join(format!("{name}.1")), page(name))?;
        }
        let fifo = section.join(format!("{BLOCKING}.1"));
        let made = Command::new("mkfifo").arg(&fifo).status()?;
        if !made.success() {
            return Err(format!("mkfifo {}: {made}", fifo.display()).into());
        }
        Ok(Self {
            dir: dir.to_owned(),
            fifo,
        })
    }

    /// Writes the blocking page to a generator waiting on it, and whether one was.
    fn release(&self) -> Res<bool> {
        match fs::OpenOptions::new()
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(&self.fifo)
        {
            Ok(mut fifo) => {
                fifo.write_all(page(BLOCKING).as_bytes())?;
                Ok(true)
            }
            Err(error) if error.raw_os_error() == Some(libc::ENXIO) => Ok(false),
            Err(error) => Err(error.into()),
        }
    }

    /// The arguments of each live python reading these pages by their name: the generator,
    /// which fish runs with `--manpath`, and not the `sh` fish 4.0 starts it from.
    fn generators(&self) -> Res<Vec<String>> {
        let manpath = format!("MANPATH={}", self.dir.display());
        Ok(processes()?
            .into_iter()
            .filter(|p| {
                p.name.starts_with("python")
                    && p.args.iter().any(|a| a == "--manpath")
                    && p.env.contains(&manpath)
            })
            .map(|p| p.args.join(" "))
            .collect())
    }
}

/// A live process as `/proc` shows it.
struct Process {
    pid: i32,
    parent: i32,
    group: i32,
    session: i32,
    /// The process group in the foreground of its terminal.
    foreground: i32,
    /// `R` running, `S` sleeping, `T` stopped, `Z` exited and not reaped, as `stat` says.
    state: String,
    name: String,
    args: Vec<String>,
    env: Vec<String>,
}

/// Each live process whose stat, name, arguments and environment can be read.
fn processes() -> Res<Vec<Process>> {
    let split = |bytes: Vec<u8>| -> Vec<String> {
        bytes
            .split(|b| *b == 0)
            .filter(|part| !part.is_empty())
            .map(|part| String::from_utf8_lossy(part).into_owned())
            .collect()
    };
    let mut found = Vec::new();
    for entry in fs::read_dir("/proc")? {
        let path = entry?.path();
        let Some(pid) = path
            .file_name()
            .and_then(|name| name.to_str()?.parse().ok())
        else {
            continue;
        };
        let (Ok(stat), Ok(name), Ok(args), Ok(env)) = (
            fs::read_to_string(path.join("stat")),
            fs::read_to_string(path.join("comm")),
            fs::read(path.join("cmdline")),
            fs::read(path.join("environ")),
        ) else {
            continue;
        };
        // The fields after the name, which ends at the stat's last `)`: state, parent, group,
        // session, terminal, its foreground group.
        let Some(fields) = stat.rsplit_once(')').map(|(_, rest)| {
            rest.split_whitespace()
                .take(6)
                .map(str::to_owned)
                .collect::<Vec<_>>()
        }) else {
            continue;
        };
        let number = |at: usize| fields.get(at).and_then(|field| field.parse().ok());
        let (Some(state), Some(parent), Some(group), Some(session), Some(foreground)) = (
            fields.first().cloned(),
            number(1),
            number(2),
            number(3),
            number(5),
        ) else {
            continue;
        };
        found.push(Process {
            pid,
            parent,
            group,
            session,
            foreground,
            state,
            name: name.trim_end().to_owned(),
            args: split(args),
            env: split(env),
        });
    }
    Ok(found)
}

/// The files in `dir`, sorted; none if it is missing.
fn written(dir: &Path) -> Res<Vec<String>> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Ok(Vec::new());
    };
    let mut names = entries
        .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
        .collect::<Res<Vec<_>>>()?;
    names.sort();
    Ok(names)
}

fn before() -> Vec<String> {
    BEFORE.map(|name| format!("{name}.fish")).to_vec()
}

fn every() -> Vec<String> {
    EVERY.map(str::to_owned).to_vec()
}

/// The prompt the test's fish draws, once fish has made its own check for generated completions:
/// fish makes it as the first prompt's event runs, before the prompt is drawn.
const PROMPT: &str = "ready>";

/// The rows of history above a stuck shell's screen worth reporting: more than its start prints.
const STUCK_HISTORY: u32 = 50;

/// Fish on the integration finding no generated completions, its man pages the test's, with
/// `env` over the daemon's.
struct Fish {
    daemon: Daemon,
    shell: RcShell,
    pages: ManPages,
    generated: PathBuf,
    mark: PathBuf,
    terminals: Vec<String>,
}

impl Fish {
    fn start(env: impl FnOnce(&Path) -> Res<Vec<(&'static str, String)>>) -> Res<Self> {
        let mut laid_out = None;
        let (daemon, shell) = Daemon::integrated_on(|dir| {
            let pages = ManPages::lay_out(&dir.join("man"))?;
            let mut vars = env(dir)?;
            vars.push(("MANPATH", pages.dir.display().to_string()));
            let rc = |_: &str, _: &str| {
                format!(
                    "{}\nfunction fish_prompt; echo -n '{PROMPT} '; end",
                    Kind::Fish.rc_line()
                )
            };
            let shell = RcShell::ungenerated_fish(dir, rc, &vars)?;
            laid_out = Some(pages);
            Ok(shell)
        })?;
        let pages = laid_out.ok_or("the shell wasn't laid out")?;
        let (generated, mark) = shell.generated()?;
        Ok(Self {
            daemon,
            shell,
            pages,
            generated,
            mark,
            terminals: Vec::new(),
        })
    }

    fn open(&mut self) -> Res<String> {
        let terminal = self.daemon.open_shell(json!({}))?;
        self.terminals.push(terminal.clone());
        Ok(terminal)
    }

    /// The generators of the test's pages, once every shell opened since the last close shows its
    /// prompt and no generator is still to start or to reach the blocking page: each live run of
    /// the integration's, the processes given its mark, has its generator under it, and any
    /// generator has written the pages before the blocking one.
    fn settled(&self) -> Res<Vec<String>> {
        let mark = self.mark.display().to_string();
        let (mut files, mut generators, mut waiting) = (Vec::new(), Vec::new(), Vec::new());
        wait_until("the shells' generations to settle", || {
            for terminal in &self.terminals {
                if !self.daemon.screen(terminal)?.contains(PROMPT) {
                    waiting = vec![format!("{terminal}'s prompt")];
                    return Ok(false);
                }
            }
            let all = processes()?;
            let parent = |pid: i32| all.iter().find(|p| p.pid == pid).map(|p| p.parent);
            let manpath = format!("MANPATH={}", self.pages.dir.display());
            let gens: Vec<&Process> = all
                .iter()
                .filter(|p| {
                    p.name.starts_with("python")
                        && p.args.iter().any(|a| a == "--manpath")
                        && p.env.contains(&manpath)
                })
                .collect();
            waiting = all
                .iter()
                .filter(|run| run.args.contains(&mark))
                .filter(|run| {
                    !gens
                        .iter()
                        .any(|g| g.parent == run.pid || parent(g.parent) == Some(run.pid))
                })
                .map(|run| run.args.join(" "))
                .collect();
            files = written(&self.generated)?;
            generators = gens.iter().map(|g| g.args.join(" ")).collect();
            Ok(waiting.is_empty() && (generators.is_empty() || files == before()))
        })
        .map_err(|e| {
            format!(
                "{e}; waiting on {waiting:?}, written {files:?}, generators {generators:?}{}",
                self.stuck()
            )
        })?;
        Ok(generators)
    }

    /// For each shell that shows no prompt, what its screen shows, or that the daemon has no such
    /// terminal, and each process of its session: whether the shell is gone, stopped or waiting,
    /// and on what.
    fn stuck(&self) -> String {
        let report: String = self
            .terminals
            .iter()
            .filter_map(|terminal| {
                let screen = match self.daemon.screen_found(terminal, STUCK_HISTORY) {
                    Ok(Some(text)) if text.contains(PROMPT) => return None,
                    Ok(Some(text)) => format!("screen {text:?}"),
                    Ok(None) => "no such terminal (404)".to_owned(),
                    Err(e) => format!("screen unread: {e}"),
                };
                let session = self
                    .session(terminal)
                    .unwrap_or_else(|e| format!("session unread: {e}"));
                Some(format!("\n{terminal} shows no prompt: {screen}; {session}"))
            })
            .collect();
        if report.is_empty() {
            "; every shell shows its prompt now".to_owned()
        } else {
            report
        }
    }

    /// Each process of `terminal`'s session, the one its holder's child leads, with where in the
    /// kernel it sleeps.
    fn session(&self, terminal: &str) -> Res<String> {
        let leader = i32::try_from(self.daemon.terminal_pid(terminal)?)?;
        let members: Vec<String> = processes()?
            .iter()
            .filter(|p| p.session == leader)
            .map(|p| {
                format!(
                    "pid {} group {} {} in {} foreground {}: {}",
                    p.pid,
                    p.group,
                    p.state,
                    fs::read_to_string(format!("/proc/{}/wchan", p.pid)).unwrap_or_default(),
                    p.foreground,
                    p.args.join(" ")
                )
            })
            .collect();
        Ok(format!("session {leader}: {members:?}"))
    }

    /// Writes the blocking page until every page is written, no generator runs and the mark is
    /// gone.
    fn finishes(&self) -> Res<()> {
        let (mut files, mut running) = (Vec::new(), Vec::new());
        wait_until("every page, the blocking one written", || {
            self.pages.release()?;
            files = written(&self.generated)?;
            running = self.pages.generators()?;
            Ok(files == every() && running.is_empty() && !self.mark.exists())
        })
        .map_err(|e| {
            format!(
                "{e}; written {files:?}, generators {running:?}, mark there: {}",
                self.mark.exists()
            )
            .into()
        })
    }
}

fn regenerates_what_a_close_cut_short_at_the_next_start() -> Res<()> {
    let mut fish = Fish::start(|_| Ok(Vec::new()))?;
    let first = fish.open()?;
    assert_eq!(fish.settled()?.len(), 1, "the first fish's generators");
    assert_eq!(written(&fish.generated)?, before());
    let closed = fish
        .daemon
        .close_shell(&first, json!({ "confirmBusy": true }))?;
    assert_eq!(closed.status, 200);
    fish.terminals.clear();
    wait_until("the close to end the generator", || {
        Ok(fish.pages.generators()?.is_empty())
    })?;
    assert_eq!(
        written(&fish.generated)?,
        before(),
        "the close cut the generation short"
    );

    fish.open()?;
    let running = fish.settled()?;
    assert_eq!(
        running.len(),
        1,
        "generators once the next fish started: {running:?}"
    );
    fish.finishes()
}

/// Three shells opened at once, first ever or once a run was cut short (`premade`), run one
/// generator between them, the integration's, which shows its progress, never fish's own.
fn runs_one_generator_for_shells_started_together(premade: bool) -> Res<()> {
    let mut fish = Fish::start(|_| Ok(Vec::new()))?;
    if premade {
        fs::create_dir_all(&fish.generated)?;
        fs::write(&fish.mark, "")?;
    }
    for _ in 0..3 {
        fish.open()?;
    }
    let running = fish.settled()?;
    assert_eq!(running.len(), 1, "generators at once: {running:?}");
    assert!(
        running.iter().all(|args| args.contains("--progress")),
        "a generator but the integration's ran: {running:?}"
    );
    fish.finishes()
}

/// The path of `program` on this process's `PATH`.
fn on_path(program: &str) -> Res<PathBuf> {
    let path = std::env::var_os("PATH").ok_or("no PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(program))
        .find(|candidate| candidate.is_file())
        .ok_or_else(|| format!("no {program} on PATH").into())
}

/// A generation that fails hands generation back to fish: the integration takes away the directory
/// it made and keeps out of it from then on, so fish runs its own, as without the integration.
fn hands_a_failed_generation_back_to_fish() -> Res<()> {
    let mut fish = Fish::start(|dir| {
        // The python fish finds runs the integration's own script, and fails fish's generator,
        // which it starts with `-B`, noting each start's arguments.
        let shim = dir.join("shim");
        fs::create_dir_all(&shim)?;
        let python = shim.join("python3");
        fs::write(
            &python,
            format!(
                "#!/bin/sh\nif [ \"$1\" = -B ]; then echo \"$*\" >>'{}'; exit 3; fi\nexec '{}' \"$@\"\n",
                dir.join("generations").display(),
                on_path("python3")?.display()
            ),
        )?;
        fs::set_permissions(&python, fs::Permissions::from_mode(0o755))?;
        let path = std::env::var("PATH")?;
        Ok(vec![("PATH", format!("{}:{path}", shim.display()))])
    })?;
    let generations = fish.shell.dir().join("generations");
    let started = || -> Vec<String> {
        fs::read_to_string(&generations).map_or_else(
            |_| Vec::new(),
            |text| text.lines().map(str::to_owned).collect(),
        )
    };
    let failed = fish.mark.with_file_name("bazhen-completions-failed");

    let ours = |args: &String| args.contains("--progress");

    fish.open()?;
    fish.settled()?;
    let first = started();
    assert!(
        first.first().is_some_and(ours),
        "the first generation wasn't the integration's: {first:?}"
    );
    assert!(!fish.mark.exists(), "the mark outlived a failed generation");
    assert_eq!(fs::read_to_string(&failed)?, "failed 3\n");

    // Fish runs its own once it finds the directory gone: at the first shell's prompt if the
    // failure came first, else at the next shell's, which starts it before drawing its prompt. A
    // short wait covers the start writing its line.
    fish.open()?;
    fish.settled()?;
    let mut all = Vec::new();
    let waited = wait_within(
        "fish to run its own generation",
        Duration::from_secs(3),
        || {
            all = started();
            Ok(all.iter().any(|args| !ours(args)))
        },
    );
    assert!(
        waited.is_ok(),
        "fish never ran its own generation after the integration's failed: {all:?}"
    );
    assert_eq!(
        all.iter().filter(|args| ours(args)).count(),
        1,
        "the integration ran a generation after one failed: {all:?}"
    );
    assert!(!fish.mark.exists(), "the integration made a mark again");
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_fish_whose_first_generation_a_close_cut_short_generates_every_page_at_its_next_start() {
    bazhen_test_signal::require_sandbox().unwrap();
    regenerates_what_a_close_cut_short_at_the_next_start().unwrap();
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn first_fish_shells_started_together_run_one_generator_the_integration_s() {
    bazhen_test_signal::require_sandbox().unwrap();
    runs_one_generator_for_shells_started_together(false).unwrap();
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn fish_shells_started_together_after_a_cut_generation_run_one_generator_the_integration_s() {
    bazhen_test_signal::require_sandbox().unwrap();
    runs_one_generator_for_shells_started_together(true).unwrap();
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_fish_generation_that_failed_hands_generation_back_to_fish() {
    bazhen_test_signal::require_sandbox().unwrap();
    hands_a_failed_generation_back_to_fish().unwrap();
}
