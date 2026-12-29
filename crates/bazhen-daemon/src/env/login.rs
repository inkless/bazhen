//! What a new terminal of the person's would have, whoever started Bazhen and from where: the
//! variables a terminal app starts with, which the desktop session or a short list of the
//! starter's says, and then what the person's login shell makes of them.

use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use bazhen_client::layout::Reader;
use bazhen_host_guard::{Ended, Ran, run_answering, run_kept};
use bazhen_protocol::daemon::StartedInside;
use futures_util::future::join3;
use serde::{Deserialize, Serialize};
use tokio::process::Command;

use super::{Env, filter_env};
use crate::config::EnvRules;
use crate::env_frame;
use crate::env_sources::{session_of, shell_of};

/// The argument this program prints its environment with, for the login shell that runs it.
pub(crate) const PRINT_ARG: &str = "--environment";

/// Set while a login shell is asked, so a line of an rc file can be skipped then.
const ASKING: &str = "BAZHEN_ENV_CAPTURE";
/// The program the login shell runs, and what it prints before and after the environment.
const PRINTER: &str = "BAZHEN_ENV_PRINTER";
const MARK: &str = "BAZHEN_ENV_MARK";

/// How long a login shell may take over its rc files.
pub(crate) const LIMIT: Duration = Duration::from_secs(10);
/// How long the session, or the system's account of the user, may take to answer.
const LOOKUP: Duration = Duration::from_secs(2);
/// The most of a login shell's output that is read: what its rc files print, and the environment.
const OUTPUT_MAX: usize = 16 * 1024 * 1024;

/// What a login can't do without: who the person is, and where their session's own things are.
const LOGIN: [&str; 6] = [
    "HOME",
    "USER",
    "LOGNAME",
    "XDG_RUNTIME_DIR",
    "DBUS_SESSION_BUS_ADDRESS",
    "__CF_USER_TEXT_ENCODING",
];
/// The person's own settings, which hold wherever they are logged in from. An agent, or a Bazhen
/// shell an agent used, may have changed them.
const PERSONS: [&str; 9] = [
    "LANG",
    "LANGUAGE",
    "TZ",
    "XDG_CONFIG_HOME",
    "XDG_CONFIG_DIRS",
    "XDG_DATA_HOME",
    "XDG_DATA_DIRS",
    "XDG_STATE_HOME",
    "XDG_CACHE_HOME",
];
/// Those of the desktop the starter is on. Over SSH they are that login's own, and end with it.
const DESKTOP: [&str; 7] = [
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "XAUTHORITY",
    "XDG_CURRENT_DESKTOP",
    "XDG_SESSION_DESKTOP",
    "XDG_SESSION_TYPE",
    "SSH_AUTH_SOCK",
];

/// The PATH a Mac's terminal apps start with, which its login files add to.
const MAC_PATH: &str = "/usr/bin:/bin:/usr/sbin:/sbin";
/// The one a Linux login starts with, where neither a session nor the starter may say it.
const LINUX_PATH: &str = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";

/// Where an environment was taken: inside what, and whether over an SSH login.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Whence {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) inside: Option<StartedInside>,
    #[serde(default)]
    pub(crate) ssh: bool,
}

/// What each harness sets for the commands it runs.
const AGENT_MARKS: [&str; 5] = [
    "BAZHEN_AGENT_ID",
    "CLAUDECODE",
    "CODEX_THREAD_ID",
    "OPENCODE_TERMINAL",
    "AI_AGENT",
];

impl Whence {
    /// Read from an environment before anything is removed from it.
    pub(crate) fn of(source: &Env) -> Self {
        let set = |name: &str| source.get(OsStr::new(name)).is_some_and(|v| !v.is_empty());
        let inside = if AGENT_MARKS.into_iter().any(set) {
            Some(StartedInside::Agent)
        } else if set("BAZHEN_TERMINAL_ID") {
            Some(StartedInside::Shell)
        } else {
            None
        };
        Self {
            inside,
            ssh: set("SSH_CONNECTION") || set("SSH_TTY"),
        }
    }

    /// Who reads what is said to whoever ran a command there.
    pub(crate) fn reader(self) -> Reader {
        match self.inside {
            Some(StartedInside::Agent) => Reader::Agent,
            Some(StartedInside::Shell) | None => Reader::Person,
        }
    }
}

/// `env` without what ends with the SSH login it was taken over, but for what the person passes
/// through by name.
pub(crate) fn outliving_login(env: Env, whence: Whence, rules: &EnvRules) -> Env {
    let ends = |name: &OsString| {
        let bytes = name.as_bytes();
        DESKTOP.iter().any(|n| n.as_bytes() == bytes)
            && !rules
                .passthrough
                .iter()
                .any(|rule| super::matches(bytes, rule))
    };
    env.into_iter()
        .filter(|(name, _)| !whence.ssh || !ends(name))
        .collect()
}

/// What the system says of the user, where the starter's word isn't taken.
#[derive(Clone, Default)]
struct Account {
    shell: Option<OsString>,
    tmp: Option<OsString>,
}

/// What a terminal app would start with: the desktop session's variables where one answers, what
/// the starter has of those on the lists here, and, over both, what the person passes through by
/// name. Of a starter inside an agent or a Bazhen shell, only what a login can't do without.
fn base(
    starter: &Env,
    whence: Whence,
    session: Option<Env>,
    account: Account,
    rules: &EnvRules,
    macos: bool,
) -> Env {
    let answered = session.is_some();
    let mut env = session.unwrap_or_default();
    for (name, value) in starter {
        let bytes = name.as_bytes();
        let listed = |list: &[&str]| list.iter().any(|n| n.as_bytes() == bytes);
        let persons = || {
            listed(&PERSONS)
                || bytes.starts_with(b"LC_")
                || bytes == b"TMPDIR"
                || (!whence.ssh && listed(&DESKTOP))
                || (!answered && !macos && bytes == b"PATH")
        };
        let passed = rules
            .passthrough
            .iter()
            .any(|rule| super::matches(bytes, rule));
        let fills = listed(&LOGIN) || (whence.inside.is_none() && persons());
        if passed || (fills && !env.contains_key(name)) {
            env.insert(name.clone(), value.clone());
        }
    }
    let path = if macos { MAC_PATH } else { LINUX_PATH };
    env.entry("PATH".into()).or_insert_with(|| path.into());
    if let Some(tmp) = account.tmp {
        env.entry("TMPDIR".into()).or_insert(tmp);
    }
    // A harness runs its commands in a shell of its choosing, and says that one.
    let said = starter.get(OsStr::new("SHELL")).cloned();
    let shell = if whence.inside.is_some() {
        account
            .shell
            .or_else(|| env.get(OsStr::new("SHELL")).cloned())
            .or(said)
    } else {
        said.or_else(|| env.get(OsStr::new("SHELL")).cloned())
            .or(account.shell)
    };
    if let Some(shell) = shell {
        env.insert("SHELL".into(), shell);
    }
    filter_env(&env, rules).env
}

/// What `argv` printed, run in the environment of the daemon, or none where it failed.
async fn printed(argv: &[&str]) -> Option<String> {
    let (program, words) = argv.split_first()?;
    let mut command = Command::new(program);
    command.args(words);
    match run_kept(command, LOOKUP).await {
        Ok(ran) if matches!(&ran.ended, Ended::Exited(status) if status.success()) => {
            Some(ran.text().0)
        }
        _ => None,
    }
}

/// What a terminal app would start with here and now, as [`base`] says, for one who started or
/// refreshed Bazhen with `starter`. The system is asked all of it at once.
pub(crate) async fn terminal_env(starter: &Env, whence: Whence, rules: &EnvRules) -> Env {
    let macos = cfg!(target_os = "macos");
    let session = async {
        if macos {
            let said = printed(&["/bin/launchctl", "getenv", "SSH_AUTH_SOCK"]).await;
            return said.as_deref().and_then(launchds);
        }
        let said = printed(&[
            "busctl",
            "--user",
            "--json=short",
            "get-property",
            "org.freedesktop.systemd1",
            "/org/freedesktop/systemd1",
            "org.freedesktop.systemd1.Manager",
            "Environment",
        ]);
        said.await.as_deref().and_then(session_of)
    };
    let shell = async {
        if whence.inside.is_none() && starter.contains_key(OsStr::new("SHELL")) {
            return None;
        }
        let uid = rustix::process::getuid().as_raw().to_string();
        let entry = if macos {
            printed(&["/usr/bin/id", "-P"]).await
        } else {
            printed(&["getent", "passwd", &uid]).await
        };
        entry.as_deref().and_then(shell_of)
    };
    let tmp = async {
        if !macos || whence.inside.is_none() {
            return None;
        }
        let dir = printed(&["/usr/bin/getconf", "DARWIN_USER_TEMP_DIR"]).await?;
        let dir = dir.trim_end();
        (!dir.is_empty()).then(|| dir.into())
    };
    let (session, shell, tmp) = join3(session, shell, tmp).await;
    let account = Account { shell, tmp };
    base(starter, whence, session, account, rules, macos)
}

/// What a Mac's terminal apps have of the session, from what launchd printed of `SSH_AUTH_SOCK`:
/// none unless that is a socket.
fn launchds(printed: &str) -> Option<Env> {
    use std::os::unix::fs::FileTypeExt as _;
    let path = Path::new(printed.trim_end_matches('\n'));
    let is_socket = path.is_absolute()
        && std::fs::metadata(path).is_ok_and(|found| found.file_type().is_socket());
    is_socket.then(|| Env::from([("SSH_AUTH_SOCK".into(), path.into())]))
}

/// Why a login shell gave no environment, by a fixed name: what `bazhen start` repeats of the log
/// is only ever one of these.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Failed {
    Unstarted,
    TimedOut,
    Unanswered,
}

impl Failed {
    pub(crate) const ALL: [Self; 3] = [Self::Unstarted, Self::TimedOut, Self::Unanswered];

    pub(crate) fn why(self) -> &'static str {
        match self {
            Self::Unstarted => "it couldn't be started",
            Self::TimedOut => "it didn't answer within 10 s",
            Self::Unanswered => "it ended without answering",
        }
    }
}

/// The environment `shell` has as a login shell over `env`, once its rc files have run, by having
/// it run `printer`. The shell is given no input, and `limit` to end in. The caller has no
/// terminal: a shell with job control would stop itself in that one's background.
pub(crate) async fn ask(
    shell: &str,
    env: &Env,
    printer: &Path,
    limit: Duration,
) -> Result<Env, Failed> {
    let mark = mark();
    let mut given = env.clone();
    // Its rc files choose by these as in the terminal a shell or an agent then gets.
    let mut ours: Vec<OsString> = Vec::new();
    for (name, value) in [("TERM", "xterm-256color"), ("COLORTERM", "truecolor")] {
        if !given.contains_key(OsStr::new(name)) {
            given.insert(name.into(), value.into());
            ours.push(name.into());
        }
    }
    for (name, value) in [
        (ASKING, OsStr::new("1")),
        (PRINTER, printer.as_os_str()),
        (MARK, OsStr::new(&mark)),
    ] {
        given.insert(name.into(), value.into());
        ours.push(name.into());
    }
    let home = env.get(OsStr::new("HOME")).map(PathBuf::from);
    let mut command = Command::new(shell);
    command
        // The same words in sh, bash, zsh and fish.
        .args(["-l", "-i", "-c", &format!("\"${PRINTER}\" {PRINT_ARG}")])
        .env_clear()
        .envs(&given)
        .current_dir(
            home.filter(|home| home.is_dir())
                .unwrap_or_else(|| "/".into()),
        );
    // A program its rc files leave in the background is left alone, as a terminal leaves it.
    let mut whole = env_frame::Whole::new(mark.as_bytes());
    let answered = |out: &[u8]| whole.is_in(out);
    let Ok(ran) = run_answering(command, OUTPUT_MAX, limit, answered).await else {
        return Err(Failed::TimedOut);
    };
    let Some(mut answered) = env_frame::read(ran.stdout(), mark.as_bytes()) else {
        return Err(failed(&ran));
    };
    for name in ours {
        answered.remove(&name);
    }
    Ok(answered)
}

fn failed(ran: &Ran) -> Failed {
    match ran.ended {
        Ended::Unstarted(_) => Failed::Unstarted,
        Ended::TimedOut => Failed::TimedOut,
        Ended::Exited(_) | Ended::Unwaited(_) => Failed::Unanswered,
    }
}

/// What no rc file prints by chance.
fn mark() -> String {
    let mut bytes = [0; 16];
    let read = std::fs::File::open("/dev/urandom")
        .and_then(|mut from| std::io::Read::read_exact(&mut from, &mut bytes));
    if read.is_err() {
        bytes = jiff::Timestamp::now().as_nanosecond().to_le_bytes();
    }
    format!("{:032x}", u128::from_le_bytes(bytes))
}

/// Prints this process's environment as [`ask`] reads it, for the shell it runs.
pub(crate) fn print(
    env: impl Iterator<Item = (OsString, OsString)>,
    out: &mut dyn std::io::Write,
) -> std::io::Result<()> {
    let (marks, env): (Vec<_>, Vec<_>) = env.partition(|(name, _)| name == MARK);
    let mark = marks.into_iter().next().unwrap_or_default().1;
    out.write_all(&env_frame::framed(mark.as_bytes(), env.into_iter()))?;
    out.flush()
}

#[cfg(test)]
mod tests {
    use std::os::unix::ffi::OsStringExt as _;

    use super::*;
    use crate::testing::{TempDir, runtime};

    fn env(pairs: &[(&str, &str)]) -> Env {
        pairs
            .iter()
            .map(|(n, v)| (OsString::from(n), OsString::from(v)))
            .collect()
    }

    /// An agent's environment, with settings of its own beside the person's.
    const AGENTS: [(&str, &str); 9] = [
        ("HOME", "/home/u"),
        ("PATH", "/agent/bin"),
        ("SHELL", "/bin/agents-shell"),
        ("CLAUDECODE", "1"),
        ("GIT_EDITOR", "true"),
        ("ANTHROPIC_BASE_URL", "agents"),
        ("SOME_NEXT_HARNESS", "1"),
        ("LC_TIME", "nl_NL.UTF-8"),
        ("TMPDIR", "/tmp/agents"),
    ];

    const AGENT: Whence = Whence {
        inside: Some(StartedInside::Agent),
        ssh: false,
    };
    const IN_SHELL: Whence = Whence {
        inside: Some(StartedInside::Shell),
        ssh: false,
    };
    const PLAIN: Whence = Whence {
        inside: None,
        ssh: false,
    };

    /// On Linux, with no rules, and an account that says nothing.
    fn based(starter: &Env, whence: Whence, session: Option<Env>) -> Env {
        base(
            starter,
            whence,
            session,
            Account::default(),
            &EnvRules::default(),
            false,
        )
    }

    #[test]
    fn takes_of_an_agents_environment_only_what_names_the_person_and_their_session() {
        let account = Account {
            shell: Some("/usr/bin/fish".into()),
            tmp: None,
        };
        let session = env(&[("PATH", "/usr/bin"), ("SHELL", "/bin/bash"), ("OWN", "1")]);
        let rules = EnvRules::default();
        assert_eq!(
            base(&env(&AGENTS), AGENT, Some(session), account, &rules, false),
            env(&[
                ("HOME", "/home/u"),
                ("OWN", "1"),
                ("PATH", "/usr/bin"),
                ("SHELL", "/usr/bin/fish"),
            ])
        );
    }

    #[test]
    fn takes_the_persons_own_settings_from_their_terminal_but_not_from_an_agent_or_a_bazhen_shell()
    {
        let needed = [("HOME", "/home/u"), ("XDG_RUNTIME_DIR", "/run/user/1000")];
        let settings = [
            ("LANG", "C"),
            ("LC_ALL", "C"),
            ("TZ", "UTC"),
            ("XDG_CONFIG_HOME", "/tmp/c"),
            ("DISPLAY", ":0"),
            ("PATH", "/starters/bin"),
            ("TMPDIR", "/tmp/t"),
        ];
        let starter: Env = env(&needed).into_iter().chain(env(&settings)).collect();
        let mut least = env(&needed);
        least.insert("PATH".into(), LINUX_PATH.into());
        assert_eq!(
            [
                based(&starter, PLAIN, None),
                based(&starter, AGENT, None),
                based(&starter, IN_SHELL, None),
            ],
            [starter.clone(), least.clone(), least]
        );
    }

    #[test]
    fn takes_the_starters_shell_only_from_outside_an_agent_and_a_bazhen_shell() {
        let shell = |whence| {
            let account = Account {
                shell: Some("/usr/bin/fish".into()),
                tmp: None,
            };
            let starter = env(&[("SHELL", "/usr/bin/zsh")]);
            let rules = EnvRules::default();
            base(&starter, whence, None, account, &rules, false).remove(OsStr::new("SHELL"))
        };
        assert_eq!(
            [shell(PLAIN), shell(AGENT), shell(IN_SHELL)],
            ["/usr/bin/zsh", "/usr/bin/fish", "/usr/bin/fish"].map(|s| Some(s.into()))
        );
    }

    #[test]
    fn keeps_nothing_that_ends_with_the_ssh_login_bazhen_was_started_over() {
        let login = env(&[
            ("HOME", "/home/u"),
            ("SSH_AUTH_SOCK", "/tmp/forwarded"),
            ("SSH_CONNECTION", "192.0.2.1 50000 192.0.2.2 22"),
            ("SSH_TTY", "/dev/pts/0"),
            ("DISPLAY", "localhost:10.0"),
        ]);
        let ssh = Whence::of(&login);
        let desktop = env(&[("SSH_AUTH_SOCK", "/run/agent"), ("DISPLAY", ":0")]);
        assert_eq!(
            [
                based(&login, ssh, None),
                based(&login, ssh, Some(desktop.clone())),
            ],
            [Env::new(), desktop].map(|mut session| {
                session.insert("HOME".into(), "/home/u".into());
                session.insert("PATH".into(), LINUX_PATH.into());
                session
            })
        );
        let at_the_desk = env(&[
            ("SSH_AUTH_SOCK", "/run/agent"),
            ("DISPLAY", ":0"),
            ("PATH", "/bin"),
        ]);
        assert_eq!(based(&at_the_desk, PLAIN, None), at_the_desk);
    }

    #[test]
    fn takes_what_the_person_passes_through_by_name_and_nothing_they_deny() {
        let rules = EnvRules {
            passthrough: vec!["MY_*".to_owned(), "SSH_AUTH_SOCK".to_owned()],
            deny: vec!["MY_SECRET".to_owned(), "LANG".to_owned()],
        };
        let starter = env(&[
            ("MY_SECRET", "s"),
            ("MY_TOKEN", "t"),
            ("LANG", "C"),
            ("SSH_TTY", "/dev/pts/0"),
            ("SSH_AUTH_SOCK", "/tmp/forwarded"),
        ]);
        let passed = |session: Env| {
            let whence = Whence::of(&starter);
            base(
                &starter,
                whence,
                Some(session),
                Account::default(),
                &rules,
                false,
            )
        };
        let expected = env(&[
            ("MY_TOKEN", "t"),
            ("PATH", "/bin"),
            ("SSH_AUTH_SOCK", "/tmp/forwarded"),
        ]);
        let session = [
            ("PATH", "/bin"),
            ("SSH_AUTH_SOCK", "/run/desk"),
            ("MY_TOKEN", "old"),
        ];
        assert_eq!(
            [passed(env(&session[..1])), passed(env(&session))],
            [expected.clone(), expected]
        );
    }

    #[test]
    fn starts_on_a_mac_from_the_systems_path_and_temporary_directory() {
        let account = Account {
            shell: None,
            tmp: Some("/var/folders/x/T/".into()),
        };
        let rules = EnvRules::default();
        let mac = base(&env(&AGENTS), AGENT, None, account, &rules, true);
        assert_eq!(
            ["PATH", "TMPDIR"].map(|name| mac.get(OsStr::new(name)).cloned()),
            [MAC_PATH, "/var/folders/x/T/"].map(|v| Some(v.into()))
        );
    }

    #[test]
    fn takes_the_ssh_agent_a_mac_s_launchd_names_only_where_it_is_a_socket() {
        let dir = TempDir::new("launchd");
        let socket = dir.path().join("listeners");
        let _listens = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        let file = dir.path().join("file");
        std::fs::write(&file, "").unwrap();
        let path = |of: &Path| of.to_str().unwrap().to_owned();
        let said = [
            path(&socket) + "\n",
            path(&file) + "\n",
            path(&dir.path().join("gone")),
            "listeners\n".to_owned(),
            String::new(),
        ];
        let from_launchd = env(&[("SSH_AUTH_SOCK", &path(&socket))]);
        assert_eq!(
            said.map(|said| launchds(&said)),
            [Some(from_launchd.clone()), None, None, None, None]
        );
        let forwarded = env(&[("SSH_AUTH_SOCK", "/tmp/forwarded")]);
        let rules = EnvRules::default();
        let mac = base(
            &forwarded,
            PLAIN,
            Some(from_launchd.clone()),
            Account::default(),
            &rules,
            true,
        );
        assert_eq!(
            mac.get(OsStr::new("SSH_AUTH_SOCK")),
            from_launchd.get(OsStr::new("SSH_AUTH_SOCK"))
        );
    }

    #[test]
    fn tells_an_agent_from_a_bazhen_shell_from_a_terminal_of_the_persons() {
        let inside = |pairs: &[(&str, &str)]| Whence::of(&env(pairs)).inside;
        assert_eq!(
            [
                inside(&[("CLAUDECODE", "1"), ("BAZHEN_TERMINAL_ID", "term_x")]),
                inside(&[("CODEX_THREAD_ID", "t")]),
                inside(&[("OPENCODE_TERMINAL", "1")]),
                inside(&[("BAZHEN_TERMINAL_ID", "term_x"), ("BAZHEN_AGENT_ID", "")]),
                inside(&[("HOME", "/h")]),
            ],
            [
                Some(StartedInside::Agent),
                Some(StartedInside::Agent),
                Some(StartedInside::Agent),
                Some(StartedInside::Shell),
                None
            ]
        );
    }

    #[test]
    fn reads_the_session_busctl_prints_and_nothing_else() {
        assert_eq!(
            session_of(r#"{"type":"as","data":["A=b=c","PATH=/bin","broken"]}"#),
            Some(env(&[("A", "b=c"), ("PATH", "/bin")]))
        );
        for none in ["", "[]", r#"{"type":"as","data":[]}"#, "Failed to connect"] {
            assert_eq!(session_of(none), None, "{none}");
        }
    }

    #[test]
    fn reads_the_shell_of_a_users_entry_as_linux_and_a_mac_print_it() {
        let linux = "u:x:1000:1000:U,,,:/home/u:/usr/bin/fish\n";
        let mac = "u:********:501:20::0:0:U:/Users/u:/bin/zsh\n";
        assert_eq!(
            [linux, mac, "", "u:x:1000:1000::/home/u:\n"].map(shell_of),
            [
                Some("/usr/bin/fish".into()),
                Some("/bin/zsh".into()),
                None,
                None
            ]
        );
    }

    #[test]
    fn reads_back_what_it_prints_amid_an_rc_files_chatter() {
        let odd = [
            ("LINES", "one\ntwo=2\n"),
            ("EMPTY", ""),
            ("HOLDS_THE_MARK", "abc"),
        ];
        let mut out = b"welcome\n\0".to_vec();
        let given = env(&odd)
            .into_iter()
            .chain([(MARK.into(), "abc".into()), ("RAW".into(), raw())]);
        print(given, &mut out).unwrap();
        out.extend_from_slice(b"\nbye\0abc\0");
        let mut expected = env(&odd);
        expected.insert("RAW".into(), raw());
        assert_eq!(env_frame::read(&out, b"abc"), Some(expected));
    }

    fn raw() -> OsString {
        OsString::from_vec(b"\xff=\xfe".to_vec())
    }

    #[test]
    fn has_no_answer_where_a_mark_is_missing() {
        let mut out = Vec::new();
        print(
            [(MARK.into(), "abc".into()), ("A".into(), "1".into())].into_iter(),
            &mut out,
        )
        .unwrap();
        let cut = &out[..out.len() - 1];
        assert_eq!(
            [
                env_frame::read(cut, b"abc"),
                env_frame::read(&out, b"abd"),
                env_frame::read(b"", b"abc")
            ],
            [None, None, None]
        );
    }

    /// `/bin/sh` asked with `profile` as its login file, and a stand-in for the printer.
    fn asked(profile: &str, limit: Duration) -> Result<Env, Failed> {
        use std::os::unix::fs::PermissionsExt as _;
        let home = TempDir::new("login");
        std::fs::write(home.path().join(".profile"), profile).unwrap();
        let printer = home.path().join("printer");
        std::fs::write(
            &printer,
            format!(
                "#!/bin/sh\n[ \"$1\" = {PRINT_ARG} ] || exit 1\n\
                 printf '\\0%s\\0' \"${MARK}\"\nenv -0\nprintf '\\0%s\\0' \"${MARK}\"\n"
            ),
        )
        .unwrap();
        std::fs::set_permissions(&printer, std::fs::Permissions::from_mode(0o755)).unwrap();
        let given = env(&[
            ("HOME", home.path().to_str().unwrap()),
            ("PATH", "/usr/bin:/bin"),
        ]);
        runtime().block_on(ask("/bin/sh", &given, &printer, limit))
    }

    #[test]
    fn gives_what_the_login_files_set_and_nothing_it_was_asked_with() {
        let profile = format!(
            "echo hello\nexport FROM_RC=\"$TERM $COLORTERM ${ASKING}\"\nexport PATH=/rc:$PATH\n"
        );
        let got = asked(&profile, Duration::from_secs(30)).unwrap();
        let of = |name: &str| got.get(OsStr::new(name)).and_then(|v| v.to_str());
        // The system's own login files may add more, and set the PATH.
        assert_eq!(
            (
                of("FROM_RC"),
                of("PATH").map(|path| path.starts_with("/rc:")),
                ["TERM", "COLORTERM", ASKING, PRINTER, MARK].map(of),
            ),
            (Some("xterm-256color truecolor 1"), Some(true), [None; 5])
        );
    }

    /// The lines docs/configuration.md tells people to guard tmux with, word for word: keep the two the same.
    #[test]
    fn answers_past_each_line_the_readme_guards_tmux_with() {
        for guard in [
            r#"[ -z "$BAZHEN_ENV_CAPTURE" ] && exec tmux"#,
            r#"[ -z "$TMUX$BAZHEN_AGENT_ID$BAZHEN_ENV_CAPTURE" ] && exec tmux"#,
        ] {
            // Where it doesn't hold, the shell is gone before it answers, as with tmux.
            let line = guard.replace("tmux", "true");
            let got = asked(&format!("{line}\nexport PAST=1\n"), Duration::from_secs(30));
            let past = got.map(|env| env.contains_key(OsStr::new("PAST")));
            assert_eq!(past, Ok(true), "{guard}");
        }
    }

    /// The program ends once its `held` file is gone, or after some six seconds, so that a run that
    /// waited for it shows. The test sees it end before it asserts anything.
    #[test]
    fn answers_as_the_shell_ends_though_a_program_holds_its_output() {
        let dir = TempDir::new("holds");
        let (held, over) = (dir.path().join("held"), dir.path().join("over"));
        std::fs::write(&held, "").unwrap();
        let profile = format!(
            "(n=0; while [ -e '{}' ] && [ $n -lt 60 ]; do sleep 0.1; n=$((n+1)); done; echo > '{}') &\n",
            held.display(),
            over.display()
        );
        let got = asked(&profile, Duration::from_secs(30));
        let before = over.exists();
        std::fs::remove_file(&held).unwrap();
        for _ in 0..100 {
            if over.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let seen = (got.is_ok(), before, over.exists());
        assert_eq!(seen, (true, false, true), "{got:?}");
    }

    #[test]
    fn gives_up_on_login_files_that_hang_and_says_so_of_ones_that_never_reach_the_answer() {
        let began = std::time::Instant::now();
        let hung = asked("sleep 60\n", Duration::from_secs(1));
        let took = began.elapsed();
        assert_eq!(
            (hung, asked("exec true\n", Duration::from_secs(30))),
            (Err(Failed::TimedOut), Err(Failed::Unanswered))
        );
        assert!(took < Duration::from_secs(20), "{took:?}");
        let (none, printer) = (Env::new(), Path::new("/nowhere/printer"));
        let missing = ask("/nowhere/sh", &none, printer, Duration::from_secs(30));
        assert_eq!(runtime().block_on(missing), Err(Failed::Unstarted));
    }
}
