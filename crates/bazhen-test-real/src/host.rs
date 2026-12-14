//! This machine, as a run sees it.

use std::fmt::Write as _;
use std::fs;
use std::io::Write as _;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use bazhen_rails::{Env, sandboxed};
use rustix::process::Pid;
use sha2::{Digest as _, Sha256};
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};

use bazhen_cgroup::cgroup_of;
use bazhen_host_guard::scope::mem_total;

use crate::budget::read_memory_max;
use crate::context::{self, Git, build_context, pins, read_in};
use crate::docker::{docker_env, start};
use crate::gallery::replace_snapshots;
use crate::run::QUIET_TIMEOUT;
use crate::sweep::owner_of;
use crate::{Call, Host, Prepared};

/// How long a run waits before it looks again at what it waits on.
const TICK: Duration = Duration::from_millis(50);
/// Where the cgroup tree is mounted.
const CGROUP_ROOT: &str = "/sys/fs/cgroup";

/// Whether a SIGINT, SIGTERM or SIGHUP arrived since the run last looked. Each is set by a handler
/// that does nothing else, and cleared when read, so a later one counts as a second.
static INT: AtomicBool = AtomicBool::new(false);
static TERM: AtomicBool = AtomicBool::new(false);
static HUP: AtomicBool = AtomicBool::new(false);

/// This machine, with the run's environment and the repository it runs in.
#[derive(Debug)]
pub struct Machine {
    pid: u32,
    id: String,
    pid_space: Result<String, String>,
    env: Env,
    git: Git,
    /// The repository the run builds from.
    top: PathBuf,
    origin: Instant,
}

/// This machine's id, the one systemd gives it, which no copy of an image shares. It is never
/// shown as it is: systemd asks that it not be, so what names it is [`MACHINE_KEY`]'s hash of it.
const MACHINE_ID: &str = "/etc/machine-id";
/// What the machine id is hashed with, so the hash names this machine to test-real alone, as
/// systemd's app-specific ids do.
const MACHINE_KEY: &str = "bazhen-test-real";
/// This boot's id, which names the machine where it has no machine id, as many images' don't: with
/// a pid namespace's inode, it still names a live namespace exactly.
const BOOT_ID: &str = "/proc/sys/kernel/random/boot_id";
/// What the boot id is hashed with, other than [`MACHINE_KEY`], so the two never name alike.
const BOOT_KEY: &str = "bazhen-test-real-boot";
/// This process's pid namespace, whose inode names it. Only Linux has it, so on any other OS but
/// macOS no pid space is named.
const PID_NAMESPACE: &str = "/proc/self/ns/pid";
/// What prints a Mac's hardware UUID, as its platform expert's [`PLATFORM_UUID`], called by its
/// own path so that nothing on `PATH` stands in for it.
const IOREG: &str = "/usr/sbin/ioreg";
const IOREG_ARGS: [&str; 5] = ["-r", "-d", "1", "-c", "IOPlatformExpertDevice"];
/// The key `ioreg` prints a Mac's hardware UUID under.
const PLATFORM_UUID: &str = "\"IOPlatformUUID\"";
/// What stands in for the pid namespace on macOS, which has none: every process there sees the
/// one pid space of the machine. It is no number, so no Linux namespace's inode names alike.
const ONE_PID_SPACE: &str = "machine";

/// The pid space this process sees pids in: on macOS `<machine>:machine`, the machine named by
/// [`platform_machine`]; elsewhere `<machine>:<pid namespace inode>`, the machine named by
/// [`machine_name`]. An OS other than Linux and macOS has no `/proc/self/ns/pid`, so there it errs
/// and the sweep stays blind: the gates build only those two, so no cfg of its own may name it.
///
/// # Errors
///
/// When the machine or its pid space can't be named, with why.
pub fn pid_space() -> Result<String, String> {
    if cfg!(target_os = "macos") {
        machine_pid_space()
    } else {
        namespace_pid_space()
    }
}

/// The pid namespace this process sees pids in, as `<machine>:<namespace inode>`.
fn namespace_pid_space() -> Result<String, String> {
    let read = |path: &str| fs::read_to_string(path).ok();
    let machine = machine_name(read(MACHINE_ID).as_deref(), read(BOOT_ID).as_deref())?;
    let namespace =
        fs::metadata(PID_NAMESPACE).map_err(|error| format!("{PID_NAMESPACE}: {error}"))?;
    Ok(format!("{machine}:{}", namespace.ino()))
}

/// The one pid space of this Mac, as `<machine>:machine`, from what `ioreg` prints of it, read
/// whole within [`QUIET_TIMEOUT`].
fn machine_pid_space() -> Result<String, String> {
    let mut ioreg = Command::new(IOREG);
    ioreg.args(IOREG_ARGS).stdin(Stdio::null());
    let output = output_within(ioreg, QUIET_TIMEOUT)?;
    if !output.status.success() {
        return Err(format!("{IOREG}: {}", output.status));
    }
    let text =
        String::from_utf8(output.stdout).map_err(|error| format!("{IOREG}'s output: {error}"))?;
    Ok(format!("{}:{ONE_PID_SPACE}", platform_machine(&text)?))
}

/// What `command` printed and how it ended, or why it didn't within `limit`. One still running then
/// is left to end on its own: stopping it would take a signal, which only the signal chokepoints
/// send.
fn output_within(mut command: Command, limit: Duration) -> Result<Output, String> {
    let program = command.get_program().to_string_lossy().into_owned();
    let (sent, received) = mpsc::channel();
    std::thread::spawn(move || {
        // The caller gave up on it once no one receives.
        let _ = sent.send(command.output());
    });
    received
        .recv_timeout(limit)
        .map_err(|_| format!("{program} didn't end within {limit:?}"))?
        .map_err(|error| format!("{program}: {error}"))
}

/// What names a Mac, from what `ioreg` prints of its platform expert: the hash of its hardware
/// UUID, under the key a machine id's hash is under.
///
/// # Errors
///
/// When the text names no hardware UUID, names more than one, or names one that isn't a UUID or
/// is all zeros.
pub fn platform_machine(ioreg: &str) -> Result<String, String> {
    let mut named = ioreg.lines().filter(|line| line.contains(PLATFORM_UUID));
    let (Some(line), None) = (named.next(), named.next()) else {
        return Err(format!("ioreg printed no single {PLATFORM_UUID}"));
    };
    let uuid = line
        .trim()
        .strip_prefix(PLATFORM_UUID)
        .and_then(|rest| rest.strip_prefix(" = \""))
        .and_then(|rest| rest.strip_suffix('"'))
        .and_then(uuid_hex)
        .ok_or_else(|| format!("ioreg's {PLATFORM_UUID} is no UUID"))?;
    if uuid.bytes().all(|digit| digit == b'0') {
        return Err(format!(
            "ioreg's {PLATFORM_UUID} is all zeros, as some VMs give, which names no one machine"
        ));
    }
    Ok(keyed(MACHINE_KEY, &uuid))
}

/// A UUID's 32 hex digits, lowercased and without its dashes, if `text` is one in its 8-4-4-4-12
/// form.
fn uuid_hex(text: &str) -> Option<String> {
    let groups: Vec<&str> = text.split('-').collect();
    let shaped = groups.iter().map(|group| group.len()).eq([8, 4, 4, 4, 12]);
    let hex = groups
        .iter()
        .all(|group| group.bytes().all(|byte| byte.is_ascii_hexdigit()));
    (shaped && hex).then(|| groups.concat().to_ascii_lowercase())
}

/// What names this machine, from what its machine id file and its boot id file hold: the hash of
/// the machine id where it has one, else the hash of the boot id, under another key.
///
/// # Errors
///
/// When neither holds an id.
pub fn machine_name(machine_id: Option<&str>, boot_id: Option<&str>) -> Result<String, String> {
    if let Some(id) = hex_id(machine_id) {
        return Ok(keyed(MACHINE_KEY, &id));
    }
    if let Some(id) = hex_id(boot_id) {
        return Ok(keyed(BOOT_KEY, &id));
    }
    Err(format!("neither {MACHINE_ID} nor {BOOT_ID} holds an id"))
}

/// The id a file holds, its hex digits without the dashes a boot id has, if it holds one.
fn hex_id(text: Option<&str>) -> Option<String> {
    let id: String = text?.trim().chars().filter(|c| *c != '-').collect();
    (!id.is_empty() && id.bytes().all(|byte| byte.is_ascii_hexdigit())).then_some(id)
}

/// The first 16 hex digits of the SHA-256 of `key` and `id`.
fn keyed(key: &str, id: &str) -> String {
    let mut hash = Sha256::new();
    hash.update(key.as_bytes());
    hash.update(b":");
    hash.update(id.as_bytes());
    hash.finalize()
        .iter()
        .take(8)
        .fold(String::new(), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}

/// Why the machine couldn't be read.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Context(#[from] context::Error),
    #[error("couldn't listen for signals: {0}")]
    Signals(std::io::Error),
}

impl Machine {
    /// This machine, running in the repository at `cwd`, with `env`. It takes over SIGINT,
    /// SIGTERM and SIGHUP, which no longer end the process: the run passes them on.
    ///
    /// # Errors
    ///
    /// When `cwd` is in no repository, or the signals can't be taken over.
    pub fn new(env: Env, cwd: &Path) -> Result<Self, Error> {
        for (signal, flag) in [(SIGINT, &INT), (SIGTERM, &TERM), (SIGHUP, &HUP)] {
            signal_hook::flag::register(signal, flag).map_err(Error::Signals)?;
        }
        let git = Git::new(env.clone());
        let top = git.top(cwd)?;
        let id = rustix::system::uname()
            .nodename()
            .to_string_lossy()
            .into_owned();
        Ok(Self {
            pid: std::process::id(),
            id,
            pid_space: pid_space(),
            env,
            git,
            top,
            origin: Instant::now(),
        })
    }
}

impl Host for Machine {
    fn pid(&self) -> u32 {
        self.pid
    }

    fn id(&self) -> &str {
        &self.id
    }

    fn pid_space(&self) -> Result<&str, &str> {
        self.pid_space.as_deref().map_err(String::as_str)
    }

    fn uid(&self) -> u32 {
        rustix::process::getuid().as_raw()
    }

    fn disposable(&self) -> bool {
        sandboxed()
    }

    fn total_memory(&self) -> Option<u64> {
        mem_total(&fs::read("/proc/meminfo").ok()?)
    }

    fn cores(&self) -> usize {
        std::thread::available_parallelism().map_or(1, usize::from)
    }

    fn var(&self, name: &str) -> Option<String> {
        self.env
            .get(std::ffi::OsStr::new(name))
            .map(|value| value.to_string_lossy().into_owned())
    }

    /// One whose state can't be read counts as alive: the sweep then keeps its leftovers.
    fn is_alive(&self, pid: u32) -> bool {
        let pid = i32::try_from(pid).ok().and_then(Pid::from_raw);
        pid.is_none_or(|pid| bazhen_host_guard::is_alive(pid).unwrap_or(true))
    }

    fn cgroup_of(&self, pid: u32) -> Option<String> {
        let cgroups = fs::read(format!("/proc/{pid}/cgroup")).ok()?;
        cgroup_of(&cgroups).map(str::to_owned)
    }

    fn memory_max(&self, cgroup: &str) -> Option<u64> {
        read_memory_max(Path::new(CGROUP_ROOT), cgroup)
    }

    fn run_dirs(&self) -> Vec<PathBuf> {
        let parent = std::env::temp_dir();
        let Ok(entries) = fs::read_dir(&parent) else {
            return vec![];
        };
        entries
            .filter_map(Result::ok)
            .filter(|entry| owner_of(&entry.file_name().to_string_lossy()).is_some())
            .map(|entry| entry.path())
            .collect()
    }

    fn remove_dir(&self, dir: &Path) {
        // What can't be removed is the next sweep's.
        let _ = fs::remove_dir_all(dir);
    }

    fn read(&self, path: &Path) -> std::io::Result<Vec<u8>> {
        fs::read(path)
    }

    fn prepare(&self, base: &str, prefix: &str) -> Result<Prepared, context::Error> {
        let (dir, skipped) =
            build_context(&self.git, &self.top, base, &std::env::temp_dir(), prefix)?;
        if !skipped.is_empty() {
            let skipped: Vec<String> = skipped.iter().map(|f| f.display().to_string()).collect();
            self.say(&format!(
                "test-real: left out of the image: {}",
                skipped.join(", ")
            ));
        }
        match pins(|path| read_in(&dir, path)) {
            Ok(build_args) => Ok(Prepared { dir, build_args }),
            Err(error) => {
                self.remove_dir(&dir);
                Err(error)
            }
        }
    }

    fn pins(&self) -> Result<Vec<(String, String)>, context::Error> {
        pins(|path| read_in(&self.top, path))
    }

    fn replace_snapshots(&self, copy: &mut dyn FnMut(&Path) -> bool) -> std::io::Result<bool> {
        replace_snapshots(&self.top, self.pid, copy)
    }

    fn docker(&self, args: &[String], quiet: bool) -> Box<dyn Call> {
        start(args, quiet, &docker_env(&self.env))
    }

    fn signals(&self) -> Vec<i32> {
        [(&INT, SIGINT), (&TERM, SIGTERM), (&HUP, SIGHUP)]
            .into_iter()
            .filter(|(flag, _)| flag.swap(false, Ordering::SeqCst))
            .map(|(_, signal)| signal)
            .collect()
    }

    fn tick(&self) {
        std::thread::sleep(TICK);
    }

    fn now(&self) -> Duration {
        self.origin.elapsed()
    }

    fn say(&self, line: &str) {
        // Nothing is left to tell of a stream that can't be written.
        let _ = writeln!(std::io::stderr(), "{line}");
    }

    fn tell(&self, line: &str) {
        let _ = writeln!(std::io::stdout(), "{line}");
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read as _;

    use super::*;

    #[test]
    fn names_the_machine_by_its_machine_id_and_without_one_by_its_boot_id_under_another_key() {
        let boot = "0f0f1e1e-2d2d-3c3c-4b4b-5a5a69697878";
        let by_boot = Ok(keyed(BOOT_KEY, "0f0f1e1e2d2d3c3c4b4b5a5a69697878"));
        assert_eq!(
            machine_name(Some("abc123\n"), Some(boot)),
            Ok(keyed(MACHINE_KEY, "abc123"))
        );
        assert_eq!(machine_name(None, Some(boot)), by_boot);
        assert_eq!(machine_name(Some("\n"), Some(boot)), by_boot);
        assert_eq!(machine_name(Some("uninitialized\n"), Some(boot)), by_boot);
        assert!(machine_name(None, None).is_err());
        assert!(machine_name(Some(""), Some("not an id")).is_err());
    }

    /// What `ioreg -rd1 -c IOPlatformExpertDevice` prints, its hardware UUID line `uuid`.
    fn ioreg(uuid: &str) -> String {
        format!(
            "+-o Mac14,2  <class IOPlatformExpertDevice, id 0x100000254, registered, matched>\n  \
             {{\n    \"IOPlatformSerialNumber\" = \"C02ABCDEFGHJ\"\n{uuid}\n    \"model\" = \
             <\"Mac14,2\">\n  }}\n"
        )
    }

    const UUID_LINE: &str = "    \"IOPlatformUUID\" = \"4B3E3D1A-2C5F-5D6E-9A7B-8C9D0E1F2A3B\"";

    #[test]
    fn names_a_mac_by_its_hardware_uuids_hash_as_a_machine_id_is_named() {
        assert_eq!(
            platform_machine(&ioreg(UUID_LINE)),
            machine_name(Some("4b3e3d1a2c5f5d6e9a7b8c9d0e1f2a3b"), None)
        );
    }

    #[test]
    fn names_no_mac_where_ioreg_printed_no_hardware_uuid() {
        for text in [ioreg(""), String::new()] {
            assert!(platform_machine(&text).is_err(), "{text}");
        }
    }

    #[test]
    fn names_no_mac_where_ioreg_printed_two_hardware_uuids() {
        let other = "    \"IOPlatformUUID\" = \"00000000-1111-2222-3333-444444444444\"";
        for lines in [
            format!("{UUID_LINE}\n{UUID_LINE}"),
            format!("{UUID_LINE}\n{other}"),
        ] {
            assert!(platform_machine(&ioreg(&lines)).is_err(), "{lines}");
        }
    }

    #[test]
    fn names_no_mac_by_an_empty_hardware_uuid() {
        assert!(platform_machine(&ioreg("    \"IOPlatformUUID\" = \"\"")).is_err());
    }

    #[test]
    fn names_no_mac_by_the_all_zero_hardware_uuid() {
        let line = "    \"IOPlatformUUID\" = \"00000000-0000-0000-0000-000000000000\"";
        assert!(platform_machine(&ioreg(line)).is_err());
    }

    #[test]
    fn gives_up_on_a_command_still_running_at_its_limit() {
        let (mut ended, end) = std::io::pipe().unwrap();
        let mut sleep = Command::new("sleep");
        sleep.arg("1").stderr(end);
        let started = Instant::now();
        let output = output_within(sleep, Duration::from_millis(200));
        let gave_up = started.elapsed();
        // The pipe ends once the sleep has, and the thread waiting on it has let its command go,
        // so no process the test started outlives it.
        let _ = ended.read_to_end(&mut vec![]);
        assert!(
            gave_up < Duration::from_millis(800),
            "{gave_up:?} {output:?}"
        );
        assert!(output.is_err_and(|why| why.contains("didn't end within")));
    }

    #[test]
    fn returns_what_a_command_printed_within_its_limit() {
        let mut echo = Command::new("echo");
        echo.arg("printed");
        let output = output_within(echo, Duration::from_secs(30)).unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout, b"printed\n");
    }

    #[test]
    fn names_no_mac_by_a_hardware_uuid_that_isnt_one() {
        for value in [
            "\"not-a-uuid\"",
            "\"4B3E3D1A2C5F5D6E9A7B8C9D0E1F2A3B\"",
            "\"4B3E3D1A-2C5F-5D6E-9A7B-8C9D0E1F2A3\"",
            "\"4B3E3D1A-2C5F-5D6E-9A7B-8C9D0E1F2A3BC\"",
            "\"4B3E3D1G-2C5F-5D6E-9A7B-8C9D0E1F2A3B\"",
            "\"4B3E3D1A-2C5F-5D6E-9A7B-8C9D0E1F2A3B",
            "4B3E3D1A-2C5F-5D6E-9A7B-8C9D0E1F2A3B",
            "\"4B3E3D1A-2C5F-5D6E-9A7B-8C9D0E1F2A3B\" x",
            "<\"4B3E3D1A-2C5F-5D6E-9A7B-8C9D0E1F2A3B\">",
        ] {
            let line = format!("    \"IOPlatformUUID\" = {value}");
            assert!(platform_machine(&ioreg(&line)).is_err(), "{line}");
        }
    }

    #[test]
    fn names_a_machine_by_its_ids_hash_alone_and_never_alike_for_a_machine_id_and_a_boot_id() {
        let id = "0123456789abcdef0123456789abcdef";
        let (machine, boot) = (keyed(MACHINE_KEY, id), keyed(BOOT_KEY, id));
        assert_ne!(machine, boot);
        for name in [&machine, &boot] {
            assert_eq!(name.len(), 16, "{name}");
            assert!(name.bytes().all(|byte| byte.is_ascii_hexdigit()), "{name}");
            assert!(!id.contains(name.as_str()), "{name}");
        }
    }
}
