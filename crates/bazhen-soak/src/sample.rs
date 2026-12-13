//! What the driver reads of a process and the host's sockets, from the text `/proc` and `ss` give,
//! and an fd's kind written with nothing that names the host.

use std::collections::{BTreeMap, HashMap};

pub(crate) mod least;
pub(crate) mod maps;
pub(crate) mod read;

/// The flag in `/proc/net/unix` of a socket that accepts connections.
const ACCEPTS: u32 = 0x1_00_00;

/// How many of a process's open files, by what each names, are PTY masters.
#[must_use]
pub fn pty_masters(names: &[String]) -> usize {
    names
        .iter()
        .filter(|name| *name == "/dev/ptmx" || name.ends_with("/pts/ptmx"))
        .count()
}

/// How many of a process's open files, by what each names, are pidfds.
#[must_use]
pub fn pidfds(names: &[String]) -> usize {
    names
        .iter()
        .filter(|name| *name == "anon_inode:[pidfd]")
        .count()
}

/// The parent pid in a process's `/proc/<pid>/stat`, read past its name, which may hold anything.
#[must_use]
pub fn parent_in(stat: &str) -> Option<u32> {
    let (_, after) = stat.rsplit_once(')')?;
    after.split_whitespace().nth(1)?.parse().ok()
}

/// A process's resident memory in bytes, from its `/proc/<pid>/status`.
#[must_use]
pub fn rss_in(status: &str) -> Option<u64> {
    let line = status
        .lines()
        .find_map(|line| line.strip_prefix("VmRSS:"))?;
    let kib: u64 = line.split_whitespace().next()?.parse().ok()?;
    kib.checked_mul(1024)
}

/// A unix socket's bound path, empty for none, and whether it listens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnixSocket {
    pub path: String,
    pub listening: bool,
}

/// What the host's sockets are, by inode, and the process at the other end of each unix socket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SocketTable {
    pub unix: HashMap<String, UnixSocket>,
    /// Whether each TCP socket listens.
    pub tcp: HashMap<String, bool>,
    /// Each unix socket's peer process, or why `ss` couldn't say.
    pub peers: Result<HashMap<String, String>, String>,
}

/// `/proc/net/unix`'s sockets: under a header, a line each, its flags 4th, its inode 7th and its
/// path from the 8th.
#[must_use]
pub fn unix_sockets(text: &str) -> HashMap<String, UnixSocket> {
    text.lines()
        .skip(1)
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            let flags = u32::from_str_radix(fields.get(3)?, 16).unwrap_or(0);
            let inode = (*fields.get(6)?).to_owned();
            let path = fields.get(7..).unwrap_or_default().join(" ");
            let listening = flags & ACCEPTS != 0;
            Some((inode, UnixSocket { path, listening }))
        })
        .collect()
}

/// `/proc/net/tcp`'s sockets: under a header, a line each, its state 4th (0A listens), its inode
/// 10th.
#[must_use]
pub fn tcp_sockets(text: &str) -> HashMap<String, bool> {
    text.lines()
        .skip(1)
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            let state = fields.get(3)?;
            Some(((*fields.get(9)?).to_owned(), *state == "0A"))
        })
        .collect()
}

/// From `ss -xapn`, the process at the other end of each unix socket: under a header, a line each,
/// its inode 6th, its peer's inode 8th, and its owner in `users:(("name",…))`.
#[must_use]
pub fn ss_peers(text: &str) -> HashMap<String, String> {
    let ends: HashMap<&str, (&str, Option<String>)> = text
        .lines()
        .skip(1)
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            let users = fields.get(8..).unwrap_or_default().join(" ");
            let owner = users
                .split_once("users:((\"")
                .and_then(|(_, after)| after.split_once('"'))
                .map(|(name, _)| name.to_owned());
            Some((*fields.get(5)?, (*fields.get(7)?, owner)))
        })
        .collect();
    ends.iter()
        .filter_map(|(inode, (peer, _))| {
            let (_, owner) = ends.get(peer)?;
            Some(((*inode).to_owned(), owner.clone()?))
        })
        .collect()
}

/// The names that would tell a reader whose host a path is on.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HostNames {
    /// The run's home, written `<home>`.
    pub home: String,
    /// The user's home, written `~`.
    pub user_home: String,
    /// The user's name, written `<user>`, as is the user's home's own name.
    pub user: String,
    /// The uid, written `<uid>`, but for root's 0, which would take every other 0.
    pub uid: String,
    /// The hostname and its first label, written `<host>` in any case.
    pub host: String,
}

fn under<'a>(path: &'a str, dir: &str) -> Option<&'a str> {
    if dir.is_empty() {
        return None;
    }
    let rest = path.strip_prefix(dir)?;
    (rest.is_empty() || rest.starts_with('/')).then_some(rest)
}

/// `text` with each `name` that stands between other than ASCII letters and digits written as
/// `written`.
fn alone(text: &str, name: &str, written: &str, any_case: bool) -> String {
    if name.is_empty() {
        return text.to_owned();
    }
    let (hay, needle) = if any_case {
        (text.to_ascii_lowercase(), name.to_ascii_lowercase())
    } else {
        (text.to_owned(), name.to_owned())
    };
    let word = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
    let mut out = String::new();
    let mut from = 0;
    for (at, _) in hay.match_indices(&needle) {
        let end = at + needle.len();
        let before = text.get(..at).and_then(|t| t.chars().next_back());
        let after = text.get(end..).and_then(|t| t.chars().next());
        if at < from || word(before) || word(after) {
            continue;
        }
        out.push_str(text.get(from..at).unwrap_or_default());
        out.push_str(written);
        from = end;
    }
    out.push_str(text.get(from..).unwrap_or_default());
    out
}

/// `path` with what would name the host taken out, for a verdict that may be shown anywhere: the
/// run's home as `<home>`, the user's home as `~`, and the user's name, uid and hostname as
/// `<user>`, `<uid>` and `<host>` wherever they stand between other than letters and digits.
#[must_use]
pub fn hostless(path: &str, names: &HostNames) -> String {
    let home = names.home.trim_end_matches('/');
    let user_home = names.user_home.trim_end_matches('/');
    let (root, mut rest) = match (under(path, home), under(path, user_home)) {
        (Some(rest), _) => ("<home>", rest.to_owned()),
        (None, Some(rest)) => ("~", rest.to_owned()),
        (None, None) => ("", path.to_owned()),
    };
    let home_name = user_home.rsplit('/').next().unwrap_or_default();
    let label = names.host.split('.').next().unwrap_or_default();
    let uid = if names.uid == "0" { "" } else { &names.uid };
    for (name, written, any_case) in [
        (names.user.as_str(), "<user>", false),
        (home_name, "<user>", false),
        (uid, "<uid>", false),
        (names.host.as_str(), "<host>", true),
        (label, "<host>", true),
    ] {
        rest = alone(&rest, name, written, any_case);
    }
    format!("{root}{rest}")
}

fn socket_kind(inode: &str, table: &SocketTable, names: &HostNames) -> String {
    if let Some(local) = table.unix.get(inode) {
        let at = if local.path.is_empty() {
            "(no path)".to_owned()
        } else {
            hostless(&local.path, names)
        };
        if local.listening {
            return format!("unix {at} listening");
        }
        return match &table.peers {
            Err(_) => format!("unix {at}"),
            Ok(peers) => format!(
                "unix {at} → {}",
                peers.get(inode).map_or("?", String::as_str)
            ),
        };
    }
    match table.tcp.get(inode) {
        Some(true) => "tcp listening".to_owned(),
        Some(false) => "tcp connected".to_owned(),
        None => "socket".to_owned(),
    }
}

/// What an fd is, by what it names: an anon inode by its name (`pidfd`, `eventpoll`), a unix
/// socket by its path and, where peers were read, the process at its other end, an fd closed
/// before it could be read as `(closed)`.
#[must_use]
pub fn kind_of(target: &str, table: &SocketTable, names: &HostNames) -> String {
    if target.is_empty() {
        return "(closed)".to_owned();
    }
    if let Some(inode) = target
        .strip_prefix("socket:[")
        .and_then(|t| t.strip_suffix(']'))
        .filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit()))
    {
        return socket_kind(inode, table, names);
    }
    if let Some(anon) = target.strip_prefix("anon_inode:") {
        let anon = anon.strip_prefix('[').unwrap_or(anon);
        return anon.strip_suffix(']').unwrap_or(anon).to_owned();
    }
    if target.starts_with("pipe:") {
        return "pipe".to_owned();
    }
    let pts = target.strip_prefix("/dev/pts/");
    if pts.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())) {
        return "/dev/pts".to_owned();
    }
    hostless(target, names)
}

/// A process's fds tallied by kind: by kind, not by number, since a number closed and opened again
/// may be another kind.
#[must_use]
pub fn kinds_of(
    targets: &[String],
    table: &SocketTable,
    names: &HostNames,
) -> BTreeMap<String, u64> {
    let mut kinds = BTreeMap::new();
    for target in targets {
        *kinds.entry(kind_of(target, table, names)).or_insert(0) += 1;
    }
    kinds
}

#[cfg(test)]
mod tests {
    use super::*;

    // The daemon's end of a connection it accepted is listed under its listener's path; the
    // hook's, which connected, under none.
    const UNIX: &str = "Num       RefCount Protocol Flags    Type St Inode Path
0000000000000000: 00000002 00000000 00010000 0001 01 101 /tmp/bz-soak-abc/clean/run/bazhen.sock
0000000000000000: 00000003 00000000 00000000 0001 03 102 /tmp/bz-soak-abc/clean/run/bazhen.sock
0000000000000000: 00000003 00000000 00000000 0001 03 103
0000000000000000: 00000003 00000000 00000000 0001 03 104 @bazhen-abstract
0000000000000000: 00000003 00000000 00000000 0001 03 105
";
    const TCP: &str = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 201 1 0
   1: 0100007F:1F90 0100007F:C350 01 00000000:00000000 00:00000000 00000000  1000        0 202 1 0
";
    const SS: &str = r#"Netid State  Recv-Q Send-Q Local Address:Port Peer Address:Port Process
u_str ESTAB  0      0      /tmp/bz-soak-abc/clean/run/bazhen.sock 102 * 103 users:(("bazhen-daemon",pid=10,fd=7))
u_str ESTAB  0      0      * 103 * 102 users:(("bazhen-hook",pid=11,fd=3))
u_str ESTAB  0      0      @bazhen-abstract 104 * 105 users:(("bazhen-daemon",pid=10,fd=8))
u_str ESTAB  0      0      * 105 * 104 users:(("bazhen-holder",pid=12,fd=4))
"#;

    fn names() -> HostNames {
        HostNames {
            home: "/tmp/bz-soak-abc/clean".to_owned(),
            user_home: "/home/alice/".to_owned(),
            user: "alice".to_owned(),
            uid: "1000".to_owned(),
            host: "gz-box.example.com".to_owned(),
        }
    }

    fn table() -> SocketTable {
        SocketTable {
            unix: unix_sockets(UNIX),
            tcp: tcp_sockets(TCP),
            peers: Ok(ss_peers(SS)),
        }
    }

    fn owned(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn reads_each_sockets_path_whether_it_listens_and_the_process_at_its_other_end() {
        let unix = unix_sockets(UNIX);
        let read = |inode: &str| unix.get(inode).map(|s| (s.path.as_str(), s.listening));
        assert_eq!(
            read("101"),
            Some(("/tmp/bz-soak-abc/clean/run/bazhen.sock", true))
        );
        assert_eq!(read("103"), Some(("", false)));
        assert_eq!(read("104"), Some(("@bazhen-abstract", false)));
        assert_eq!(unix.len(), 5);
        let tcp = tcp_sockets(TCP);
        assert_eq!(
            (tcp.get("201"), tcp.get("202")),
            (Some(&true), Some(&false))
        );
        let mut peers: Vec<(String, String)> = ss_peers(SS).into_iter().collect();
        peers.sort();
        let named = |(i, p): (&str, &str)| (i.to_owned(), p.to_owned());
        let want: Vec<(String, String)> = [
            ("102", "bazhen-hook"),
            ("103", "bazhen-daemon"),
            ("104", "bazhen-holder"),
            ("105", "bazhen-daemon"),
        ]
        .into_iter()
        .map(named)
        .collect();
        assert_eq!(peers, want);
    }

    #[test]
    fn reads_a_parent_past_a_name_that_holds_anything_and_resident_memory_in_bytes() {
        assert_eq!(parent_in("42 (a) b (c) S 7 42 42 0"), Some(7));
        assert_eq!(parent_in("42 (gone"), None);
        assert_eq!(rss_in("Name:\tx\nVmRSS:\t   1234 kB\n"), Some(1234 * 1024));
        let open = owned(&[
            "/dev/ptmx",
            "/dev/pts/ptmx",
            "anon_inode:[pidfd]",
            "/dev/pts/3",
        ]);
        assert_eq!((pty_masters(&open), pidfds(&open)), (2, 1));
    }

    #[test]
    fn writes_out_of_a_path_whatever_names_the_host() {
        let n = names();
        for (path, hostless_path) in [
            (
                "/tmp/bz-soak-abc/clean/run/bazhen.sock",
                "<home>/run/bazhen.sock",
            ),
            ("/home/alice/.cache/x", "~/.cache/x"),
            ("/tmp/tmux-alice/default", "/tmp/tmux-<user>/default"),
            ("/home/alice.old/x", "/home/<user>.old/x"),
            (
                "/tmp/claude-1000/-home-alice-proj/x",
                "/tmp/claude-<uid>/-home-<user>-proj/x",
            ),
            ("/etc/gz-box.example.com/x", "/etc/<host>/x"),
            ("/var/log/GZ-Box.log", "/var/log/<host>.log"),
            (
                "/usr/lib/alicesprings/x10000",
                "/usr/lib/alicesprings/x10000",
            ),
        ] {
            assert_eq!(hostless(path, &n), hostless_path, "{path}");
        }
        let root = HostNames {
            uid: "0".to_owned(),
            ..names()
        };
        assert_eq!(hostless("/dev/fd/0", &root), "/dev/fd/0");
        let bob = HostNames {
            user_home: "/home/bob".to_owned(),
            ..names()
        };
        assert_eq!(
            hostless("/tmp/c-1000/-home-bob-p", &bob),
            "/tmp/c-<uid>/-home-<user>-p"
        );
    }

    #[test]
    fn tallies_fds_by_kind_naming_a_socket_by_its_path_and_peer_where_peers_were_read() {
        let targets = owned(&[
            "anon_inode:[pidfd]",
            "anon_inode:[pidfd]",
            "pipe:[9]",
            "/dev/pts/4",
            "/home/alice/.local/state/x.log",
            "socket:[101]",
            "socket:[102]",
            "socket:[104]",
            "socket:[201]",
            "socket:[999]",
            "",
        ]);
        let tally = |table: &SocketTable| -> Vec<(String, u64)> {
            kinds_of(&targets, table, &names()).into_iter().collect()
        };
        let got = tally(&table());
        let kinds: Vec<&str> = got.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(
            kinds,
            [
                "(closed)",
                "/dev/pts",
                "pidfd",
                "pipe",
                "socket",
                "tcp listening",
                "unix <home>/run/bazhen.sock listening",
                "unix <home>/run/bazhen.sock → bazhen-hook",
                "unix @bazhen-abstract → bazhen-holder",
                "~/.local/state/x.log",
            ]
        );
        assert_eq!(
            got.iter().find(|(k, _)| k == "pidfd").map(|(_, n)| *n),
            Some(2)
        );
        let unread = SocketTable {
            peers: Err("ss not installed".to_owned()),
            ..table()
        };
        assert!(
            tally(&unread)
                .iter()
                .any(|(k, _)| k == "unix <home>/run/bazhen.sock")
        );
    }
}
