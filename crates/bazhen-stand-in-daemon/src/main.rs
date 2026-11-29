//! The daemon's side of holder terminals, as a process of its own that a chaos test
//! (`tests/holder/chaos.test.ts`) can kill or stop as the daemon would be. It attaches to each
//! terminal through `HolderRuntime`, as the daemon does, attaches again whenever a stream closes,
//! as the daemon's hub does for a terminal that still runs, and stops following a terminal only
//! once an attach is refused. It prints what each attach saw to stdout, one JSON line per event:
//!
//! - `{"t":<terminal>,"type":"attached","offset":<n>,"vt":<base64>}`
//! - `{"t":<terminal>,"type":"data","bytes":<base64>}`
//! - `{"t":<terminal>,"type":"closed","why":"behind"|"ended"}`
//! - `{"t":<terminal>,"type":"refused","error":<message>}`
//! - `{"t":"","type":"error","error":<message>}`: a failure the runtime reports that no attach
//!   waits on
//!
//! With `--exhaust` it first opens descriptors until it can open no more, tries each attach once,
//! then frees them and follows as above, printing `exhausting`, `exhausted` (with `fds`, how many
//! it took) and `freed` lines, each with an empty `t`.
//!
//! Started by `startStandIn` in `tests/support/holder-spawn.ts` as
//! `bazhen-stand-in-daemon <root> <refs JSON> [--exhaust]`, the refs as `RuntimeRef`s. Exits 0
//! once every terminal's attach is refused, 1 on a failure of its own, 2 on a bad command line.
//! What the runtime logs goes to stderr, so a case that fails shows the runtime's warnings.

mod lines;

use std::fmt::Display;
use std::fs::File;
use std::io::{self, Write as _};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Arc, mpsc};
use std::thread;

use bazhen_runtime_holder::{
    Attached, HolderRef, HolderRoot, HolderRuntime, RuntimeOptions, StreamEnd, StreamEvent,
};
use clap::{Arg, ArgAction, Command, value_parser};
use rustix::io::Errno;
use tokio::task::{JoinError, JoinSet};

use crate::lines::{Event, Line, RefsError, parse_refs, told};

/// What it was started on.
#[derive(Debug)]
struct Args {
    /// The root the terminals' holders bind under.
    root: PathBuf,
    refs: Vec<HolderRef>,
    exhaust: bool,
}

/// Why it stopped before every attach was refused.
#[derive(Debug, thiserror::Error)]
enum Failure {
    #[error("bazhen-stand-in-daemon: {0}")]
    Usage(String),
    #[error("bazhen-stand-in-daemon: {0}")]
    Refs(#[from] RefsError),
    #[error("bazhen-stand-in-daemon can't start its runtime: {0}")]
    Runtime(#[source] io::Error),
    #[error("bazhen-stand-in-daemon can't open /dev/null: {0}")]
    Exhaust(#[source] io::Error),
    #[error("bazhen-stand-in-daemon lost a terminal's task: {0}")]
    Task(#[from] JoinError),
    #[error("bazhen-stand-in-daemon lost its stdout's writer")]
    Writer,
}

fn main() -> ExitCode {
    let args = match args(std::env::args_os()) {
        Ok(args) => args,
        Err(failure) => {
            complain(&failure);
            return ExitCode::from(2);
        }
    };
    log();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => {
            complain(&failure);
            ExitCode::FAILURE
        }
    }
}

fn complain(failure: &dyn Display) {
    // Nothing is left to tell a failure to write the failure to.
    let _ = writeln!(io::stderr().lock(), "{failure}");
}

/// Sends the runtime's `tracing` events to stderr, which a chaos test passes on as its own.
fn log() {
    let subscriber = tracing_subscriber::fmt().with_writer(io::stderr).finish();
    // Fails only when a subscriber is already set, which then keeps logging.
    let _ = tracing::subscriber::set_global_default(subscriber);
}

fn command() -> Command {
    Command::new("bazhen-stand-in-daemon")
        .disable_help_flag(true)
        .disable_version_flag(true)
        .arg(
            Arg::new("root")
                .required(true)
                .value_parser(value_parser!(PathBuf)),
        )
        .arg(Arg::new("refs").required(true))
        .arg(
            Arg::new("exhaust")
                .long("exhaust")
                .action(ArgAction::SetTrue),
        )
}

fn args(argv: impl IntoIterator<Item = std::ffi::OsString>) -> Result<Args, Failure> {
    let matches = command()
        .try_get_matches_from(argv)
        .map_err(|e| Failure::Usage(e.to_string()))?;
    let root = matches
        .get_one::<PathBuf>("root")
        .cloned()
        .ok_or_else(|| Failure::Usage("no holder root given".to_owned()))?;
    let refs = matches
        .get_one::<String>("refs")
        .ok_or_else(|| Failure::Usage("no refs given".to_owned()))?;
    Ok(Args {
        root,
        refs: parse_refs(refs)?,
        exhaust: matches.get_flag("exhaust"),
    })
}

/// Prints lines from a thread of its own, so a slow reader of stdout holds back no task: as
/// Node's stdout did for the TypeScript stand-in, lines wait in memory until it reads them.
#[derive(Debug, Clone)]
struct Out(mpsc::Sender<String>);

impl Out {
    fn start() -> (Self, thread::JoinHandle<()>) {
        let (lines, printed) = mpsc::channel::<String>();
        let writer = thread::spawn(move || {
            let mut stdout = io::stdout().lock();
            for line in printed {
                if writeln!(stdout, "{line}")
                    .and_then(|()| stdout.flush())
                    .is_err()
                {
                    // No one reads it any more: the stand-in ends quietly, as one killed would.
                    std::process::exit(0);
                }
            }
        });
        (Self(lines), writer)
    }

    fn say(&self, t: &str, event: Event) {
        // The writer stops only by ending the process, so there is always one to take the line.
        let _ = self.0.send(Line::new(t, event).render());
    }
}

fn run(args: &Args) -> Result<(), Failure> {
    let (out, writer) = Out::start();
    let tokio = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(Failure::Runtime)?;
    // As given, as the holders were started under it: `of` would move a long one to /tmp.
    let options = RuntimeOptions::new(HolderRoot::at(args.root.clone()));
    let runtime = Arc::new(HolderRuntime::new(options));
    let followed = tokio.block_on(stand_in(&runtime, &args.refs, args.exhaust, &out));
    tokio.block_on(runtime.shutdown());
    drop(out);
    writer.join().map_err(|_| Failure::Writer)?;
    followed
}

async fn stand_in(
    runtime: &Arc<HolderRuntime>,
    refs: &[HolderRef],
    exhaust: bool,
    out: &Out,
) -> Result<(), Failure> {
    if exhaust {
        out.say("", Event::Exhausting);
        let held = exhaust_descriptors().map_err(Failure::Exhaust)?;
        out.say("", Event::Exhausted { fds: held.len() });
        // Each attach fails for want of a descriptor; one that got through would follow on its own.
        each(runtime, refs, out, false).await?;
        drop(held);
        out.say("", Event::Freed);
    }
    each(runtime, refs, out, true).await
}

/// Attaches to each of `refs` at once, once each, or, to `follow` them, again after each close
/// until one is refused; returns once every one is done.
async fn each(
    runtime: &Arc<HolderRuntime>,
    refs: &[HolderRef],
    out: &Out,
    follow: bool,
) -> Result<(), Failure> {
    let mut tasks = JoinSet::new();
    for terminal in refs {
        let (runtime, terminal, out) = (Arc::clone(runtime), terminal.clone(), out.clone());
        tasks.spawn(async move { while attach_once(&runtime, &terminal, &out).await && follow {} });
    }
    while let Some(done) = tasks.join_next().await {
        done?;
    }
    Ok(())
}

/// Attaches to `terminal` and prints what it sees until the stream closes; false if refused.
async fn attach_once(runtime: &HolderRuntime, terminal: &HolderRef, out: &Out) -> bool {
    let t = terminal.terminal_id.as_str();
    let attached = match runtime.attach(terminal, None).await {
        Ok(attached) => attached,
        Err(e) => {
            out.say(t, Event::Refused { error: told(&e) });
            return false;
        }
    };
    out.say(t, Event::attached(attached.offset.get(), attached.vt()));
    let Attached {
        stream, mut events, ..
    } = attached;
    let end = loop {
        match events.recv().await {
            Some(StreamEvent::Data { bytes, .. }) => out.say(t, Event::data(&bytes)),
            Some(StreamEvent::Failed(failure)) => out.say(
                "",
                Event::Error {
                    error: format!(
                        "terminal {t}: {} failed: {}",
                        failure.what,
                        told(&failure.cause)
                    ),
                },
            ),
            Some(StreamEvent::Closed(end)) => break end,
            Some(
                StreamEvent::Respawned { .. } | StreamEvent::Exited(_) | StreamEvent::Resized(_),
            ) => {}
            None => break StreamEnd::Ended,
        }
    };
    drop(stream);
    out.say(t, Event::closed(end));
    true
}

/// Opens descriptors until none is left; what it opened, which closes as it drops.
fn exhaust_descriptors() -> io::Result<Vec<File>> {
    let mut held = Vec::new();
    loop {
        match File::open("/dev/null") {
            Ok(file) => held.push(file),
            Err(e) if Errno::from_io_error(&e) == Some(Errno::MFILE) => return Ok(held),
            Err(e) => return Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TERMINAL: &str = "term_0190a1b2c3d47abc8def0123456789a1";

    fn refs() -> String {
        serde_json::json!([{
            "terminalId": TERMINAL,
            "runtime": "holder",
            "locator": {
                "socket": format!("/r/holders/{TERMINAL}.sock"),
                "holderPid": "41",
                "holderStart": "1700000000",
                "childPid": "42",
                "childStart": "1700000001",
            },
        }])
        .to_string()
    }

    #[test]
    fn takes_a_root_and_refs_and_exhausts_only_when_told() {
        let argv = |rest: &[&str]| {
            let mut argv = vec!["bazhen-stand-in-daemon".to_owned()];
            argv.extend(rest.iter().map(|s| (*s).to_owned()));
            args(argv.into_iter().map(std::ffi::OsString::from))
        };
        let refs = refs();
        let follows = argv(&["/r", &refs]).unwrap();
        let exhausts = argv(&["/r", &refs, "--exhaust"]).unwrap();
        assert_eq!(
            (follows.root, follows.exhaust, follows.refs.len()),
            (PathBuf::from("/r"), false, 1)
        );
        assert!(exhausts.exhaust);
        assert!(matches!(argv(&["/r"]), Err(Failure::Usage(_))));
        assert!(matches!(
            argv(&["/r", &refs, "--exhaus"]),
            Err(Failure::Usage(_))
        ));
        assert!(matches!(argv(&["/r", "[{}]"]), Err(Failure::Refs(_))));
    }
}
