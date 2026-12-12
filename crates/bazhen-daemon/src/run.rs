//! What the binary does with its arguments: serve in the foreground with none; `start` to detach
//! a daemon that serves in a session of its own.

use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::path::Path;
use std::process::ExitCode;

use bazhen_client::paths::Inputs;

use crate::config::{InvalidConfig, OriginsFrom, Settings, load_settings};
use crate::detach::{Detach, SESSION_ARG, detach};
use crate::env::Env;
use crate::private_dir::ensure_private_dir;
use crate::serve::{Startup, serve};
use crate::session::leads_own_session;

// glibc's malloc settings: macOS has no glibc and nothing to pin.
#[cfg(target_os = "linux")]
mod malloc;

const USAGE: &str = "usage: bazhen-daemon [start]";
const NOT_DETACHED: &str = "bazhen-daemon --session serves only as the daemon `bazhen-daemon start` starts, which leads a \
     session of its own";

/// What the arguments ask for.
#[derive(Debug, PartialEq, Eq)]
enum Verb {
    Serve,
    /// Serve as the daemon `start` detached, which leads a session of its own from the fork.
    Detached,
    Start,
}

fn verb(args: &[OsString]) -> Option<Verb> {
    match args {
        [] => Some(Verb::Serve),
        [one] if one == SESSION_ARG => Some(Verb::Detached),
        [one] if one == "start" => Some(Verb::Start),
        _ => None,
    }
}

/// Runs the daemon with `args`, this program's arguments after its name. Output that can't be
/// written has no one to tell.
pub fn run(args: &[OsString]) -> ExitCode {
    crate::log::init();
    // Before any thread starts or any big buffer is freed: glibc raises its trim threshold with the
    // first big free, and pinning the mmap threshold after that would leave the trim threshold
    // raised, so the arenas would still keep what they once held.
    #[cfg(target_os = "linux")]
    if !malloc::pin_mmap_threshold() {
        tracing::warn!(
            "bazhen: glibc refused the mmap threshold, so the daemon may hold more memory each day it runs"
        );
    }
    let mut err = std::io::stderr();
    let Some(verb) = verb(args) else {
        let _ = writeln!(err, "{USAGE}");
        return ExitCode::from(2);
    };
    let uid = rustix::process::getuid().as_raw();
    let lookup = |name: &str| std::env::var_os(name).as_deref().map(as_node_reads);
    let inputs = Inputs::current(None, uid);
    let settings = match load_settings(&inputs, &lookup) {
        Ok(settings) => settings,
        Err(InvalidConfig(message)) => {
            let _ = writeln!(err, "{message}");
            return ExitCode::FAILURE;
        }
    };
    match verb {
        Verb::Start => start(&settings, uid, &mut err),
        _ if !may_serve(&verb, leads_own_session()) => {
            let _ = writeln!(err, "{NOT_DETACHED}");
            ExitCode::FAILURE
        }
        Verb::Detached | Verb::Serve => serve(&startup(settings, uid, inputs.home)),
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

/// What serving needs, from the settings and `BAZHEN_WEB_PORT`, an empty one unset.
fn startup(settings: Settings, uid: u32, home: String) -> Startup {
    let config = settings.config.clone();
    Startup {
        paths: settings.paths.clone(),
        settings,
        home,
        uid,
        port: config.port,
        web_port: std::env::var_os("BAZHEN_WEB_PORT")
            .as_deref()
            .map(as_node_reads)
            .filter(|p| !p.is_empty()),
        external_origins: config.external_origins,
        external_origins_from: config.external_origins_from.map(OriginsFrom::as_str),
        pairing: config.pairing.as_str(),
        pairing_required: config.pairing_required,
    }
}

fn start(settings: &Settings, uid: u32, err: &mut dyn Write) -> ExitCode {
    let paths = &settings.paths;
    // So the kernel keeps the daemon once it exits, for the wait on it to see why the start failed.
    let ready = bazhen_host_guard::keep_exited_children()
        .map_err(|e| format!("bazhen can't keep its exited children: {e}"))
        .and_then(|()| {
            std::fs::create_dir_all(&paths.state)
                .map_err(|e| format!("bazhen can't make {}: {e}", paths.state))
        })
        .and_then(|()| ensure_private_dir(Path::new(&paths.run), uid).map_err(|e| e.to_string()));
    let exe = std::env::current_exe().map_err(|e| format!("bazhen can't find itself: {e}"));
    let exe = match ready.and(exe) {
        Ok(exe) => exe,
        Err(message) => {
            let _ = writeln!(err, "{message}");
            return ExitCode::FAILURE;
        }
    };
    let env: Env = std::env::vars_os().collect();
    detach(
        &Detach {
            exe: &exe,
            socket: Path::new(&paths.socket),
            state: Path::new(&paths.state),
            url: &format!("http://127.0.0.1:{}", settings.config.port),
            protocol_id: bazhen_protocol::id::PROTOCOL_ID,
            env: &env,
            rules: &settings.config.env_rules,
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
    fn serves_with_no_argument_and_starts_with_start_and_nothing_else() {
        let args = |list: &[&str]| list.iter().map(OsString::from).collect::<Vec<_>>();
        assert_eq!(
            [
                verb(&args(&[])),
                verb(&args(&["start"])),
                verb(&args(&["--session"])),
                verb(&args(&["start", "now"])),
                verb(&args(&["stop"])),
            ],
            [
                Some(Verb::Serve),
                Some(Verb::Start),
                Some(Verb::Detached),
                None,
                None
            ]
        );
    }

    // nextest runs each test in a process of its own, so the threshold one pins reaches no other.

    /// Runs `body` on a thread of its own, so its buffers come from a thread's arena, which keeps
    /// its pages mapped when it trims, never from the main heap, which brk can shrink.
    #[cfg(target_os = "linux")]
    fn in_an_arena<T: Send + 'static>(body: impl FnOnce() -> T + Send + 'static) -> T {
        std::thread::spawn(body).join().unwrap()
    }

    /// Whether a line of /proc/self/maps still covers each of `addresses`. `maps` comes allocated,
    /// so reading the file maps nothing new where a freed buffer was.
    #[cfg(target_os = "linux")]
    fn still_mapped(mut maps: String, addresses: &[usize]) -> Vec<bool> {
        use std::io::Read as _;
        std::fs::File::open("/proc/self/maps")
            .unwrap()
            .read_to_string(&mut maps)
            .unwrap();
        let bound = |hex| usize::from_str_radix(hex, 16).unwrap();
        let ranges: Vec<_> = maps
            .lines()
            .map(|line| {
                let range = line.split(' ').next().unwrap();
                let (start, end) = range.split_once('-').unwrap();
                bound(start)..bound(end)
            })
            .collect();
        addresses
            .iter()
            .map(|at| ranges.iter().any(|range| range.contains(at)))
            .collect()
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn hands_a_freed_buffer_back_to_the_kernel_after_a_bigger_one_was_freed() {
        assert!(malloc::pin_mmap_threshold());
        let maps = String::with_capacity(1 << 20);
        let kept = in_an_arena(move || {
            // Unpinned, freeing a mapped 4 MiB block raises glibc's threshold past it for good.
            drop(std::hint::black_box(vec![1_u8; 4 << 20]));
            let buffer = std::hint::black_box(vec![1_u8; 256 << 10]);
            let at = buffer.as_ptr() as usize;
            drop(buffer);
            still_mapped(maps, &[at])
        });
        assert_eq!(
            kept,
            [false],
            "the freed 256 KiB buffer's pages are still mapped"
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn keeps_buffers_under_the_threshold_in_the_arena() {
        assert!(malloc::pin_mmap_threshold());
        let maps = String::with_capacity(1 << 20);
        let kept = in_an_arena(move || {
            let buffers: Vec<_> = (0..8)
                .map(|_| std::hint::black_box(vec![1_u8; 64 << 10]))
                .collect();
            let at: Vec<_> = buffers
                .iter()
                .map(|buffer| buffer.as_ptr() as usize)
                .collect();
            drop(buffers);
            still_mapped(maps, &at)
        });
        assert_eq!(kept, [true; 8], "a 64 KiB buffer had a mapping of its own");
    }
}
