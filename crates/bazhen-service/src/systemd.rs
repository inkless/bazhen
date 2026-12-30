//! What systemd is asked of the unit, and what it says. None of it ends a process: the daemon is
//! stopped by `bazhen stop`, and starts again by what is asked here.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::NAME;

/// Why systemd wasn't, or couldn't be, asked.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// `systemctl` isn't there, or reaches no manager of this user's: nothing can be a service.
    #[error("systemd runs no services for this account here: {0}")]
    Absent(String),
    #[error("{asked} failed: {said}")]
    Failed { asked: String, said: String },
}

/// How the unit is. `GaveUp` and `Refused` are ends: nothing starts it again by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Running,
    Starting,
    /// Its daemon crashed, and systemd starts it again in a moment.
    Restarting,
    Stopping,
    Stopped,
    /// Its daemon crashed as often as the unit allows, and stays down until it is started.
    GaveUp,
    /// Its daemon exited saying why it won't start, as for a mistake in config.toml.
    Refused,
}

/// What systemd says of the unit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub state: State,
    /// When its daemon started, as `(day, time)`, each as systemd writes it, while it runs.
    pub since: Option<(String, String)>,
    /// The process systemd takes for the service, while there is one.
    pub pid: Option<u32>,
    /// The file systemd reads it from.
    pub file: Option<PathBuf>,
    /// Whether systemd could make a unit of that file.
    pub loaded: bool,
    /// Whether it starts by itself.
    pub enabled: bool,
}

/// This user's manager, asked by `systemctl --user`.
#[derive(Clone)]
pub struct Systemd {
    env: Vec<(OsString, OsString)>,
}

/// Its environment by name alone: a value may be a secret of the user's.
impl std::fmt::Debug for Systemd {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names: Vec<_> = self.env.iter().map(|(name, _)| name).collect();
        f.debug_struct("Systemd").field("env", &names).finish()
    }
}

/// What the manager's address is found by, and where it is unless it is named.
const RUNTIME: &str = "XDG_RUNTIME_DIR";

/// The runtime folder of the user `uid`, by `env` or where a login makes it.
pub fn runtime_folder(env: &[(OsString, OsString)], uid: u32) -> PathBuf {
    let named = env.iter().find(|(name, _)| name == RUNTIME);
    named
        .map(|(_, value)| PathBuf::from(value))
        .filter(|folder| folder.is_absolute())
        .unwrap_or_else(|| PathBuf::from(format!("/run/user/{uid}")))
}

/// Whether the process `pid` is in the service's own cgroup: all of it ends with the service where
/// systemd has no unit that says otherwise.
pub fn in_service(pid: u32) -> bool {
    names_service(&cgroup_of(pid))
}

/// The cgroup of the process `pid`, as the kernel writes it: a line for each hierarchy, each ending
/// in a path of units. Empty where it doesn't say.
fn cgroup_of(pid: u32) -> String {
    std::fs::read_to_string(format!("/proc/{pid}/cgroup")).unwrap_or_default()
}

fn units(cgroup: &str) -> impl Iterator<Item = &str> {
    cgroup.split(['/', '\n'])
}

fn names_service(cgroup: &str) -> bool {
    units(cgroup).any(|unit| unit == NAME)
}

/// The login session whose scope `cgroup` is in.
fn session_of(cgroup: &str) -> Option<&str> {
    units(cgroup).find_map(|unit| unit.strip_prefix("session-")?.strip_suffix(".scope"))
}

impl Systemd {
    /// The manager of the user `uid`, asked with `env`.
    pub fn of(mut env: Vec<(OsString, OsString)>, uid: u32) -> Self {
        let runtime = runtime_folder(&env, uid);
        env.retain(|(name, _)| name != RUNTIME && name != "LC_ALL");
        env.push((RUNTIME.into(), runtime.into()));
        env.push(("LC_ALL".into(), "C".into()));
        Self { env }
    }

    /// What `program` with `words` prints, once it succeeded.
    fn ask(&self, program: &str, words: &[&str]) -> Result<String, Error> {
        let asked = || format!("{program} {}", words.join(" "));
        let ran = Command::new(program)
            .args(words)
            .env_clear()
            .envs(self.env.iter().map(|(name, value)| (name, value)))
            .stdin(Stdio::null())
            .output()
            .map_err(|err| match err.kind() {
                io::ErrorKind::NotFound => Error::Absent(format!("{program} isn't there")),
                _ => Error::Failed {
                    asked: asked(),
                    said: err.to_string(),
                },
            })?;
        if ran.status.success() {
            return Ok(String::from_utf8_lossy(&ran.stdout).into_owned());
        }
        let said = String::from_utf8_lossy(&ran.stderr).trim().to_owned();
        Err(Error::Failed {
            asked: asked(),
            said: if said.is_empty() {
                ran.status.to_string()
            } else {
                said
            },
        })
    }

    fn systemctl(&self, words: &[&str]) -> Result<String, Error> {
        let words: Vec<&str> = ["--user", "--no-pager"]
            .into_iter()
            .chain(words.iter().copied())
            .collect();
        self.ask("systemctl", &words)
    }

    /// How the unit is, whether or not it is there.
    ///
    /// # Errors
    ///
    /// [`Error::Absent`] where no manager of this user's answers.
    pub fn show(&self) -> Result<Shown, Error> {
        const ASKED: &str = "--property=ActiveState,SubState,Result,FragmentPath,LoadState,\
                             UnitFileState,MainPID,ExecMainStartTimestamp";
        match self.systemctl(&["show", ASKED, NAME]) {
            Ok(text) => Ok(shown(&text)),
            // It says so of a unit that isn't there, too: what fails is reaching the manager.
            Err(Error::Failed { said, .. }) => Err(Error::Absent(said)),
            Err(absent) => Err(absent),
        }
    }

    /// Has the manager read the units' files again.
    ///
    /// # Errors
    ///
    /// When it can't be asked or refuses, as for each of these.
    pub fn reload(&self) -> Result<(), Error> {
        self.systemctl(&["daemon-reload"]).map(drop)
    }

    /// Has the unit start with the manager from now on.
    ///
    /// # Errors
    ///
    /// As [`Self::reload`].
    pub fn enable(&self) -> Result<(), Error> {
        self.systemctl(&["enable", NAME]).map(drop)
    }

    /// Has it no longer. What runs is left alone.
    ///
    /// # Errors
    ///
    /// As [`Self::reload`].
    pub fn disable(&self) -> Result<(), Error> {
        self.systemctl(&["disable", NAME]).map(drop)
    }

    /// Starts the unit, whatever became of it before: starts by hand count towards the limit a crash
    /// loop is given up at, so what was counted is forgotten first. Returns before Bazhen answers.
    ///
    /// # Errors
    ///
    /// As [`Self::reload`].
    pub fn start(&self) -> Result<(), Error> {
        // It fails for a unit systemd hasn't loaded, as one that is switched off and stopped: there
        // is no count then, and the start loads it.
        let _: Result<String, Error> = self.systemctl(&["reset-failed", NAME]);
        self.systemctl(&["start", NAME]).map(drop)
    }

    /// Whether the services of the user `uid` start with the computer and outlive a logout. None
    /// where the system doesn't say.
    pub fn lingering(&self, uid: u32) -> Option<bool> {
        let uid = uid.to_string();
        let words = ["show-user", &uid, "--property=Linger", "--value"];
        match self.ask("loginctl", &words).ok()?.trim() {
            "yes" => Some(true),
            "no" => Some(false),
            _ => None,
        }
    }

    /// Whether the process `pid` belongs to a login over the network, and so ends with it where the
    /// system ends what a login leaves behind.
    pub fn is_of_remote_login(&self, pid: u32) -> bool {
        let cgroup = cgroup_of(pid);
        session_of(&cgroup).is_some_and(|session| {
            let words = ["show-session", session, "--property=Remote", "--value"];
            self.ask("loginctl", &words)
                .is_ok_and(|remote| remote.trim() == "yes")
        })
    }

    /// Turns lingering on for the user `uid`, the one who asks, without a password: only ever after
    /// their yes. Named, as `loginctl` else takes the user whose login this is, who after a `su` is
    /// another.
    ///
    /// # Errors
    ///
    /// Where the system refuses it, saying why.
    pub fn enable_lingering(&self, uid: u32) -> Result<(), String> {
        let uid = uid.to_string();
        match self.ask("loginctl", &["--no-ask-password", "enable-linger", &uid]) {
            Ok(_) => Ok(()),
            Err(Error::Failed { said, .. } | Error::Absent(said)) => Err(said),
        }
    }
}

/// `text`, the lines of `systemctl show`. A property it lacks reads as one that says nothing.
fn shown(text: &str) -> Shown {
    let property = |name: &str| {
        text.lines()
            .filter_map(|line| line.split_once('='))
            .find(|(named, _)| *named == name)
            .map_or("", |(_, value)| value)
    };
    let state = match (property("ActiveState"), property("SubState")) {
        ("active" | "reloading", _) => State::Running,
        ("activating", "auto-restart" | "auto-restart-queued") => State::Restarting,
        ("activating", _) => State::Starting,
        ("deactivating", _) => State::Stopping,
        ("failed", _) if property("Result") == "exit-code" => State::Refused,
        ("failed", _) => State::GaveUp,
        _ => State::Stopped,
    };
    let file = Some(property("FragmentPath")).filter(|path| !path.is_empty());
    Shown {
        state,
        since: since(property("ExecMainStartTimestamp")).filter(|_| state == State::Running),
        pid: property("MainPID").parse().ok().filter(|pid| *pid != 0),
        file: file.map(|path| Path::new(path).to_owned()),
        loaded: property("LoadState") == "loaded",
        enabled: property("UnitFileState") == "enabled",
    }
}

/// The day and the minute of `Tue 2026-12-29 14:02:11 CET`, systemd's timestamp in any locale.
fn since(timestamp: &str) -> Option<(String, String)> {
    let mut words = timestamp.split(' ').skip(1);
    let (day, time) = (words.next()?, words.next()?);
    let (minute, _seconds) = time.rsplit_once(':')?;
    Some((day.to_owned(), minute.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The states as systemd 255 gave them for a daemon that was started, crashed once, crashed four
    /// times, and refused its configuration.
    #[test]
    fn tells_a_bazhen_given_up_from_one_that_refused_and_one_about_to_start_again() {
        let state = |active: &str, sub: &str, result: &str| {
            let text = format!("Result={result}\nActiveState={active}\nSubState={sub}\n");
            shown(&text).state
        };
        assert_eq!(
            [
                state("active", "running", "success"),
                state("activating", "start", "success"),
                state("activating", "auto-restart", "signal"),
                state("activating", "auto-restart-queued", "signal"),
                state("deactivating", "stop-sigterm", "success"),
                state("inactive", "dead", "success"),
                state("failed", "failed", "signal"),
                state("failed", "failed", "start-limit-hit"),
                state("failed", "failed", "exit-code"),
            ],
            [
                State::Running,
                State::Starting,
                State::Restarting,
                State::Restarting,
                State::Stopping,
                State::Stopped,
                State::GaveUp,
                State::GaveUp,
                State::Refused,
            ]
        );
    }

    #[test]
    fn reads_the_file_whether_it_starts_by_itself_and_since_when_it_runs() {
        let text = "ActiveState=active\nSubState=running\nFragmentPath=/h/a=b/bazhen.service\n\
                    UnitFileState=enabled\nExecMainStartTimestamp=Tue 2026-12-29 14:02:11 CET\n\
                    MainPID=71\nLoadState=loaded\n";
        assert_eq!(
            shown(text),
            Shown {
                state: State::Running,
                since: Some(("2026-12-29".to_owned(), "14:02".to_owned())),
                pid: Some(71),
                file: Some("/h/a=b/bazhen.service".into()),
                loaded: true,
                enabled: true,
            }
        );
        let stopped = text.replace("=active", "=inactive");
        assert_eq!(shown(&stopped).since, None);
    }

    #[test]
    fn reads_a_unit_systemd_doesnt_know_as_stopped_and_not_on() {
        let text = "ActiveState=inactive\nSubState=dead\nFragmentPath=\nUnitFileState=\n\
                    MainPID=0\nLoadState=bad-setting\n";
        let nothing = Shown {
            state: State::Stopped,
            since: None,
            pid: None,
            file: None,
            loaded: false,
            enabled: false,
        };
        assert_eq!([shown(text), shown("")], [nothing.clone(), nothing]);
    }

    #[test]
    fn looks_for_the_manager_where_a_login_puts_it_unless_the_environment_says() {
        let env = |value: &str| vec![(OsString::from(RUNTIME), OsString::from(value))];
        assert_eq!(
            [
                runtime_folder(&env("/r"), 7),
                runtime_folder(&env("r"), 7),
                runtime_folder(&[], 7),
            ]
            .map(|folder| folder.display().to_string()),
            ["/r", "/run/user/7", "/run/user/7"]
        );
    }

    #[test]
    fn shows_its_environment_by_name_alone() {
        let env = vec![("API_KEY".into(), "s3cret".into())];
        let shown = format!("{:?}", Systemd::of(env, 7));
        assert!(
            shown.contains("API_KEY") && !shown.contains("s3cret"),
            "{shown}"
        );
    }

    #[test]
    fn finds_the_login_session_a_process_is_of() {
        for (cgroup, expected) in [
            (
                "0::/user.slice/user-1000.slice/session-14.scope\n",
                Some("14"),
            ),
            ("0::/user.slice/session-c2.scope/part\n", Some("c2")),
            ("0::/user@1000.service/session.slice/app.service\n", None),
            ("", None),
        ] {
            assert_eq!(session_of(cgroup), expected, "{cgroup}");
        }
    }

    #[test]
    fn finds_the_services_cgroup_by_its_whole_name() {
        let user = "/user.slice/user-1000.slice/user@1000.service";
        for (cgroup, expected) in [
            (format!("0::{user}/app.slice/bazhen.service\n"), true),
            (
                format!("1:name=systemd:{user}/bazhen.service\n0::/init.scope\n"),
                true,
            ),
            (format!("0::{user}/app.slice/not-bazhen.service\n"), false),
            (
                format!("0::{user}/bazhen.slice/bazhen-terminal-term_1.scope/holder\n"),
                false,
            ),
            (String::new(), false),
        ] {
            assert_eq!(names_service(&cgroup), expected, "{cgroup}");
        }
    }
}
