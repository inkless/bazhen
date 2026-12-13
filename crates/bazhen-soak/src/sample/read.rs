//! The host as the driver reads it: a process through `/proc` on Linux, and `ps` and `lsof`
//! elsewhere; the host's sockets through `/proc/net` and one `ss`. Each command runs through
//! `run_bounded`, so a hung one is ended, and costs one reading, not the run.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bazhen_host_guard::{Ended, run_bounded};
use tokio::process::Command;

use super::least::{Reading, Use};
use super::{
    HostNames, SocketTable, parent_in, pidfds, pty_masters, rss_in, ss_peers, tcp_sockets,
    unix_sockets,
};

/// The longest one command of a reading may take.
const COMMAND_LIMIT: Duration = Duration::from_secs(5);

pub(crate) fn linux() -> bool {
    std::env::consts::OS == "linux"
}

/// Why a command that ran to `ended` gave no output to read, if it didn't.
pub(crate) fn failure(program: &str, ended: &Ended) -> Option<String> {
    match ended {
        Ended::Exited(status) if status.success() => None,
        // The shell it runs under says so of a command it can't find.
        Ended::Exited(status) if status.code() == Some(127) => {
            Some(format!("{program} not installed"))
        }
        Ended::Exited(status) => Some(match status.code() {
            Some(code) => format!("{program} failed: exit {code}"),
            None => format!("{program} failed: {status}"),
        }),
        Ended::TimedOut => Some(format!("{program} failed: timed out")),
        Ended::Unstarted(error) | Ended::Unwaited(error) => {
            Some(format!("{program} failed: {error}"))
        }
    }
}

/// A file of this process's own for one command's output, which `run_bounded` would cut short.
fn scratch() -> PathBuf {
    static MADE: AtomicU64 = AtomicU64::new(0);
    let n = MADE.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("bz-soak-{}-{n}.out", std::process::id()))
}

/// What `program` with `args` prints, whole, or why it couldn't say.
async fn output(program: &str, args: &[&str]) -> Result<String, String> {
    let out = scratch();
    let mut command = Command::new("sh");
    command
        .args(["-c", r#"out=$1; shift; exec "$@" >"$out""#, "sh"])
        .arg(&out)
        .arg(program)
        .args(args);
    let ended = run_bounded(command, COMMAND_LIMIT)
        .await
        .map_err(|e| format!("{program} failed: {e}"))?;
    let read = match failure(program, &ended) {
        Some(why) => Err(why),
        None => std::fs::read_to_string(&out).map_err(|e| format!("{program} failed: {e}")),
    };
    // One left behind is a file in the temp directory, never a reading.
    let _ = std::fs::remove_file(&out);
    read
}

/// What each of a process's fds names; one closed between the listing and the read names nothing.
fn fd_targets(pid: u32) -> std::io::Result<Vec<String>> {
    let dir = PathBuf::from(format!("/proc/{pid}/fd"));
    let mut targets = Vec::new();
    for fd in std::fs::read_dir(dir)? {
        let target = fd.and_then(|fd| std::fs::read_link(fd.path()));
        targets.push(target.map_or_else(|_| String::new(), |t| t.display().to_string()));
    }
    Ok(targets)
}

/// From `ps -o rss=`, resident memory in bytes.
pub(crate) fn ps_rss(text: &str) -> Option<u64> {
    text.trim().parse::<u64>().ok()?.checked_mul(1024)
}

/// From `lsof -n -P -p`, what each open file names: under a header, a line each, its name last.
pub(crate) fn lsof_names(text: &str) -> Vec<String> {
    text.trim()
        .lines()
        .skip(1)
        .map(|line| {
            line.split_whitespace()
                .last()
                .unwrap_or_default()
                .to_owned()
        })
        .collect()
}

/// A process's resident memory, open fds, PTY masters and pidfds, or none where this OS won't say.
pub(crate) async fn process_use(pid: u32) -> Option<Use> {
    if linux() {
        let status = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
        let targets = fd_targets(pid).ok()?;
        return Some(Use {
            rss: rss_in(&status),
            fds: targets.len(),
            ptys: pty_masters(&targets),
            pidfds: Some(pidfds(&targets)),
            targets: Some(targets),
        });
    }
    let pid = pid.to_string();
    let rss = output("ps", &["-o", "rss=", "-p", &pid]).await.ok()?;
    let files = lsof_names(&output("lsof", &["-n", "-P", "-p", &pid]).await.ok()?);
    Some(Use {
        rss: ps_rss(&rss),
        fds: files.len(),
        ptys: pty_masters(&files),
        pidfds: None,
        targets: None,
    })
}

/// A process's resident memory in bytes, where the OS says.
pub(crate) async fn rss_of(pid: u32) -> Option<u64> {
    if linux() {
        return rss_in(&std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?);
    }
    ps_rss(
        &output("ps", &["-o", "rss=", "-p", &pid.to_string()])
            .await
            .ok()?,
    )
}

/// The pids whose parent is `pid`, unreaped ones included, or none off Linux.
pub(crate) fn live_children(pid: u32) -> Option<Vec<u32>> {
    if !linux() {
        return None;
    }
    let entries = std::fs::read_dir("/proc").ok()?;
    let children = entries
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse::<u32>().ok())
        .filter(|child| {
            let stat = std::fs::read_to_string(format!("/proc/{child}/stat")).unwrap_or_default();
            parent_in(&stat) == Some(pid)
        })
        .collect();
    Some(children)
}

/// This host's sockets, from `/proc/net`, with their peers from one `ss`, or why it named none.
pub(crate) async fn socket_table() -> SocketTable {
    let net = |name: &str| std::fs::read_to_string(format!("/proc/net/{name}")).unwrap_or_default();
    let mut tcp = tcp_sockets(&net("tcp"));
    tcp.extend(tcp_sockets(&net("tcp6")));
    SocketTable {
        unix: unix_sockets(&net("unix")),
        tcp,
        peers: output("ss", &["-xapn"]).await.map(|text| ss_peers(&text)),
    }
}

/// From `/etc/passwd`, the name of the user `uid` is.
pub(crate) fn user_named(passwd: &str, uid: &str) -> Option<String> {
    passwd.lines().find_map(|line| {
        let mut fields = line.split(':');
        let name = fields.next()?;
        (fields.nth(1)? == uid).then(|| name.to_owned())
    })
}

/// This host's names, for a run with its home at `home`; none for one the OS won't say.
pub(crate) fn host_names(home: &Path) -> HostNames {
    let uid = rustix::process::getuid().as_raw().to_string();
    let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
    HostNames {
        home: home.display().to_string(),
        user_home: std::env::var("HOME").unwrap_or_default(),
        user: user_named(&passwd, &uid).unwrap_or_default(),
        host: rustix::system::uname()
            .nodename()
            .to_string_lossy()
            .into_owned(),
        uid,
    }
}

/// The host itself, read at random gaps.
#[derive(Debug)]
pub(crate) struct Host {
    state: u64,
}

impl Host {
    pub(crate) fn new() -> Self {
        let since = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let seed = u64::try_from(since.as_nanos() & u128::from(u64::MAX)).unwrap_or(1);
        Self {
            state: seed | 1 | u64::from(std::process::id()) << 32,
        }
    }
}

impl Reading for Host {
    async fn use_of(&mut self, pid: u32) -> Option<Use> {
        process_use(pid).await
    }
    fn children(&mut self, pid: u32) -> Option<Vec<u32>> {
        live_children(pid)
    }
    async fn pause(&mut self, gap: Duration) {
        tokio::time::sleep(gap).await;
    }
    fn random(&mut self) -> f64 {
        // xorshift64: the gaps need only fall at phases no timer keeps, not be unguessable.
        self.state ^= self.state << 13;
        self.state ^= self.state >> 7;
        self.state ^= self.state << 17;
        f64::from(u32::try_from(self.state >> 40).unwrap_or(0)) / f64::from(1_u32 << 24)
    }
    async fn sockets(&mut self) -> SocketTable {
        socket_table().await
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::process::ExitStatusExt as _;
    use std::process::ExitStatus;

    use super::*;

    #[test]
    fn says_why_a_command_gave_nothing_to_read() {
        let exited = |raw| Ended::Exited(ExitStatus::from_raw(raw));
        assert_eq!(failure("ss", &exited(0)), None);
        assert_eq!(
            failure("ss", &exited(127 << 8)).as_deref(),
            Some("ss not installed")
        );
        assert_eq!(
            failure("ss", &exited(1 << 8)).as_deref(),
            Some("ss failed: exit 1")
        );
        assert_eq!(
            failure("ss", &Ended::TimedOut).as_deref(),
            Some("ss failed: timed out")
        );
    }

    #[test]
    fn reads_ps_lsof_and_passwd_as_they_print() {
        assert_eq!(ps_rss("  1234\n"), Some(1234 * 1024));
        let lsof = "COMMAND PID USER FD TYPE DEVICE SIZE/OFF NODE NAME
bazhen 10 alice 0u CHR 16,3 0t0 1 /dev/ptmx
bazhen 10 alice 1u CHR 16,3 0t0 2 /dev/ttys003
";
        assert_eq!(lsof_names(lsof), ["/dev/ptmx", "/dev/ttys003"]);
        let passwd = "root:x:0:0:root:/root:/bin/sh\nalice:x:1000:1000::/home/alice:/bin/sh\n";
        assert_eq!(user_named(passwd, "1000").as_deref(), Some("alice"));
        assert_eq!(user_named(passwd, "100"), None);
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn runs_a_command_to_its_whole_output_past_what_run_kept_keeps() {
        bazhen_test_signal::require_sandbox().unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let long: String = (0..20_000).map(|n| n.to_string() + "\n").collect();
        let printed = runtime.block_on(output("seq", &["0", "19999"]));
        assert_eq!(printed, Ok(long));
        assert_eq!(
            runtime.block_on(output("bz-soak-no-such-command", &[])),
            Err("bz-soak-no-such-command not installed".to_owned())
        );
    }
}
