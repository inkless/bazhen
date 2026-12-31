//! An update or a restart as the daemon has it: the `bazhen` that does it, begun at a press in the page,
//! what goes on, and what came of it. The command stops the daemon that began it, so it leads a session
//! of its own, and writes to a file, as a pipe would break with the daemon.

use std::fs::{File, OpenOptions};
use std::io::{self, Read as _, Seek as _, SeekFrom};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bazhen_protocol::text::{showable, trim};
use rustix::fs::{FlockOperation, flock};

use crate::places::Places;
use crate::put::{self, Ended, LOCK, Update};

/// The most of what a command said that is read, from its end.
const SAID_MAX: u64 = 2000;

/// What is done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Act {
    Restart,
    /// To this version.
    Update(String),
}

/// What an act that came to nothing left.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// Nothing was changed, or it was cut short: why, in the command's own words, where it had any.
    Nothing(Act, Option<String>),
    /// This version didn't start, and the one before it runs again.
    WentBack(String),
}

/// What a command is run by.
#[derive(Debug, Clone)]
pub struct By {
    /// The `bazhen` of the install, by the path that lasts.
    pub bazhen: PathBuf,
    /// The socket of the daemon it is for.
    pub socket: PathBuf,
    /// The file for what it says, which each one writes anew.
    pub said: PathBuf,
}

/// Why none was begun.
#[derive(Debug, thiserror::Error)]
pub enum NotBegun {
    #[error("Bazhen is being updated or restarted already")]
    Busy,
    #[error("bazhen can't be run: {0}")]
    NotRun(#[from] io::Error),
}

#[derive(Debug, Default)]
struct State {
    going: Option<Act>,
    failure: Option<Failure>,
}

/// The one that goes on, if any does, and what came of the last.
#[derive(Debug, Default)]
pub struct Runs(Mutex<State>);

impl Runs {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn going(&self) -> Option<Act> {
        self.state().going.clone()
    }

    /// What the last one came to, where that is a failure; none while another goes on.
    pub fn failure(&self) -> Option<Failure> {
        let state = self.state();
        state.failure.clone().filter(|_| state.going.is_none())
    }

    /// Begins `act`, and tells `ended` once it is through, if this process still runs by then.
    ///
    /// # Errors
    ///
    /// [`NotBegun::Busy`] while one goes on; or the command can't be run.
    pub fn begin(
        self: &Arc<Self>,
        act: Act,
        by: &By,
        ended: impl FnOnce() + Send + 'static,
    ) -> Result<(), NotBegun> {
        let mut state = self.state();
        if state.going.is_some() {
            return Err(NotBegun::Busy);
        }
        let now = State {
            going: Some(act.clone()),
            failure: None,
        };
        let before = std::mem::replace(&mut *state, now);
        // A Mac checks a program before its first start, and who asks what goes on doesn't wait for that.
        drop(state);
        let mut child = match started(&act, by) {
            Ok(child) => child,
            Err(why) => {
                *self.state() = before;
                return Err(why.into());
            }
        };
        let (runs, said) = (Arc::clone(self), by.said.clone());
        std::thread::spawn(move || {
            let is_done = child.wait().is_ok_and(|status| status.success());
            let failure = (!is_done).then(|| Failure::Nothing(act, words(&said)));
            runs.through(failure);
            ended();
        });
        Ok(())
    }

    /// Takes over what the install at `places` says of the last update, by a Bazhen of version `runs` that
    /// just started. A command may still be at it, as it goes on until it has seen that this Bazhen stays:
    /// it holds the install's lock until then, and `ended` is told once it is through.
    pub fn resume(
        self: &Arc<Self>,
        places: &Places,
        runs: &str,
        ended: impl FnOnce() + Send + 'static,
    ) {
        let Some(update) = last_update(places) else {
            return;
        };
        if !matches!(update.ended, Ended::Begun | Ended::GoesBack) {
            self.state().failure = left(places, runs);
            return;
        }
        self.state().going = Some(Act::Update(update.to));
        let (this, places, runs) = (Arc::clone(self), places.clone(), runs.to_owned());
        std::thread::spawn(move || {
            waited(&places);
            this.through(left(&places, &runs));
            ended();
        });
    }

    fn through(&self, failure: Option<Failure>) {
        *self.state() = State {
            going: None,
            failure,
        };
    }
}

/// The last update of the install at `places`. A person who went back from a version knows of it, so that is
/// none.
fn last_update(places: &Places) -> Option<Update> {
    put::last_update(places).filter(|last| !last.asked)
}

/// What the last update left at `places`, for the version `runs`: nothing where that isn't the one it was
/// from, as the new version runs by now, or one that was put there since.
fn left(places: &Places, runs: &str) -> Option<Failure> {
    let update = last_update(places).filter(|update| update.from == runs)?;
    match update.ended {
        Ended::Updated => None,
        // The last note may be missing, as on a full disk: that the old one runs says it.
        Ended::WentBack | Ended::Down | Ended::GoesBack => Some(Failure::WentBack(update.to)),
        // The new one may never have been started.
        Ended::Begun => Some(Failure::Nothing(Act::Update(update.to), None)),
    }
}

/// Waits until nobody changes the install at `places`, however long: a command that hangs is one that goes
/// on. It lets go at once of the lock, which it shares, as another command would find it taken. A process
/// that ends doesn't wait for the thread this is on.
fn waited(places: &Places) {
    // Without its lock there is nobody to wait for.
    if let Ok(lock) = File::open(places.root.join(LOCK)) {
        while flock(&lock, FlockOperation::LockShared) == Err(rustix::io::Errno::INTR) {}
    }
}

/// Starts the command for `act`.
fn started(act: &Act, by: &By) -> io::Result<Child> {
    let said = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&by.said)?;
    let mut command = Command::new(&by.bazhen);
    match act {
        Act::Restart => command.arg("restart"),
        Act::Update(_) => command.args(["update", "--yes"]),
    };
    command
        .env("BAZHEN_SOCKET", &by.socket)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(said);
    bazhen_pid::leads_a_session(&mut command);
    bazhen_pid::keeps_only_its_own(&mut command);
    command.spawn()
}

/// The end of what a command wrote to `said`, as it may be shown; none where it said nothing.
fn words(said: &Path) -> Option<String> {
    let mut file = File::open(said).ok()?;
    let length = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(length.saturating_sub(SAID_MAX)))
        .ok()?;
    let mut held = Vec::new();
    file.take(SAID_MAX).read_to_end(&mut held).ok()?;
    let text = String::from_utf8_lossy(&held);
    let lines: Vec<_> = text
        .lines()
        .map(trim)
        .filter(|line| !line.is_empty())
        .collect();
    let text = lines.join(" ");
    (!text.is_empty() && showable(&text)).then_some(text)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::mpsc::{Receiver, channel};
    use std::time::Duration;

    use super::*;
    use crate::put::Install;
    use crate::stand_in::StandIn;
    use crate::testing::TempDir;

    /// A `bazhen` that does what `script` says.
    fn by(dir: &TempDir, script: &str) -> By {
        let install = StandIn::that(script, dir.path()).unwrap();
        By {
            bazhen: install.folder.join("bazhen"),
            socket: "/run/of/this.sock".into(),
            said: dir.path().join("said"),
        }
    }

    /// Something to tell, and what hears it.
    fn told() -> (impl FnOnce() + Send + 'static, Receiver<()>) {
        let (tell, heard) = channel();
        (move || tell.send(()).unwrap(), heard)
    }

    fn hears(heard: &Receiver<()>) {
        heard.recv_timeout(Duration::from_secs(5)).unwrap();
    }

    /// What `act` came to by a `bazhen` that does what `script` says.
    fn came(act: Act, script: &str) -> Option<Failure> {
        let dir = TempDir::new("came");
        let runs = Arc::new(Runs::default());
        let (ended, heard) = told();
        runs.begin(act, &by(&dir, script), ended).unwrap();
        hears(&heard);
        assert_eq!(runs.going(), None);
        runs.failure()
    }

    #[test]
    fn runs_the_command_of_each_act_for_this_daemon_in_a_session_of_its_own() {
        let dir = TempDir::new("begun");
        // An `s` in its state is a session's leader, also on a Mac, whose ps knows no `sid`.
        let script = r#"echo "$* on $BAZHEN_SOCKET" >>ran; ps -o stat= -p $$ | grep -q s && echo leads >>ran"#;
        let by = by(&dir, script);
        for act in [Act::Restart, Act::Update("0.3.0".to_owned())] {
            let (ended, heard) = told();
            Arc::new(Runs::default()).begin(act, &by, ended).unwrap();
            hears(&heard);
        }
        assert_eq!(
            fs::read_to_string(dir.path().join("ran")).unwrap(),
            "restart on /run/of/this.sock\nleads\nupdate --yes on /run/of/this.sock\nleads\n"
        );
    }

    #[test]
    fn has_one_go_on_at_a_time_and_says_which() {
        let dir = TempDir::new("one");
        let by = by(
            &dir,
            "while [ -e said ] && [ ! -e go ]; do sleep 0.02; done",
        );
        let runs = Arc::new(Runs::default());
        let (ended, heard) = told();
        runs.begin(Act::Restart, &by, ended).unwrap();
        let second = runs.begin(Act::Update("0.3.0".to_owned()), &by, || ());
        assert!(matches!(second, Err(NotBegun::Busy)), "{second:?}");
        assert_eq!(runs.going(), Some(Act::Restart));
        fs::write(dir.path().join("go"), "on\n").unwrap();
        hears(&heard);
        assert_eq!((runs.going(), runs.failure()), (None, None));
    }

    #[test]
    fn keeps_the_commands_own_words_where_it_came_to_nothing() {
        let nothing =
            |why: Option<&str>| Some(Failure::Nothing(Act::Restart, why.map(str::to_owned)));
        let came = |script| came(Act::Restart, script);
        assert_eq!(
            [
                came("echo no need"),
                came("echo asked; printf 'It is full.\\n  Nothing was changed.\\n' >&2; exit 1"),
                came("exit 1"),
                came(r"printf 'a\342\200\256b' >&2; exit 1"),
            ],
            [
                None,
                nothing(Some("It is full. Nothing was changed.")),
                nothing(None),
                nothing(None),
            ]
        );
    }

    #[test]
    fn reads_the_end_of_what_a_command_said_at_length() {
        let dir = TempDir::new("length");
        let said = dir.path().join("said");
        fs::write(&said, format!("{}an end", "a ".repeat(4000))).unwrap();
        let words = words(&said).unwrap();
        assert_eq!((words.len(), words.ends_with("a an end")), (2000, true));
    }

    #[test]
    fn a_bazhen_that_cant_be_run_leaves_nothing_going_on() {
        let dir = TempDir::new("unrun");
        let by = by(&dir, "");
        fs::remove_file(&by.bazhen).unwrap();
        let runs = Arc::new(Runs::default());
        let begun = runs.begin(Act::Restart, &by, || ());
        assert!(matches!(begun, Err(NotBegun::NotRun(_))), "{begun:?}");
        assert_eq!(runs.going(), None);
    }

    #[test]
    fn says_what_goes_on_also_while_its_command_is_being_started() {
        let dir = TempDir::new("slow");
        let by = by(&dir, "");
        let said = by.said.clone();
        // To open one of these waits for who reads it.
        let made = Command::new("mkfifo").arg(&said).status();
        assert!(made.unwrap().success());
        let runs = Arc::new(Runs::default());
        let (ended, heard) = told();
        let begins = Arc::clone(&runs);
        let begun = std::thread::spawn(move || begins.begin(Act::Restart, &by, ended));
        let (tell, says) = channel();
        std::thread::spawn(move || {
            while runs.going().is_none() {
                std::thread::sleep(Duration::from_millis(10));
            }
            tell.send(runs.going())
        });
        let going = says.recv_timeout(Duration::from_secs(3));
        assert_eq!(going, Ok(Some(Act::Restart)));
        drop(File::open(said).unwrap());
        assert!(begun.join().unwrap().is_ok());
        hears(&heard);
    }

    /// The last update of an install, from 0.1.0 to 0.2.0, that ended so.
    fn ended(ended: Ended) -> Update {
        Update {
            from: "0.1.0".to_owned(),
            to: "0.2.0".to_owned(),
            ended,
            copy: None,
            answered: false,
            asked: false,
            untouched: None,
        }
    }

    #[test]
    fn says_of_the_last_update_what_the_bazhen_that_runs_has_to_say_of_it() {
        let dir = TempDir::new("left");
        let places = Places::of_home(dir.path());
        let install = Install::begin(&places).unwrap();
        let says = |how, runs| {
            install.note(Some(&ended(how))).unwrap();
            left(&places, runs)
        };
        let cut = Some(Failure::Nothing(Act::Update("0.2.0".to_owned()), None));
        let back = Some(Failure::WentBack("0.2.0".to_owned()));
        assert_eq!(
            [
                says(Ended::WentBack, "0.1.0"),
                says(Ended::Down, "0.1.0"),
                says(Ended::Begun, "0.1.0"),
                says(Ended::GoesBack, "0.1.0"),
                says(Ended::WentBack, "0.3.0"),
                says(Ended::GoesBack, "0.3.0"),
                says(Ended::Updated, "0.2.0"),
                says(Ended::Begun, "0.2.0"),
            ],
            [
                back.clone(),
                back.clone(),
                cut,
                back,
                None,
                None,
                None,
                None
            ]
        );
    }

    #[test]
    fn a_way_back_that_a_person_asked_for_is_no_update_and_no_failure() {
        let dir = TempDir::new("asked");
        let places = Places::of_home(dir.path());
        let install = Install::begin(&places).unwrap();
        for how in [Ended::Begun, Ended::GoesBack, Ended::WentBack, Ended::Down] {
            let asked = Update {
                asked: true,
                ..ended(how)
            };
            install.note(Some(&asked)).unwrap();
            let runs = Arc::new(Runs::default());
            runs.resume(&places, "0.1.0", || {});
            assert_eq!((runs.going(), runs.failure()), (None, None), "{how:?}");
            assert_eq!(left(&places, "0.1.0"), None, "{how:?}");
        }
    }

    #[test]
    fn an_update_goes_on_until_its_command_lets_go_of_the_install() {
        let dir = TempDir::new("resumed");
        let places = Places::of_home(dir.path());
        let install = Install::begin(&places).unwrap();
        install.note(Some(&ended(Ended::Begun))).unwrap();
        let runs = Arc::new(Runs::default());
        let (tells, heard) = told();
        runs.resume(&places, "0.1.0", tells);
        assert_eq!(runs.going(), Some(Act::Update("0.2.0".to_owned())));
        assert!(heard.recv_timeout(Duration::from_millis(50)).is_err());
        install.note(Some(&ended(Ended::WentBack))).unwrap();
        drop(install);
        hears(&heard);
        assert_eq!(
            (runs.going(), runs.failure()),
            (None, Some(Failure::WentBack("0.2.0".to_owned())))
        );
        assert!(Install::begin(&places).is_ok(), "it still holds the lock");
    }
}
