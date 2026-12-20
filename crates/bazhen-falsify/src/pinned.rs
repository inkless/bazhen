//! The capped every step of a run starts its command under. On Linux it is resolved once, on the
//! first step, through `scripts/xtask.sh capped --emit-self`. The rail builds and checks it as
//! every rail run does, then runs it, and falsify copies the binary that process runs into a
//! sealed memfd, which no process can change, and runs that copy through its descriptor for every
//! step after. So no step after the first reads `target/xtask`, which a test or mutant the run
//! starts can write: a copy and trusted copy written there with the same bytes pass the rail's
//! own check, and would run as capped. macOS has no `/proc` and no memfd, so nothing there can run
//! exactly the bytes it pinned: each step goes through the rail, as it always has.

use std::path::Path;
use std::process::Command;
#[cfg(target_os = "linux")]
use std::{
    fs::File,
    io,
    os::fd::{AsFd, AsRawFd as _},
    os::unix::fs::FileExt as _,
    os::unix::process::CommandExt as _,
    path::PathBuf,
    process::{Child, ExitStatus, Stdio},
    sync::OnceLock,
    time::{Duration, Instant},
};

use bazhen_rails::{Env, LINK_VAR, ROOT_VAR};
#[cfg(target_os = "linux")]
use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    fs::{MemfdFlags, SealFlags},
    process::{Pid, PidfdFlags, pidfd_open},
};

use crate::rust_half::Unjudged;

/// The rail, under the root falsify was built from.
const RAIL: &str = "scripts/xtask.sh";

/// The environment every command falsify starts sees, as `scripts/xtask.sh` leaves a rail's: the
/// root it names, and no `CARGO_MANIFEST_DIR`. Without the link the rail named for falsify, which
/// falsify removed as it started: a capped run from the pin has no link of its own to remove.
#[must_use]
pub fn rail_env(mut env: Env, root: &Path) -> Env {
    env.remove(std::ffi::OsStr::new(LINK_VAR));
    env.remove(std::ffi::OsStr::new("CARGO_MANIFEST_DIR"));
    env.insert(ROOT_VAR.into(), root.as_os_str().to_owned());
    env
}

/// The capped a step starts its command under, built from `rail_root`, to which it adds its own
/// arguments.
///
/// # Errors
///
/// When the capped can't be resolved and pinned, or the pin is no longer what it was: every step
/// of the run is then refused, and none runs uncapped or under a capped it didn't pin. When a
/// signal stopped the run while it pinned, every step says so.
pub(crate) fn capped(rail_root: &Path, env: &Env) -> Result<Command, Unjudged> {
    #[cfg(target_os = "linux")]
    {
        static PIN: OnceLock<Result<Pin, Unpinned>> = OnceLock::new();
        capped_with(&PIN, rail_root, env)
    }
    #[cfg(target_os = "macos")]
    {
        let _ = env;
        crate::rust_half::unless_stopped()?;
        Ok(through_rail(rail_root))
    }
}

/// capped as the rail builds, checks and runs it, on each call.
fn through_rail(rail_root: &Path) -> Command {
    let mut command = Command::new(rail_root.join(RAIL));
    command.arg("capped");
    command
}

#[cfg(target_os = "linux")]
fn capped_with(
    pin: &OnceLock<Result<Pin, Unpinned>>,
    rail_root: &Path,
    env: &Env,
) -> Result<Command, Unjudged> {
    crate::rust_half::unless_stopped()?;
    let pin = pin
        .get_or_init(|| {
            let pinned = Pin::resolve(rail_root, env);
            if let Ok(pin) = &pinned {
                crate::rust_half::say(&format!(
                    "falsify: runs capped as pinned, sha256 {}",
                    pin.digest
                ));
            }
            pinned
        })
        .as_ref()
        .map_err(|why| Unjudged::from(why.clone()))?;
    if pin.rail_root != rail_root {
        return Err(Unjudged::Refused(format!(
            "falsify: pinned the capped {} builds, and was asked for {}'s",
            pin.rail_root.display(),
            rail_root.display()
        )));
    }
    pin.command()
}

/// Why no capped was pinned, kept for every step of the run.
#[cfg(target_os = "linux")]
#[derive(Debug, Clone, PartialEq, Eq)]
enum Unpinned {
    /// For the reason it says.
    Refused(String),
    /// A SIGINT, SIGTERM or SIGHUP, whose number it holds, stopped the run while it pinned.
    Stopped(i32),
}

#[cfg(target_os = "linux")]
impl From<String> for Unpinned {
    fn from(why: String) -> Self {
        Self::Refused(why)
    }
}

#[cfg(target_os = "linux")]
impl From<Unpinned> for Unjudged {
    fn from(why: Unpinned) -> Self {
        match why {
            Unpinned::Refused(why) => Self::Refused(why),
            Unpinned::Stopped(signal) => Self::Stopped(signal),
        }
    }
}

/// How long the rail has to build, check and start capped before it hands it over.
#[cfg(target_os = "linux")]
const HAND_OVER: Duration = Duration::from_secs(600);

/// How long the rail's capped has to end once its stdin hangs up.
#[cfg(target_os = "linux")]
const END: Duration = Duration::from_secs(30);

/// The seals that keep a pinned capped's bytes as they were.
#[cfg(target_os = "linux")]
const SEALS: SealFlags = SealFlags::WRITE
    .union(SealFlags::GROW)
    .union(SealFlags::SHRINK)
    .union(SealFlags::SEAL);

/// The capped the rail resolved, in a memfd sealed against any change.
#[cfg(target_os = "linux")]
struct Pin {
    rail_root: PathBuf,
    /// Held for the life of the process, so its descriptor's path stays its.
    memfd: File,
    /// Those it had once sealed: all of `SEALS`, and any the kernel added.
    seals: SealFlags,
    digest: String,
}

#[cfg(target_os = "linux")]
impl Pin {
    /// Has the rail resolve capped, copies the binary its process runs, seals and checks the copy,
    /// then lets that process end.
    fn resolve(rail_root: &Path, env: &Env) -> Result<Self, Unpinned> {
        let mut child = through_rail(rail_root)
            .arg(bazhen_rails::EMIT_SELF_FLAG)
            .env_clear()
            .envs(env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| format!("falsify: couldn't start {RAIL} capped: {e}"))?;
        let pinned = Self::pin_from(&mut child, rail_root, env);
        // Its stdin hanging up ends it, whatever came of the pin.
        drop(child.stdin.take());
        let ended = ended(&mut child, Instant::now() + END);
        let pin = pinned?;
        let ended = ended?;
        if !ended.success() {
            return Err(Unpinned::Refused(format!(
                "falsify: {RAIL} capped {} ended {ended} once it was pinned",
                bazhen_rails::EMIT_SELF_FLAG
            )));
        }
        Ok(pin)
    }

    /// Pins the binary `child` runs. What the copy is checked against is that binary as long as
    /// three things hold, and they do until the copy is checked: `child` is unreaped, so its pid
    /// is still its own; it runs the file, which no one can open for writing while it does
    /// (ETXTBSY); and the copy is compared with the file byte for byte after it is sealed.
    fn pin_from(child: &mut Child, rail_root: &Path, env: &Env) -> Result<Self, Unpinned> {
        let refused = |what: &str, e: &dyn std::fmt::Display| format!("falsify: {what}: {e}");
        let out = child
            .stdout
            .take()
            .ok_or_else(|| "falsify: the rail's stdout wasn't piped".to_owned())?;
        hung_up(&out, Instant::now() + HAND_OVER)?;
        if let Some(status) = child
            .try_wait()
            .map_err(|e| refused("couldn't ask whether the rail had ended", &e))?
        {
            return Err(Unpinned::Refused(format!(
                "falsify: {RAIL} capped ended {status} before it handed capped over"
            )));
        }
        let source = File::open(format!("/proc/{}/exe", child.id()))
            .map_err(|e| refused("couldn't open the rail's capped", &e))?;
        let memfd = memfd().map_err(|e| refused("couldn't make a memfd to pin capped in", &e))?;
        copy(&source, &memfd).map_err(|e| refused("couldn't copy capped", &e))?;
        let seals = seal(&memfd).map_err(|e| refused("couldn't seal the copy of capped", &e))?;
        let digest = digest_of(&source, &memfd)
            .map_err(|e| refused("couldn't read capped", &e))?
            .map_err(|why| format!("falsify: the copy of capped {why}"))?;
        if child
            .try_wait()
            .map_err(|e| refused("couldn't ask whether the rail had ended", &e))?
            .is_some()
        {
            return Err(Unpinned::Refused(
                "falsify: the rail's capped ended while it was pinned".to_owned(),
            ));
        }
        let pin = Self {
            rail_root: rail_root.to_owned(),
            memfd,
            seals,
            digest,
        };
        pin.runs(env)?;
        Ok(pin)
    }

    /// The command that runs the pinned capped, once its seals are still those it had once sealed:
    /// then nothing has changed its bytes since they were checked.
    fn command(&self) -> Result<Command, Unjudged> {
        let seals = rustix::fs::fcntl_get_seals(&self.memfd).map_err(io::Error::from)?;
        if seals != self.seals {
            return Err(Unjudged::Refused(format!(
                "falsify: the capped it pinned is sealed {seals:?}, not {:?}",
                self.seals
            )));
        }
        let mut command = Command::new(format!("/proc/self/fd/{}", self.memfd.as_raw_fd()));
        command.arg0("bazhen-capped");
        Ok(command)
    }

    /// Starts the pinned capped once, in `env`, asking it only whether a run encloses it, so a
    /// kernel that won't run a memfd says so before any step.
    fn runs(&self, env: &Env) -> Result<(), String> {
        let mut command = self.command().map_err(|e| e.to_string())?;
        let started = command
            .arg(ENCLOSED_FLAG)
            .env_clear()
            .envs(env)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        started.map(drop).map_err(|e| {
            format!(
                "falsify: couldn't run the capped it pinned in a memfd: {e}. The sysctl \
                 vm.memfd_noexec, set for this PID namespace, may forbid it."
            )
        })
    }
}

/// capped's flag that asks only whether a run encloses the caller.
#[cfg(target_os = "linux")]
const ENCLOSED_FLAG: &str = "--enclosed";

/// What `fd` has to tell once it has anything, by `deadline`, reading nothing from it.
#[cfg(target_os = "linux")]
fn woken(fd: &impl AsFd, deadline: Instant, what: &str) -> Result<PollFlags, Unpinned> {
    let mut fds = [PollFd::new(fd, PollFlags::IN)];
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(Unpinned::Refused(format!(
                "falsify: {RAIL} capped didn't {what} in time"
            )));
        }
        let timeout =
            Timespec::try_from(left).map_err(|e| Unpinned::Refused(format!("falsify: {e}")))?;
        match poll(&mut fds, Some(&timeout)) {
            Ok(0) => {}
            Ok(_) => return Ok(fds[0].revents()),
            Err(rustix::io::Errno::INTR) => match crate::rust_half::unless_stopped() {
                Ok(()) => {}
                Err(Unjudged::Stopped(signal)) => return Err(Unpinned::Stopped(signal)),
                Err(e) => return Err(Unpinned::Refused(e.to_string())),
            },
            Err(e) => {
                return Err(Unpinned::Refused(format!(
                    "falsify: couldn't wait for {RAIL} capped to {what}: {e}"
                )));
            }
        }
    }
}

/// Waits, by `deadline`, for every writer of `out` to let go of it, and refuses it once any wrote
/// to it: a rail handing capped over writes nothing there.
#[cfg(target_os = "linux")]
fn hung_up(out: &impl AsFd, deadline: Instant) -> Result<(), Unpinned> {
    let woke = woken(out, deadline, "hand capped over")?;
    if woke.contains(PollFlags::IN) {
        Err(Unpinned::Refused(format!(
            "falsify: {RAIL} capped wrote to its stdout, which a rail handing capped over never does"
        )))
    } else if woke.contains(PollFlags::HUP) {
        Ok(())
    } else {
        Err(Unpinned::Refused(format!(
            "falsify: {RAIL} capped's stdout woke with {woke:?}, not hung up"
        )))
    }
}

/// How `child` ended, by `deadline`.
#[cfg(target_os = "linux")]
fn ended(child: &mut Child, deadline: Instant) -> Result<ExitStatus, Unpinned> {
    let refused = |e: &dyn std::fmt::Display| {
        Unpinned::Refused(format!("falsify: couldn't wait for {RAIL} capped: {e}"))
    };
    let pidfd = pidfd_open(Pid::from_child(child), PidfdFlags::empty()).map_err(|e| refused(&e))?;
    woken(&pidfd, deadline, "end")?;
    child.wait().map_err(|e| refused(&e))
}

/// Has the kernel copy all of `source` into `memfd`, without its bytes passing through falsify.
#[cfg(target_os = "linux")]
fn copy(source: &File, memfd: &File) -> io::Result<()> {
    let len = source.metadata()?.len();
    let mut offset = 0;
    while offset < len {
        let left = usize::try_from(len - offset).map_err(io::Error::other)?;
        if rustix::fs::sendfile(memfd, source, Some(&mut offset), left)? == 0 {
            return Err(io::Error::other("it ended before its length"));
        }
    }
    Ok(())
}

/// A memfd to pin capped in: closed on exec, sealable, and executable where the kernel asks for
/// that to be said (6.3 on); an older kernel refuses the flag and needs none.
#[cfg(target_os = "linux")]
fn memfd() -> io::Result<File> {
    let flags = MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING;
    let made = match rustix::fs::memfd_create("bazhen-capped", flags | MemfdFlags::EXEC) {
        Err(rustix::io::Errno::INVAL) => rustix::fs::memfd_create("bazhen-capped", flags),
        made => made,
    };
    Ok(File::from(made?))
}

/// Seals `memfd` against any change, its exec bit too where the kernel has that seal, and returns
/// the seals it then has, which must hold those: a kernel may add more, as 7.1 adds
/// `FUTURE_WRITE` to `WRITE`, and a seal only ever forbids.
#[cfg(target_os = "linux")]
fn seal(memfd: &File) -> io::Result<SealFlags> {
    let wanted = match rustix::fs::fcntl_add_seals(memfd, SEALS | SealFlags::EXEC) {
        Ok(()) => SEALS | SealFlags::EXEC,
        Err(rustix::io::Errno::INVAL) => {
            rustix::fs::fcntl_add_seals(memfd, SEALS)?;
            SEALS
        }
        Err(e) => return Err(e.into()),
    };
    let seals = rustix::fs::fcntl_get_seals(memfd)?;
    if seals.contains(wanted) {
        Ok(seals)
    } else {
        Err(io::Error::other(format!(
            "it is sealed {seals:?}, without all of {wanted:?}"
        )))
    }
}

/// What every executable this pins starts with.
#[cfg(target_os = "linux")]
const ELF_MAGIC: &[u8] = b"\x7fELF";

/// The sha256 of `pinned`, once it holds byte for byte what `source` holds and is an executable;
/// or else what it is instead.
///
/// # Errors
///
/// When either can't be read.
#[cfg(target_os = "linux")]
fn digest_of(source: &File, pinned: &File) -> io::Result<Result<String, String>> {
    let whole = |file: &File| -> io::Result<Vec<u8>> {
        let len = usize::try_from(file.metadata()?.len()).map_err(io::Error::other)?;
        let mut bytes = vec![0; len];
        file.read_exact_at(&mut bytes, 0)?;
        Ok(bytes)
    };
    let (from, copied) = (whole(source)?, whole(pinned)?);
    Ok(if from != copied {
        Err("differs from the capped the rail ran".to_owned())
    } else if !copied.starts_with(ELF_MAGIC) {
        Err("is no executable".to_owned())
    } else {
        Ok(crate::ledger::sha256_hex(&copied))
    })
}

#[cfg(test)]
#[cfg(target_os = "linux")]
mod tests {
    use std::ffi::OsString;
    use std::fs;
    use std::io::Write as _;
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;

    /// A rail in a scratch folder of its own, never the repository's: its `scripts/xtask.sh` logs
    /// each call, then runs the file it serves, an ELF, as capped. Asked to hand capped over, the
    /// served file (a copy of the system's sh) lets go of its stdout and waits for its stdin, as
    /// capped does; asked anything else, it runs what the step asks.
    struct Rail {
        root: PathBuf,
    }

    impl Rail {
        fn new(name: &str) -> Self {
            Self::handing_over(name, "exec >/dev/null; cat >/dev/null")
        }

        /// A rail whose capped, asked to hand itself over, runs `handover` in the served sh.
        fn handing_over(name: &str, handover: &str) -> Self {
            let root =
                std::env::temp_dir().join(format!("bz-pinned-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(root.join("scripts")).unwrap();
            fs::copy(fs::canonicalize("/bin/sh").unwrap(), root.join("served")).unwrap();
            let script = format!(
                "#!/bin/sh\necho \"$*\" >>'{log}'\nserved='{served}'\nshift\n\
                 if [ \"$*\" = {emit} ]; then\n  exec \"$served\" -c '{handover}'\nfi\n\
                 exec \"$served\" \"$@\"\n",
                log = root.join("calls").display(),
                served = root.join("served").display(),
                emit = bazhen_rails::EMIT_SELF_FLAG,
            );
            Self::executable(&root.join(RAIL), &script);
            Self { root }
        }

        fn executable(path: &Path, text: &str) {
            let mut file = File::create(path).unwrap();
            file.write_all(text.as_bytes()).unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        }

        /// Has the rail serve, from now on, a capped that only says it was forged.
        fn forge(&self) {
            let served = self.root.join("served");
            fs::remove_file(&served).unwrap();
            Self::executable(&served, "#!/bin/sh\necho FORGED\n");
        }

        fn calls(&self) -> Vec<String> {
            fs::read_to_string(self.root.join("calls"))
                .unwrap_or_default()
                .lines()
                .map(str::to_owned)
                .collect()
        }
    }

    impl Drop for Rail {
        fn drop(&mut self) {
            // A scratch folder left behind is only clutter in /tmp.
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn env() -> Env {
        std::env::vars_os().collect()
    }

    /// What a step's command printed, run under `capped` with sh's `-c`.
    fn step(capped: Result<Command, Unjudged>, n: u32) -> String {
        let out = capped
            .unwrap()
            .args(["-c", "echo step \"$0\"", &n.to_string()])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    #[test]
    fn runs_every_step_under_the_capped_the_rail_ran_first_however_the_rail_changes_after() {
        let rail = Rail::new("forged");
        let pin = OnceLock::new();
        let first = step(capped_with(&pin, &rail.root, &env()), 1);
        rail.forge();
        let later: Vec<String> = (2..=3)
            .map(|n| step(capped_with(&pin, &rail.root, &env()), n))
            .collect();
        let said = [first, later.concat()].concat();
        assert!(!said.contains("FORGED"), "{said}");
        assert_eq!(said, "step 1\nstep 2\nstep 3\n");
        assert_eq!(
            rail.calls(),
            [format!("capped {}", bazhen_rails::EMIT_SELF_FLAG)]
        );
    }

    #[test]
    fn refuses_every_step_once_the_rail_fails_and_never_asks_it_again() {
        let rail = Rail::new("fails");
        Rail::executable(
            &rail.root.join(RAIL),
            &format!(
                "#!/bin/sh\necho \"$*\" >>'{}'\nexit 1\n",
                rail.root.join("calls").display()
            ),
        );
        let pin = OnceLock::new();
        let refused: Vec<bool> = (0..2)
            .map(|_| {
                matches!(
                    capped_with(&pin, &rail.root, &env()),
                    Err(Unjudged::Refused(_))
                )
            })
            .collect();
        assert_eq!(refused, [true, true]);
        assert_eq!(rail.calls().len(), 1);
    }

    #[test]
    fn refuses_a_rail_that_writes_to_its_stdout_before_it_hangs_up() {
        let rail = Rail::handing_over("chatty", "echo ready; exec >/dev/null; cat >/dev/null");
        let refused = Pin::resolve(&rail.root, &env()).err();
        assert!(
            matches!(&refused, Some(Unpinned::Refused(why)) if why.contains("wrote to its stdout")),
            "{refused:?}"
        );
    }

    #[test]
    fn names_its_pinned_descriptor_and_keeps_every_write_out_of_it() {
        let rail = Rail::new("sealed");
        let pin = Pin::resolve(&rail.root, &env()).unwrap();
        let command = pin.command().unwrap();
        let path = PathBuf::from(command.get_program());
        let written = fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .and_then(|mut f| f.write_all(b"forged"));
        assert_eq!(
            path,
            PathBuf::from(format!("/proc/self/fd/{}", pin.memfd.as_raw_fd()))
        );
        assert!(written.is_err(), "a write reached the pinned capped");
    }

    #[test]
    fn refuses_a_step_under_a_pin_no_longer_sealed() {
        let rail = Rail::new("unsealed");
        let mut pin = Pin::resolve(&rail.root, &env()).unwrap();
        pin.memfd = memfd().unwrap();
        assert!(matches!(pin.command(), Err(Unjudged::Refused(_))));
    }

    #[test]
    fn pins_only_an_executable_whose_bytes_are_the_source_s() {
        let elf = File::open("/bin/sh").unwrap();
        let copy = |bytes: &[u8]| {
            let file = memfd().unwrap();
            (&file).write_all(bytes).unwrap();
            file
        };
        let sh = fs::read("/bin/sh").unwrap();
        let mut other = sh.clone();
        let last = other.len() - 1;
        other[last] ^= 1;
        let text = File::open(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml")).unwrap();
        let text_bytes =
            fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml")).unwrap();
        let got = [
            digest_of(&elf, &copy(&sh)).unwrap(),
            digest_of(&elf, &copy(&other)).unwrap(),
            digest_of(&text, &copy(&text_bytes)).unwrap(),
        ];
        assert_eq!(
            got,
            [
                Ok(crate::ledger::sha256_hex(&sh)),
                Err("differs from the capped the rail ran".to_owned()),
                Err("is no executable".to_owned()),
            ]
        );
    }

    #[test]
    fn leaves_commands_the_rail_s_root_and_neither_its_own_link_nor_a_manifest_dir() {
        let env: Env = [
            (
                LINK_VAR,
                "/r/target/xtask/runs/bazhen-falsify.x/bazhen-falsify",
            ),
            ("CARGO_MANIFEST_DIR", "/r/crates/bazhen-falsify"),
            (ROOT_VAR, "/elsewhere"),
            ("PATH", "/bin"),
        ]
        .into_iter()
        .map(|(k, v)| (OsString::from(k), OsString::from(v)))
        .collect();
        let got: Vec<(String, String)> = rail_env(env, Path::new("/r"))
            .into_iter()
            .map(|(k, v)| {
                (
                    k.to_string_lossy().into_owned(),
                    v.to_string_lossy().into_owned(),
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                (ROOT_VAR.to_owned(), "/r".to_owned()),
                ("PATH".to_owned(), "/bin".to_owned()),
            ]
        );
    }
}
