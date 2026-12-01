//! The daemons a run on the host may start that the whole user then shares, which aren't the run's
//! to count. A name only says which rule to try: what excludes a daemon is its identity, matched
//! against this process's own state, never the run's. A daemon no rule identifies counts, as does
//! one a test started with a home of its own. Nothing here reads another process's `environ`,
//! which may hold secrets.
//!
//! Counted, as no rule can tell the user's from a run's: sccache, which isn't installed and which
//! no gate runs through; an ssh control master, whose identity is in `~/.ssh/config`, which nothing
//! here may read; and conmon, since a container still running is the run's leak.
//!
//! The identity is proof enough against an honest mistake, not against a process that means to be
//! left out: a socket bound at a path holding a newline writes a line of its own choosing into
//! `/proc/net/unix`, so it can name itself bound at the user's agent socket. A test cap takes that.
//! Each reader of outside text here is fuzzed (`fuzz/fuzz_targets/readers.rs`).

use std::cell::OnceCell;
use std::collections::HashMap;
use std::time::Duration;

use crate::escape::whole_number;
use crate::helper::output;

/// How a shared daemon is told from one a run started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Identity {
    /// Its pid is the one in podman's `pause.pid`.
    PausePid,
    /// Its `--homedir` is this process's gpg home, or it holds one of these sockets, each as
    /// `gpgconf --list-dirs` names this process's.
    HomeOrSockets(&'static [&'static str]),
    /// It holds one of these sockets of this process's gpg home.
    Sockets(&'static [&'static str]),
}

/// Each shared daemon by the name its process has (its `comm`), how it is identified, and why
/// it is shared.
const SHARED_DAEMONS: &[(&str, Identity, &str)] = &[
    (
        "catatonit",
        Identity::PausePid,
        "podman's rootless pause process, which holds the user's namespaces for every podman after",
    ),
    (
        "gpg-agent",
        Identity::HomeOrSockets(&[
            "agent-socket",
            "agent-extra-socket",
            "agent-browser-socket",
            "agent-ssh-socket",
        ]),
        "the user's gpg agent, which every gpg after it uses; its scdaemon is its child, and \
         goes with it",
    ),
    (
        "keyboxd",
        Identity::Sockets(&["keyboxd-socket"]),
        "the user's gpg key store, which every gpg after it uses",
    ),
    (
        "dirmngr",
        Identity::Sockets(&["dirmngr-socket"]),
        "the user's gpg network fetcher, which every gpg after it uses",
    ),
];

/// The pid in a `pause.pid`: digits alone, with no sign, between any spaces and newlines.
#[must_use]
pub fn pause_pid(text: &str) -> Option<u32> {
    whole_number(text.trim()).filter(|&pid| pid > 0)
}

/// `%xx` escapes undone, as `gpgconf` writes a `:` or `%` in a value.
#[must_use]
pub fn percent_decoded(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while let Some(&b) = bytes.get(at) {
        let hex = bytes
            .get(at + 1..at + 3)
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        if let (b'%', Some(decoded)) = (b, hex) {
            out.push(decoded);
            at += 3;
        } else {
            out.push(b);
            at += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `gpgconf --list-dirs`' `name:value` lines, by name.
#[must_use]
pub fn gpgconf_dirs(text: &str) -> HashMap<String, String> {
    text.lines()
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.to_owned(), percent_decoded(value)))
        .collect()
}

/// The `--homedir` a command line, its arguments NUL-separated, names.
#[must_use]
pub fn homedir_arg(cmdline: &str) -> Option<String> {
    let mut args = cmdline.split('\0');
    while let Some(arg) = args.next() {
        if arg == "--homedir" {
            return args.next().map(str::to_owned);
        }
        if let Some(dir) = arg.strip_prefix("--homedir=") {
            return Some(dir.to_owned());
        }
    }
    None
}

/// The inode of the socket a `/proc/<pid>/fd` link names, as `socket:[<inode>]`.
#[must_use]
pub fn socket_inode(link: &str) -> Option<u64> {
    link.strip_prefix("socket:[")?
        .strip_suffix(']')?
        .parse()
        .ok()
}

/// `/proc/net/unix`'s bound sockets: each one's path by its inode. A line's fields are `Num
/// RefCount Protocol Flags Type St Inode`, then the path for a bound socket, which may hold spaces.
#[must_use]
pub fn unix_paths(text: &str) -> HashMap<u64, String> {
    text.lines()
        .skip(1)
        .filter_map(|line| {
            let mut rest = line.trim_start();
            let mut inode = None;
            for _ in 0..7 {
                let (field, after) = rest.split_once(' ').unwrap_or((rest, ""));
                inode = field.parse::<u64>().ok();
                rest = after.trim_start();
            }
            Some((inode?, rest.to_owned())).filter(|(_, path)| !path.is_empty())
        })
        .collect()
}

/// What identifies the shared daemons here, each read once and only when a daemon of its kind is
/// found: podman's pause pid, `gpgconf`'s directories, and the bound sockets.
pub(crate) struct Shared<'a> {
    read: &'a dyn Fn(&str) -> Option<String>,
    held: &'a dyn Fn(u32) -> Vec<String>,
    gpgconf: &'a dyn Fn() -> Option<String>,
    runtime_dir: String,
    pause: OnceCell<Option<u32>>,
    dirs: OnceCell<HashMap<String, String>>,
    sockets: OnceCell<HashMap<u64, String>>,
}

impl<'a> Shared<'a> {
    /// What identifies them as `read` (a file's text), `held` (a pid's fd links) and
    /// `gpgconf` (its `--list-dirs`) read it, with podman's files under `runtime_dir`.
    pub(crate) fn new(
        read: &'a dyn Fn(&str) -> Option<String>,
        held: &'a dyn Fn(u32) -> Vec<String>,
        gpgconf: &'a dyn Fn() -> Option<String>,
        runtime_dir: String,
    ) -> Self {
        Self {
            read,
            held,
            gpgconf,
            runtime_dir,
            pause: OnceCell::new(),
            dirs: OnceCell::new(),
            sockets: OnceCell::new(),
        }
    }

    fn pause(&self) -> Option<u32> {
        *self.pause.get_or_init(|| {
            let path = format!("{}/libpod/tmp/pause.pid", self.runtime_dir);
            (self.read)(&path).as_deref().and_then(pause_pid)
        })
    }

    fn dirs(&self) -> &HashMap<String, String> {
        self.dirs.get_or_init(|| {
            (self.gpgconf)()
                .as_deref()
                .map_or_else(HashMap::new, gpgconf_dirs)
        })
    }

    /// Whether `pid` holds a socket bound at one of the paths `gpgconf` names for `names`.
    fn holds(&self, pid: u32, names: &[&str]) -> bool {
        let wanted: Vec<&String> = names
            .iter()
            .filter_map(|name| self.dirs().get(*name))
            .collect();
        if wanted.is_empty() {
            return false;
        }
        let sockets = self.sockets.get_or_init(|| {
            (self.read)("/proc/net/unix")
                .as_deref()
                .map_or_else(HashMap::new, unix_paths)
        });
        (self.held)(pid)
            .iter()
            .filter_map(|link| socket_inode(link))
            .filter_map(|inode| sockets.get(&inode))
            .any(|path| wanted.contains(&path))
    }

    /// Whether `pid`, named `name`, is a daemon the user shares.
    pub(crate) fn is_shared(&self, pid: u32, name: &str) -> bool {
        let Some(&(_, identity, _)) = SHARED_DAEMONS.iter().find(|(n, _, _)| *n == name) else {
            return false;
        };
        match identity {
            Identity::PausePid => self.pause() == Some(pid),
            Identity::HomeOrSockets(sockets) => {
                let home = (self.read)(&format!("/proc/{pid}/cmdline"))
                    .as_deref()
                    .and_then(homedir_arg);
                let own = self.dirs().get("homedir");
                (home.is_some() && home.as_ref() == own) || self.holds(pid, sockets)
            }
            Identity::Sockets(sockets) => self.holds(pid, sockets),
        }
    }
}

/// The fd links of `pid`'s open descriptors, as far as they can be read.
pub(crate) fn fd_links(pid: u32) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(format!("/proc/{pid}/fd")) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| std::fs::read_link(entry.path()).ok())
        .map(|link| link.to_string_lossy().into_owned())
        .collect()
}

/// `gpgconf --list-dirs`, as this process's own environment has it.
pub(crate) fn list_gpg_dirs() -> Option<String> {
    let args = ["--list-dirs".to_owned()];
    output("gpgconf", &args, Duration::from_secs(10))
        .ok()
        .flatten()
}

/// The runtime directory podman keeps its pause pid under: this process's own
/// `XDG_RUNTIME_DIR`, or the user's default.
pub(crate) fn runtime_dir() -> String {
    std::env::var("XDG_RUNTIME_DIR")
        .ok()
        .filter(|dir| !dir.is_empty())
        .unwrap_or_else(|| format!("/run/user/{}", rustix::process::getuid().as_raw()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIRS: &str = "sysconfdir:/etc/gnupg\nhomedir:/home/u/.gnupg\n\
        agent-socket:/run/user/1000/gnupg/S.gpg-agent\n\
        agent-ssh-socket:/run/user/1000/gnupg/S.gpg-agent.ssh\n\
        keyboxd-socket:/run/user/1000/gnupg/S.keyboxd\n\
        dirmngr-socket:/run/user/1000/gnupg/S.dirmngr\n";
    const UNIX: &str = "Num       RefCount Protocol Flags    Type St Inode Path\n\
        0000000000000000: 00000002 00000000 00010000 0001 01 7001 /run/user/1000/gnupg/S.gpg-agent\n\
        0000000000000000: 00000002 00000000 00010000 0001 01 7002 /run/user/1000/gnupg/S.keyboxd\n\
        0000000000000000: 00000002 00000000 00010000 0001 01 7003 /run/user/1000/gnupg/S.dirmngr\n\
        0000000000000000: 00000002 00000000 00010000 0001 01 7004 /tmp/a test/S.keyboxd\n\
        0000000000000000: 00000003 00000000 00000000 0001 03 7005\n";

    fn files(path: &str) -> Option<String> {
        match path {
            "/run/user/1000/libpod/tmp/pause.pid" => Some("21051\n".to_owned()),
            "/proc/net/unix" => Some(UNIX.to_owned()),
            "/proc/30/cmdline" => {
                Some("gpg-agent\0--homedir\0/home/u/.gnupg\0--daemon\0".to_owned())
            }
            "/proc/31/cmdline" => Some("gpg-agent\0--homedir=/home/u/.gnupg\0".to_owned()),
            "/proc/32/cmdline" => Some("gpg-agent\0--homedir\0/tmp/test-home\0".to_owned()),
            _ => None,
        }
    }

    fn held(pid: u32) -> Vec<String> {
        let inode = match pid {
            33 => 7001,
            40 => 7002,
            41 => 7004,
            50 => 7003,
            _ => 0,
        };
        vec!["/dev/null".to_owned(), format!("socket:[{inode}]")]
    }

    fn judged(cases: &[(u32, &str)]) -> Vec<bool> {
        let shared = Shared::new(
            &files,
            &held,
            &|| Some(DIRS.to_owned()),
            "/run/user/1000".to_owned(),
        );
        cases
            .iter()
            .map(|&(pid, name)| shared.is_shared(pid, name))
            .collect()
    }

    #[test]
    fn takes_catatonit_for_the_users_only_by_the_pid_in_podmans_pause_pid() {
        assert_eq!(
            judged(&[(21051, "catatonit"), (21052, "catatonit"), (21051, "sleep")]),
            [true, false, false]
        );
    }

    #[test]
    fn takes_gpg_agent_for_the_users_by_its_homedir_or_a_socket_it_holds() {
        assert_eq!(
            judged(&[
                (30, "gpg-agent"),
                (31, "gpg-agent"),
                (32, "gpg-agent"),
                (33, "gpg-agent"),
                (34, "gpg-agent"),
                (30, "gpg"),
            ]),
            [true, true, false, true, false, false]
        );
    }

    #[test]
    fn takes_keyboxd_and_dirmngr_for_the_users_only_by_their_own_sockets() {
        assert_eq!(
            judged(&[
                (40, "keyboxd"),
                (41, "keyboxd"),
                (50, "keyboxd"),
                (50, "dirmngr"),
                (40, "dirmngr"),
            ]),
            [true, false, false, true, false]
        );
    }

    #[test]
    fn takes_no_daemon_for_the_users_when_nothing_identifies_one() {
        let none = |_: &str| None;
        let nothing = || None;
        let shared = Shared::new(&none, &held, &nothing, "/run/user/1000".to_owned());
        assert_eq!(
            [
                shared.is_shared(21051, "catatonit"),
                shared.is_shared(33, "gpg-agent"),
                shared.is_shared(40, "keyboxd"),
            ],
            [false, false, false]
        );
    }

    #[test]
    fn reads_gpgconfs_escaped_values_and_sockets_paths_with_spaces() {
        let dirs = gpgconf_dirs("homedir:/home/u/a%3ab%25c\nbroken\n");
        assert_eq!(
            dirs.get("homedir").map(String::as_str),
            Some("/home/u/a:b%c")
        );
        assert_eq!(percent_decoded("100%"), "100%");
        let paths = unix_paths(UNIX);
        assert_eq!(
            (
                paths.get(&7004).map(String::as_str),
                paths.contains_key(&7005)
            ),
            (Some("/tmp/a test/S.keyboxd"), false)
        );
        assert_eq!(
            (socket_inode("socket:[42]"), socket_inode("pipe:[42]")),
            (Some(42), None)
        );
        assert_eq!(
            (
                pause_pid(" 7\n"),
                pause_pid("0"),
                pause_pid("x"),
                pause_pid("+7")
            ),
            (Some(7), None, None, None)
        );
    }
}
