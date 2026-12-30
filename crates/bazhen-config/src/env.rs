//! The environment agents and shells get: what a new terminal of the person's would have, minus
//! what no agent may inherit. And what the daemon itself is given of the one `bazhen start` ran in,
//! plus Bazhen's own settings.

pub mod login;

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use bazhen_harness::BoxFuture;
use bazhen_protocol::daemon::StartedInside;
use bazhen_protocol::record::Record;
use serde::{Deserialize, Serialize};

pub use crate::config::EnvRules;
use crate::starting::Step;
use login::{Failed, Whence};

/// What an agent must not inherit. Everything else of the person's own environment is kept.
/// Harness session variables are listed by name, so the user's own harness configuration
/// passes through. A trailing `*` matches a prefix.
pub(crate) const ENV_DENYLIST: &[&str] = &[
    // Bazhen and tmux: Bazhen sets its own afresh for each agent.
    "BAZHEN_*",
    "TMUX",
    "TMUX_PANE",
    // Harness sessions: a nested harness would believe it runs inside its parent, or send its
    // messages to the parent's socket.
    "CLAUDECODE",
    "CLAUDE_CODE_SESSION_ID",
    "CLAUDE_CODE_ENTRYPOINT",
    "CLAUDE_CODE_CHILD_SESSION",
    "CLAUDE_CODE_MESSAGING_SOCKET",
    "CLAUDE_CODE_MESSAGING_TOKEN",
    "CLAUDE_PID",
    "CLAUDE_CODE_SESSION_ATTENDED",
    "CLAUDE_CODE_EXECPATH",
    "CLAUDE_ENV_FILE",
    "CLAUDE_PROJECT_DIR",
    "CLAUDE_EFFORT",
    "CLAUDE_CODE_CHILD_NOTES_DIR",
    "CLAUDE_CODE_STARTER_READS_FOLDER_SETTINGS",
    "CLAUDE_CODE_PERSONS_COREDUMP_FILTER",
    "AI_AGENT",
    "CODEX_THREAD_ID",
    "CODEX_SANDBOX",
    "CODEX_SANDBOX_NETWORK_DISABLED",
    "OPENCODE_TERMINAL",
    // Terminal presentation: tmux sets its own, and a foreign value cost Codex its true colour.
    "TERM",
    "TERMINFO",
    "TERM_PROGRAM*",
    "TERM_SESSION_ID",
    "COLORTERM",
    "FORCE_COLOR",
    "NO_COLOR",
    "ITERM_*",
    "KITTY_*",
    "WEZTERM_*",
    "VSCODE_*",
    // The login the daemon was started over, not where the person is: Claude Code copies to the
    // machine's own clipboard only without them. SSH_AUTH_SOCK is the user's agent, and stays.
    "SSH_CONNECTION",
    "SSH_CLIENT",
    "SSH_TTY",
    // Shell internals.
    "PWD",
    "OLDPWD",
    "SHLVL",
    "_",
];

/// What `bazhen start` tells the daemon: when it ran, inside what, and how many variables it
/// removed per rule; never values.
const HANDOFF: &str = "BAZHEN_CAPTURE";

/// What Bazhen sets for each agent: started from inside one, the daemon must not carry it.
const PER_AGENT: [&str; 3] = ["BAZHEN_AGENT_ID", "BAZHEN_AGENT_AUTH_FILE", "BAZHEN_SOCKET"];

/// Where a home, its socket and the lock beside that are, but for `BAZHEN_*`.
const HOMES: &[&str] = &[
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_STATE_HOME",
    "XDG_CACHE_HOME",
    "XDG_RUNTIME_DIR",
    #[cfg(target_os = "macos")]
    "TMPDIR",
];

/// An environment, by name. A name or value needn't be UTF-8; each is passed on as it came.
pub type Env = BTreeMap<OsString, OsString>;

/// How many variables each denying rule removed, each rule where it first removed one, as a
/// JavaScript object keeps its keys.
pub(crate) type Removed = Vec<(String, u64)>;

fn tally(removed: &mut Removed, rule: &str, count: u64) {
    match removed.iter_mut().find(|(seen, _)| seen == rule) {
        Some((_, total)) => *total += count,
        None => removed.push((rule.to_owned(), count)),
    }
}

/// What filtering kept, and how many variables each denying rule removed.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Filtered {
    pub env: Env,
    pub removed: Removed,
}

/// By name alone: a value may be a secret.
impl std::fmt::Debug for Filtered {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Filtered")
            .field("env", &self.env.keys().collect::<Vec<_>>())
            .field("removed", &self.removed)
            .finish()
    }
}

fn matches(name: &[u8], pattern: &str) -> bool {
    pattern.strip_suffix('*').map_or_else(
        || name == pattern.as_bytes(),
        |prefix| name.starts_with(prefix.as_bytes()),
    )
}

/// The rule that removes `name`: the user's denial first, then the denylist unless the user lets
/// it through.
fn denying<'a>(name: &[u8], rules: &'a EnvRules) -> Option<&'a str> {
    let user = |list: &'a [String]| list.iter().map(String::as_str).find(|p| matches(name, p));
    user(&rules.deny).or_else(|| match user(&rules.passthrough) {
        Some(_) => None,
        None => ENV_DENYLIST.iter().copied().find(|p| matches(name, p)),
    })
}

/// `source` without what no agent may inherit, by the denylist and the user's rules, counting
/// the removals in the order `source` lists its variables.
pub(crate) fn filter_env<'a>(
    source: impl IntoIterator<Item = (&'a OsString, &'a OsString)>,
    rules: &EnvRules,
) -> Filtered {
    let mut filtered = Filtered::default();
    for (name, value) in source {
        match denying(name.as_encoded_bytes(), rules) {
            None => {
                filtered.env.insert(name.clone(), value.clone());
            }
            Some(rule) => tally(&mut filtered.removed, rule, 1),
        }
    }
    filtered
}

/// The record `hand_off` leaves the daemon, and the only one `capture` takes.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Handoff {
    at: String,
    removed: Record<u64>,
    whence: Whence,
    /// Why the login shell `bazhen start --login-env` asked gave no answer, so the daemon doesn't
    /// wait for it as long again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    failed: Option<Failed>,
}

/// The environment `bazhen start` gives the daemon: the user's, minus what no agent may inherit,
/// plus Bazhen's own settings, which the daemon reads and strips again before any agent sees
/// them, and a record of what was removed. So the daemon never holds a parent harness's session
/// variables or messaging socket. `failed` is what became of a login shell already asked, if any.
pub fn hand_off(
    source: &Env,
    rules: &EnvRules,
    at: jiff::Timestamp,
    failed: Option<Failed>,
) -> Env {
    let Filtered { mut env, removed } = filter_env(source, rules);
    for (name, value) in source {
        let bytes = name.as_encoded_bytes();
        let per_agent = PER_AGENT.iter().any(|p| p.as_bytes() == bytes);
        if bytes.starts_with(b"BAZHEN_") && !per_agent {
            env.insert(name.clone(), value.clone());
        }
    }
    let record = Handoff {
        at: format!("{at:.3}"),
        removed: Record::new(removed),
        // A daemon that starts the next, as at a restart from the page, was itself handed what tells it.
        whence: handoff(source.get(OsStr::new(HANDOFF)))
            .map_or_else(|| Whence::of(source), |before| before.whence),
        failed,
    };
    // A record of strings and counts always serializes; were it ever not to, the daemon counts
    // only its own removals, as with no record.
    if let Ok(record) = serde_json::to_string(&record) {
        env.insert(HANDOFF.into(), record.into());
    }
    env
}

/// What terminals start with, how many variables each denying rule removed, for `bazhen
/// doctor`, and when it was captured.
#[derive(Clone, PartialEq, Eq)]
pub struct Capture {
    /// What agents start from.
    pub env: Env,
    /// What shells start from, which run their login files themselves.
    pub shells: Env,
    pub removed: Removed,
    pub at: String,
    /// The login shell asked for it; none for a daemon run in the foreground.
    pub asked: Option<LoginShell>,
    /// What the login shell is asked over when the person has Bazhen look again.
    pub starter: Starter,
}

/// The environment Bazhen was started in, less what no agent may inherit, and where that was.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Starter {
    pub env: Env,
    pub whence: Whence,
}

/// By name alone: a value may be a secret.
impl std::fmt::Debug for Starter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Starter")
            .field("env", &self.env.keys().collect::<Vec<_>>())
            .field("whence", &self.whence)
            .finish()
    }
}

/// A login shell asked for the environment of a new terminal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginShell {
    pub shell: String,
    pub fallback: Option<Fallback>,
}

/// Why agents get the environment Bazhen was started in, and what that was inside.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fallback {
    pub why: Failed,
    pub inside: Option<StartedInside>,
}

/// What begins the daemon's line in its log about a login shell that gave no environment.
const FELL_BACK: &str = "bazhen: the login shell gave no environment: ";

impl Fallback {
    /// What `bazhen start` and the log say of it, by fixed words alone.
    pub fn text(self) -> String {
        let whose = match self.inside {
            Some(StartedInside::Agent) => "the environment of the agent it was started in",
            Some(StartedInside::Shell) => "the environment of the Bazhen shell it was started in",
            None => "the environment it was started in",
        };
        format!("{}, so agents get {whose}", self.why.why())
    }

    /// What whoever ran `bazhen start` can do about it. An agent is given no command: it does what it
    /// reads, and the person's Bazhen isn't its to stop.
    pub fn advice(self) -> &'static str {
        match self.inside {
            Some(StartedInside::Agent) => {
                "Once it answers, Bazhen has to be restarted. Only the person can do that: ask them."
            }
            Some(StartedInside::Shell) | None => {
                "Once it answers, restart Bazhen in a new terminal of yours: `bazhen restart`. \
                 Agents and shells keep running."
            }
        }
    }

    /// The daemon's line of it in its log.
    pub fn logged(self) -> String {
        format!("{FELL_BACK}{}", self.text())
    }

    /// The one `log` tells of last, if any: only a whole line it could have written counts.
    pub fn last_in(log: &str) -> Option<Self> {
        let insides = [None, Some(StartedInside::Agent), Some(StartedInside::Shell)];
        log.lines().rev().find_map(|line| {
            let said = line.strip_prefix(FELL_BACK)?;
            Failed::ALL
                .into_iter()
                .flat_map(|why| insides.map(|inside| Self { why, inside }))
                .find(|fallback| fallback.text() == said)
        })
    }
}

/// By name alone: a value may be a secret.
impl std::fmt::Debug for Capture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Capture")
            .field("env", &self.env.keys().collect::<Vec<_>>())
            .field("shells", &self.shells.keys().collect::<Vec<_>>())
            .field("removed", &self.removed)
            .field("at", &self.at)
            .field("asked", &self.asked)
            .field("starter", &self.starter)
            .finish()
    }
}

/// An environment as terminals can take it: what no agent may inherit removed, and, left out and
/// named in `refused`, what no process's environment can carry. A name
/// that is empty or holds `=` or a NUL, a value that holds a NUL, or a name a holder refuses would
/// fail every terminal and agent started after.
#[derive(Clone, PartialEq, Eq)]
pub struct Refreshed {
    pub filtered: Filtered,
    pub refused: Vec<String>,
}

/// By name alone: a value may be a secret.
impl std::fmt::Debug for Refreshed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Refreshed")
            .field("filtered", &self.filtered)
            .field("refused", &self.refused)
            .finish()
    }
}

/// `given`, as [`Refreshed`] says, in the order it lists its variables.
pub fn refreshed(given: &[(String, String)], rules: &EnvRules) -> Refreshed {
    let mut refused = Vec::new();
    let mut passed = Vec::with_capacity(given.len());
    for (name, value) in given {
        let carries = !name.is_empty()
            && !name.contains(['=', '\0'])
            && !value.contains('\0')
            && !bazhen_holder_proto::body::RESERVED_ENV_NAMES.contains(&name.as_str());
        if carries {
            passed.push((OsString::from(name), OsString::from(value)));
        } else {
            refused.push(name.clone());
        }
    }
    Refreshed {
        filtered: filter_env(passed.iter().map(|(n, v)| (n, v)), rules),
        refused,
    }
}

/// A rule as the config takes one: a variable's name, or a prefix of one ending in `*`.
fn is_rule(rule: &str) -> bool {
    let name = rule.strip_suffix('*').unwrap_or(rule);
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// What `bazhen start` said it removed, when it is the record `hand_off` writes and nothing else,
/// its rules in the order it wrote them.
fn handoff(raw: Option<&OsString>) -> Option<Handoff> {
    let record: Handoff = serde_json::from_str(raw?.to_str()?).ok()?;
    record.at.parse::<jiff::Timestamp>().ok()?;
    let rules = record.removed.entries();
    rules
        .iter()
        .all(|(rule, _)| is_rule(rule))
        .then_some(record)
}

/// The variable `bazhen start` left its record in, of `source`.
fn left(source: &[(OsString, OsString)]) -> Option<&OsString> {
    source
        .iter()
        .find(|(name, _)| name == HANDOFF)
        .map(|(_, value)| value)
}

/// What agents and shells get from this start on. A daemon `bazhen start` detached asks the login
/// shell, and falls back on the environment it was started in where that fails. One run in the
/// foreground keeps what it was given.
pub async fn at_start(
    source: &[(OsString, OsString)],
    rules: &EnvRules,
    asks: &dyn Asks,
) -> Capture {
    let started = capture(source, rules, jiff::Timestamp::now());
    let Some(Handoff { whence, failed, .. }) = handoff(left(source)) else {
        return started;
    };
    Step::Environment.begins();
    let Answered { shell, base, env } = match failed {
        None => asks.ask(&started.env, whence, rules).await,
        Some(why) => {
            let Terminal { shell, base } = asks.terminal(&started.env, whence, rules).await;
            Answered {
                shell,
                base,
                env: Err(why),
            }
        }
    };
    match env {
        Ok(answered) => Capture {
            env: answered.filtered.env,
            shells: base,
            removed: answered.filtered.removed,
            at: format!("{:.3}", jiff::Timestamp::now()),
            asked: Some(LoginShell {
                shell,
                fallback: None,
            }),
            starter: started.starter,
        },
        Err(why) => {
            let fallback = Fallback {
                why,
                inside: whence.inside,
            };
            tracing::warn!("{}", fallback.logged());
            Capture {
                asked: Some(LoginShell {
                    shell,
                    fallback: Some(fallback),
                }),
                shells: base,
                env: login::outliving_login(started.env, whence, rules),
                ..started
            }
        }
    }
}

/// What `bazhen start --login-env` goes by: the environment it was run in, with what says where
/// Bazhen's home is, and how the daemon itself is set, as the person's login shell has them.
pub struct OnLogin {
    pub env: Env,
    pub shell: String,
    /// Why the shell gave none, so all of `env` is the starter's.
    pub failed: Option<Failed>,
}

/// By name alone: a value may be a secret.
impl std::fmt::Debug for OnLogin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OnLogin")
            .field("env", &self.env.keys().collect::<Vec<_>>())
            .field("shell", &self.shell)
            .field("failed", &self.failed)
            .finish()
    }
}

/// Whether the daemon reads `name` for itself: where its home is, or a setting of its own.
fn is_daemons(name: &OsStr) -> bool {
    let bazhens = name.as_encoded_bytes().starts_with(b"BAZHEN_");
    (bazhens && !PER_AGENT.iter().any(|own| name == *own)) || HOMES.iter().any(|home| name == *home)
}

/// What a login shell asked for the desktop app is given of the starter's: Bazhen's own settings too.
pub(crate) fn rules_on_login() -> EnvRules {
    let own = |names: &[&str]| names.iter().map(|&name| name.to_owned()).collect();
    EnvRules {
        deny: own(&PER_AGENT),
        passthrough: own(&["BAZHEN_*"]),
    }
}

/// `starter` as a terminal of the person's would have started Bazhen from, so that both find one
/// home. `config.toml`, which is in that home, has no say yet in what the shell is given.
pub async fn on_login(starter: Env, asks: &dyn Asks) -> OnLogin {
    let rules = rules_on_login();
    let Answered { shell, env, .. } = asks.ask(&starter, Whence::of(&starter), &rules).await;
    match env {
        Ok(answered) => {
            let kept = starter.into_iter().filter(|(name, _)| !is_daemons(name));
            let answered = answered.filtered.env.into_iter();
            OnLogin {
                env: kept
                    .chain(answered.filter(|(name, _)| is_daemons(name)))
                    .collect(),
                shell,
                failed: None,
            }
        }
        Err(why) => OnLogin {
            env: starter,
            shell,
            failed: Some(why),
        },
    }
}

/// The person's login shell, and what a terminal app starts it with.
pub struct Terminal {
    pub(crate) shell: String,
    pub(crate) base: Env,
}

/// The environment by name alone: a value may be a secret of the user's.
impl std::fmt::Debug for Terminal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Terminal")
            .field("shell", &self.shell)
            .field("base", &self.base.keys().collect::<Vec<_>>())
            .finish()
    }
}

/// What the person's login shell was asked with, and what it answered.
pub struct Answered {
    pub shell: String,
    /// What a terminal app starts with, which a shell is given to run its login files over.
    pub base: Env,
    /// Less what no process's environment can carry.
    pub env: Result<Refreshed, Failed>,
}

/// The environment by name alone, as [`Terminal`]'s.
impl std::fmt::Debug for Answered {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Answered")
            .field("shell", &self.shell)
            .field("base", &self.base.keys().collect::<Vec<_>>())
            .field("env", &self.env)
            .finish()
    }
}

/// Asks the person's login shell what environment a new terminal of theirs has.
pub trait Asks: Send + Sync {
    /// For whoever ran `bazhen start` or `bazhen env refresh` in `starter`, taken `whence`.
    fn ask<'a>(
        &'a self,
        starter: &'a Env,
        whence: Whence,
        rules: &'a EnvRules,
    ) -> BoxFuture<'a, Answered>;

    /// The program the shell is to run, where it isn't there, so that no shell can answer.
    fn missing(&self) -> Option<PathBuf> {
        None
    }

    /// What it would be asked with, asking nothing.
    fn terminal<'a>(
        &'a self,
        starter: &'a Env,
        whence: Whence,
        rules: &'a EnvRules,
    ) -> BoxFuture<'a, Terminal>;
}

/// This machine's login shell, which runs the daemon's own program to print what it has.
#[derive(Debug)]
pub struct Here {
    /// The program as it was started, whose folder may be gone by the time a shell is asked again.
    started: PathBuf,
    /// The copy of it that is kept, once it is made.
    kept: OnceLock<PathBuf>,
}

impl Here {
    pub fn new(started: PathBuf) -> Self {
        Self {
            started,
            kept: OnceLock::new(),
        }
    }

    /// Has each shell asked from now on run `copy`.
    pub fn run_kept(&self, copy: PathBuf) {
        // A start keeps one copy.
        let _ = self.kept.set(copy);
    }

    fn printer(&self) -> &Path {
        self.kept.get().unwrap_or(&self.started)
    }
}

impl Asks for Here {
    fn missing(&self) -> Option<PathBuf> {
        let printer = self.printer();
        (!printer.is_file()).then(|| printer.to_owned())
    }

    fn ask<'a>(
        &'a self,
        starter: &'a Env,
        whence: Whence,
        rules: &'a EnvRules,
    ) -> BoxFuture<'a, Answered> {
        Box::pin(async move {
            let Terminal { shell, base } = self.terminal(starter, whence, rules).await;
            let answered = login::ask(&shell, &base, self.printer(), login::LIMIT).await;
            Answered {
                shell,
                base,
                env: answered.map(|env| refreshed(&text(env), rules)),
            }
        })
    }

    fn terminal<'a>(
        &'a self,
        starter: &'a Env,
        whence: Whence,
        rules: &'a EnvRules,
    ) -> BoxFuture<'a, Terminal> {
        Box::pin(async move {
            let base = login::terminal_env(starter, whence, rules).await;
            Terminal {
                shell: crate::env::login_shell(&base),
                base,
            }
        })
    }
}

/// The variables of `env` that are text, which is all a holder takes.
pub(crate) fn text(env: Env) -> Vec<(String, String)> {
    env.into_iter()
        .filter_map(|(n, v)| Some((n.into_string().ok()?, v.into_string().ok()?)))
        .collect()
}

/// The capture of what the daemon was given, counting what `bazhen start` removed before it
/// existed.
/// `source` is the environment in the order the process was given it, which is the order its
/// removals are counted in.
pub fn capture(source: &[(OsString, OsString)], rules: &EnvRules, now: jiff::Timestamp) -> Capture {
    let Filtered { env, mut removed } = filter_env(source.iter().map(|(n, v)| (n, v)), rules);
    let Some(handed) = handoff(left(source)) else {
        let whole = source.iter().cloned().collect();
        return Capture {
            shells: env.clone(),
            starter: Starter {
                env: env.clone(),
                whence: Whence::of(&whole),
            },
            env,
            removed,
            at: format!("{now:.3}"),
            asked: None,
        };
    };
    // The BAZHEN_* the daemon removes here are its own settings, which start already counted.
    removed.retain(|(rule, _)| rule != "BAZHEN_*");
    for (rule, count) in handed.removed.entries() {
        tally(&mut removed, rule, *count);
    }
    Capture {
        shells: env.clone(),
        starter: Starter {
            env: env.clone(),
            whence: handed.whence,
        },
        env,
        removed,
        at: handed.at,
        asked: None,
    }
}

/// The shell `SHELL` names, as a new terminal tab would run it; a relative or missing one is
/// `/bin/sh`.
pub fn login_shell(env: &Env) -> String {
    env.get(std::ffi::OsStr::new("SHELL"))
        .and_then(|shell| shell.to_str())
        .filter(|shell| shell.starts_with('/'))
        .unwrap_or("/bin/sh")
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::testing::Echo;

    /// What a daemon detached from `source` starts with.
    fn started(source: &[(&str, &str)]) -> Capture {
        let handed = hand_off(&env(source), &EnvRules::default(), at(), None);
        let given: Vec<_> = handed.into_iter().collect();
        crate::testing::runtime().block_on(at_start(&given, &EnvRules::default(), &Echo))
    }

    #[test]
    fn starts_with_what_the_login_shell_answers_where_bazhen_start_detached_it() {
        let got = started(&[("HOME", "/h"), ("CLAUDECODE", "1")]);
        assert_eq!(
            (got.env, got.shells, got.removed, got.asked),
            (
                env(&[("HOME", "/h"), ("FROM_RC", "1")]),
                env(&[("HOME", "/h")]),
                vec![("TMUX".to_owned(), 1)],
                Some(LoginShell {
                    shell: "/bin/echo-sh".to_owned(),
                    fallback: None
                })
            )
        );
    }

    #[test]
    fn falls_back_on_the_starters_environment_and_says_whose_that_is() {
        let got = started(&[("HANGS", "1"), ("CLAUDECODE", "1")]);
        assert_eq!(
            (got.env, got.removed, got.asked),
            (
                env(&[("HANGS", "1")]),
                vec![("CLAUDECODE".to_owned(), 1)],
                Some(LoginShell {
                    shell: "/bin/echo-sh".to_owned(),
                    fallback: Some(Fallback {
                        why: Failed::TimedOut,
                        inside: Some(StartedInside::Agent)
                    })
                })
            )
        );
    }

    #[test]
    fn falls_back_without_what_ends_with_the_ssh_login_bazhen_was_started_over() {
        let sock = ("SSH_AUTH_SOCK", "/tmp/forwarded");
        let at_the_desk = started(&[("HANGS", "1"), sock]);
        let over_ssh = started(&[("HANGS", "1"), sock, ("SSH_TTY", "/dev/pts/0")]);
        assert_eq!(
            [at_the_desk.env, over_ssh.env],
            [env(&[("HANGS", "1"), sock]), env(&[("HANGS", "1")])]
        );
    }

    #[test]
    fn falls_back_without_asking_where_the_shell_bazhen_start_asked_gave_no_answer() {
        let given = env(&[("HOME", "/h")]);
        let failed = Some(Failed::Unanswered);
        let handed = hand_off(&given, &EnvRules::default(), at(), failed);
        let handed: Vec<_> = handed.into_iter().collect();
        let rules = EnvRules::default();
        let got = crate::testing::runtime().block_on(at_start(&handed, &rules, &Echo));
        assert_eq!(
            (got.env, got.shells, got.asked),
            (
                given.clone(),
                given,
                Some(LoginShell {
                    shell: Echo::SHELL.to_owned(),
                    fallback: Some(Fallback {
                        why: Failed::Unanswered,
                        inside: None
                    })
                })
            )
        );
    }

    /// A login shell whose rc files leave this environment, whatever it is given.
    struct Answers(Env);

    impl Asks for Answers {
        fn ask<'a>(
            &'a self,
            starter: &'a Env,
            _: Whence,
            rules: &'a EnvRules,
        ) -> BoxFuture<'a, Answered> {
            let answered = Answered {
                shell: Echo::SHELL.to_owned(),
                base: starter.clone(),
                env: Ok(refreshed(&text(self.0.clone()), rules)),
            };
            Box::pin(std::future::ready(answered))
        }

        fn terminal<'a>(
            &'a self,
            starter: &'a Env,
            whence: Whence,
            rules: &'a EnvRules,
        ) -> BoxFuture<'a, Terminal> {
            Echo.terminal(starter, whence, rules)
        }
    }

    fn on_login_of(starter: &[(&str, &str)], asks: &dyn Asks) -> OnLogin {
        crate::testing::runtime().block_on(on_login(env(starter), asks))
    }

    #[test]
    fn takes_the_home_and_the_daemons_settings_as_the_login_shell_has_them_and_nothing_else() {
        let starter = [
            ("PATH", "/app"),
            ("BAZHEN_PORT", "7950"),
            ("BAZHEN_AGENT_ID", "agent_of_the_starter"),
            ("XDG_DATA_HOME", "/starters"),
            ("XDG_CACHE_HOME", "/unset-by-rc"),
        ];
        let rc = [
            ("PATH", "/rc"),
            ("FROM_RC", "1"),
            ("BAZHEN_HOME", "/rc/bazhen"),
            ("BAZHEN_NOTEBOOK", "/rc/notebook"),
            ("BAZHEN_AGENT_ID", "agent_of_the_rc"),
            ("XDG_DATA_HOME", "/rc/data"),
            ("XDG_RUNTIME_DIR", "/rc/run"),
        ];
        let got = on_login_of(&starter, &Answers(env(&rc)));
        assert_eq!(
            (got.env, got.failed),
            (
                env(&[
                    ("PATH", "/app"),
                    ("BAZHEN_AGENT_ID", "agent_of_the_starter"),
                    ("BAZHEN_HOME", "/rc/bazhen"),
                    ("BAZHEN_NOTEBOOK", "/rc/notebook"),
                    ("XDG_DATA_HOME", "/rc/data"),
                    ("XDG_RUNTIME_DIR", "/rc/run"),
                ]),
                None
            )
        );
    }

    #[test]
    fn gives_the_login_shell_the_starters_own_settings_of_bazhen_to_go_by() {
        let base = |starter: &[(&str, &str)]| on_login_of(starter, &Echo);
        let got = base(&[("BAZHEN_HOME", "/b"), ("HOME", "/h")]);
        assert_eq!(got.env, env(&[("BAZHEN_HOME", "/b"), ("HOME", "/h")]));
    }

    #[test]
    fn keeps_the_starters_home_and_says_why_where_the_login_shell_gives_none() {
        let starter = [("HANGS", "1"), ("BAZHEN_HOME", "/b")];
        let got = on_login_of(&starter, &Echo);
        assert_eq!(
            (got.env, got.shell.as_str(), got.failed),
            (env(&starter), Echo::SHELL, Some(Failed::TimedOut))
        );
    }

    #[test]
    fn asks_no_login_shell_for_a_daemon_run_in_the_foreground() {
        let given = ordered(&[("HOME", "/h"), ("OWN", "1")]);
        let got = crate::testing::runtime().block_on(at_start(&given, &rules(&[], &[]), &Echo));
        assert_eq!(
            (got.env, got.asked),
            (env(&[("HOME", "/h"), ("OWN", "1")]), None)
        );
    }

    #[test]
    fn reads_back_the_last_fallback_the_log_tells_of_and_no_other_line() {
        let fallback = |why, inside| Fallback { why, inside };
        let line = |f: Fallback| format!("{}\n", f.logged());
        let agent = fallback(Failed::Unanswered, Some(StartedInside::Agent));
        let log = format!(
            "{}{}{FELL_BACK}/home/someone/secret\n",
            line(fallback(Failed::TimedOut, None)),
            line(agent)
        );
        assert_eq!(
            [Fallback::last_in(&log), Fallback::last_in("bazhen: up\n")],
            [Some(agent), None]
        );
    }

    #[test]
    fn counts_what_bazhen_start_removed_with_what_the_daemon_removes_but_not_its_own_settings() {
        let r = rules(&[], &[]);
        let handed = hand_off(
            &env(&[("TMUX", "/tmp/t"), ("TMUX_PANE", "%1"), ("HOME", "/h")]),
            &r,
            at(),
            None,
        );
        let mut given: Vec<_> = handed.into_iter().collect();
        given.push(("BAZHEN_HOME".into(), "/b".into()));
        let captured = capture(&given, &r, jiff::Timestamp::UNIX_EPOCH);
        assert_eq!(captured.at, "2026-11-12T10:00:00.000Z");
        assert_eq!(
            captured.removed,
            [("TMUX".to_owned(), 1), ("TMUX_PANE".to_owned(), 1)]
        );
        assert!(captured.env.contains_key(&OsString::from("HOME")));
        assert!(!captured.env.contains_key(&OsString::from("BAZHEN_HOME")));
    }

    #[test]
    fn captures_at_now_and_counts_only_its_own_removals_with_no_record_it_can_read() {
        let r = rules(&[], &[]);
        for record in [
            None,
            Some("{\"at\":\"then\",\"removed\":{},\"whence\":{}}"),
            Some("[]"),
        ] {
            let mut given = ordered(&[("TMUX", "/tmp/t"), ("BAZHEN_HOME", "/b")]);
            if let Some(record) = record {
                given.push((HANDOFF.into(), record.into()));
            }
            let captured = capture(&given, &r, at());
            // The record it couldn't read is one of Bazhen's own variables, removed with the rest.
            let bazhen = 1 + u64::from(record.is_some());
            assert_eq!(captured.at, "2026-11-12T10:00:00.000Z");
            assert_eq!(
                captured.removed,
                [("TMUX".to_owned(), 1), ("BAZHEN_*".to_owned(), bazhen)],
                "{record:?}"
            );
        }
    }

    #[test]
    fn counts_removals_in_the_order_it_found_them_and_then_those_bazhen_start_counted() {
        let record = r#"{"at":"2026-11-12T10:00:00.000Z","removed":{"TMUX_PANE":1,"TMUX":2,"AI_AGENT":1},"whence":{}}"#;
        let given = ordered(&[
            ("TMUX", "/tmp/t"),
            ("ITERM_PROFILE", "p"),
            ("CLAUDECODE", "1"),
            (HANDOFF, record),
        ]);
        let captured = capture(&given, &rules(&[], &[]), at());
        assert_eq!(
            captured.removed,
            [
                ("TMUX".to_owned(), 3),
                ("ITERM_*".to_owned(), 1),
                ("CLAUDECODE".to_owned(), 1),
                ("TMUX_PANE".to_owned(), 1),
                ("AI_AGENT".to_owned(), 1),
            ]
        );
    }

    /// The environment as a process is given it, in this order.
    fn ordered(pairs: &[(&str, &str)]) -> Vec<(OsString, OsString)> {
        pairs
            .iter()
            .map(|(name, value)| (OsString::from(name), OsString::from(value)))
            .collect()
    }

    fn env(pairs: &[(&str, &str)]) -> Env {
        pairs
            .iter()
            .map(|(n, v)| (OsString::from(n), OsString::from(v)))
            .collect()
    }

    fn rules(deny: &[&str], passthrough: &[&str]) -> EnvRules {
        let owned = |list: &[&str]| list.iter().map(|s| (*s).to_owned()).collect();
        EnvRules {
            deny: owned(deny),
            passthrough: owned(passthrough),
        }
    }

    fn kept(source: &[(&str, &str)], r: &EnvRules) -> Env {
        filter_env(&env(source), r).env
    }

    #[test]
    fn refreshes_with_what_a_process_can_carry_naming_what_it_leaves_out_and_never_a_value() {
        let given: Vec<(String, String)> = [
            ("HOME", "/h"),
            ("TMUX", "/tmp/t"),
            ("", "empty name"),
            ("A=B", "x"),
            ("NUL\0NAME", "x"),
            ("NUL_VALUE", "secret\0tail"),
            ("__proto__", "x"),
            ("PATH", "/bin"),
        ]
        .map(|(n, v)| (n.to_owned(), v.to_owned()))
        .into();
        let got = refreshed(&given, &rules(&[], &[]));
        assert_eq!(
            (got.filtered.env, got.filtered.removed, got.refused),
            (
                env(&[("HOME", "/h"), ("PATH", "/bin")]),
                vec![("TMUX".to_owned(), 1)],
                ["", "A=B", "NUL\0NAME", "NUL_VALUE", "__proto__"]
                    .map(str::to_owned)
                    .into()
            )
        );
        let secret = [("HOME".to_owned(), "secret-value".to_owned())];
        let capture = capture(
            &ordered(&[("HOME", "secret-value")]),
            &rules(&[], &[]),
            at(),
        );
        let shown = format!("{:?} {capture:?}", refreshed(&secret, &rules(&[], &[])));
        assert!(
            shown.contains("HOME") && !shown.contains("secret"),
            "{shown}"
        );
    }

    #[test]
    fn keeps_the_users_own_variables_as_a_new_terminal_tab_would() {
        let own = [("GH_TOKEN", "t"), ("PATH", "/bin"), ("SSH_AUTH_SOCK", "/s")];
        assert_eq!(kept(&own, &EnvRules::default()), env(&own));
    }

    #[test]
    fn strips_harness_session_tmux_and_presentation_variables() {
        let stripped = [
            ("CLAUDECODE", "1"),
            ("CLAUDE_CODE_SESSION_ID", "s"),
            ("CLAUDE_CODE_MESSAGING_SOCKET", "/s"),
            ("TMUX", "/t"),
            ("TERM_PROGRAM_VERSION", "3"),
            ("FORCE_COLOR", "1"),
            ("BAZHEN_AGENT_ID", "agent_x"),
            ("SHLVL", "2"),
            // What Claude Code sets for its children that names its own session or paths.
            ("CLAUDE_CODE_SESSION_ATTENDED", "x"),
            ("CLAUDE_CODE_EXECPATH", "x"),
            ("CLAUDE_ENV_FILE", "x"),
            ("CLAUDE_PROJECT_DIR", "x"),
            ("CLAUDE_EFFORT", "x"),
            ("CLAUDE_CODE_CHILD_NOTES_DIR", "x"),
            ("CLAUDE_CODE_STARTER_READS_FOLDER_SETTINGS", "x"),
            ("CLAUDE_CODE_PERSONS_COREDUMP_FILTER", "x"),
            ("AI_AGENT", "x"),
        ];
        assert_eq!(kept(&stripped, &EnvRules::default()), Env::new());
    }

    #[test]
    fn strips_the_ssh_connection_the_daemon_was_started_over_unless_passed_through() {
        let ssh = [
            ("SSH_CONNECTION", "192.0.2.1 50000 192.0.2.2 22"),
            ("SSH_CLIENT", "192.0.2.1 50000 22"),
            ("SSH_TTY", "/dev/pts/0"),
        ];
        assert_eq!(kept(&ssh, &EnvRules::default()), Env::new());
        let passed = rules(&[], &["SSH_CONNECTION", "SSH_CLIENT", "SSH_TTY"]);
        assert_eq!(kept(&ssh, &passed), env(&ssh));
    }

    #[test]
    fn keeps_the_users_harness_configuration_while_stripping_harness_session_variables() {
        assert_eq!(
            kept(
                &[
                    ("CODEX_HOME", "/h"),
                    ("CODEX_THREAD_ID", "t"),
                    ("CLAUDE_CODE_USE_BEDROCK", "1"),
                    ("CLAUDE_CODE_SESSION_ID", "s"),
                ],
                &EnvRules::default()
            ),
            env(&[("CODEX_HOME", "/h"), ("CLAUDE_CODE_USE_BEDROCK", "1")])
        );
    }

    #[test]
    fn counts_what_each_pattern_removed() {
        let source = env(&[
            ("ITERM_PROFILE", "1"),
            ("ITERM_SESSION_ID", "1"),
            ("TMUX", "/t"),
        ]);
        assert_eq!(
            filter_env(&source, &EnvRules::default()).removed,
            [("ITERM_*".to_owned(), 2), ("TMUX".to_owned(), 1)]
        );
    }

    #[test]
    fn applies_the_users_rules_and_their_denial_wins_over_a_passthrough() {
        assert_eq!(
            [
                kept(
                    &[("MY_SECRET", "s"), ("TERM_PROGRAM", "kitty")],
                    &rules(&["MY_*"], &["TERM_PROGRAM"])
                ),
                kept(
                    &[("CODEX_HOME", "/h")],
                    &rules(&["CODEX_HOME"], &["CODEX_HOME"])
                ),
            ],
            [env(&[("TERM_PROGRAM", "kitty")]), Env::new()]
        );
    }

    const SHELL: [(&str, &str); 10] = [
        ("HOME", "/home/u"),
        ("GH_TOKEN", "t"),
        ("CLAUDECODE", "1"),
        ("TMUX", "/tmp/tmux-1/default,1,0"),
        ("BAZHEN_HOME", "/b"),
        ("BAZHEN_AGENT_ID", "agent_parent"),
        ("BAZHEN_AGENT_AUTH_FILE", "/run/b/agents/agent_parent.token"),
        ("BAZHEN_SOCKET", "/tmp/parent.sock"),
        ("SECRET_KEY", "s"),
        ("TERM", "xterm-256color"),
    ];

    fn at() -> jiff::Timestamp {
        "2026-11-12T10:00:00Z".parse().unwrap()
    }

    #[test]
    fn hands_off_the_users_variables_and_bazhens_settings_but_no_parent_agents_internals() {
        let mut daemon = hand_off(&env(&SHELL), &EnvRules::default(), at(), None);
        let record = daemon.remove(&OsString::from(HANDOFF)).unwrap();
        assert_eq!(
            daemon,
            env(&[
                ("HOME", "/home/u"),
                ("GH_TOKEN", "t"),
                ("SECRET_KEY", "s"),
                ("BAZHEN_HOME", "/b")
            ])
        );
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(record.to_str().unwrap()).unwrap(),
            serde_json::json!({
                "at": "2026-11-12T10:00:00.000Z",
                "removed": { "BAZHEN_*": 4, "CLAUDECODE": 1, "TMUX": 1, "TERM": 1 },
                "whence": { "inside": "agent", "ssh": false },
            })
        );
    }

    #[test]
    fn a_daemon_that_starts_the_next_hands_on_where_the_first_was_started() {
        let whence = |daemon: &Env| handoff(daemon.get(OsStr::new(HANDOFF))).unwrap().whence;
        let rules = EnvRules::default();
        let first = env(&[("SSH_CONNECTION", "a b"), ("CLAUDECODE", "1")]);
        let daemon = hand_off(&first, &rules, at(), None);
        let next = hand_off(&daemon, &rules, at(), None);
        let theirs = Whence {
            inside: Some(StartedInside::Agent),
            ssh: true,
        };
        assert_eq!((whence(&daemon), whence(&next)), (theirs, theirs));
        // What isn't a daemon's record says nothing.
        let odd = env(&[(HANDOFF, "{}"), ("SSH_TTY", "/dev/pts/1")]);
        let says = whence(&hand_off(&odd, &rules, at(), None));
        assert_eq!((says.inside, says.ssh), (None, true));
    }

    #[test]
    fn hands_off_under_the_configured_deny_and_passthrough_rules() {
        let mut daemon = hand_off(&env(&SHELL), &rules(&["SECRET_*"], &["TERM"]), at(), None);
        daemon.remove(&OsString::from(HANDOFF));
        assert_eq!(
            daemon,
            env(&[
                ("HOME", "/home/u"),
                ("GH_TOKEN", "t"),
                ("TERM", "xterm-256color"),
                ("BAZHEN_HOME", "/b")
            ])
        );
    }

    #[test]
    fn has_a_shell_run_the_kept_copy_and_says_which_program_is_missing() {
        let dir = crate::testing::TempDir::new("here");
        let (started, kept) = (dir.path().join("started"), dir.path().join("kept"));
        for file in [&started, &kept] {
            std::fs::write(file, "").unwrap();
        }
        let here = Here::new(started.clone());
        let mut seen = vec![here.missing()];
        std::fs::remove_file(&started).unwrap();
        seen.push(here.missing());
        here.run_kept(kept.clone());
        seen.push(here.missing());
        std::fs::remove_file(&kept).unwrap();
        seen.push(here.missing());
        assert_eq!(seen, [None, Some(started), None, Some(kept)]);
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

    /// What the service's unit runs leaves the daemon the record by the crate the command line has,
    /// which can't build this one.
    #[test]
    fn takes_the_services_record_as_one_of_a_start_that_was_over_no_login_and_removed_nothing() {
        let record = OsString::from(bazhen_service::hand_over::record(at()));
        assert_eq!(bazhen_service::hand_over::RECORD, HANDOFF);
        let Handoff {
            at: when,
            removed,
            whence,
            failed,
        } = handoff(Some(&record)).unwrap();
        assert_eq!(
            (when, removed.entries().len(), whence, failed),
            (format!("{:.3}", at()), 0, Whence::default(), None)
        );
    }

    #[test]
    fn logs_a_login_shell_that_gave_nothing_as_a_start_of_the_service_looks_for_it() {
        let fallback = Fallback {
            why: Failed::TimedOut,
            inside: None,
        };
        assert_eq!(
            fallback
                .logged()
                .strip_prefix(bazhen_service::hand_over::FELL_BACK),
            Some(fallback.text().as_str())
        );
    }
}
