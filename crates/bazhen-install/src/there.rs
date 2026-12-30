//! Which Bazhen is installed by now where the one that runs came from: after an update that nobody
//! restarted for, as `brew upgrade` leaves it, that is another.

use std::fs;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use bazhen_protocol::views::ThisBazhen;

use crate::lasting::lasting;
use crate::places::{Places, is_version};

/// Which file it is, and as of when: another once a program was replaced.
type Mark = (u64, u64, i64, i64);

/// The place that the Bazhen that runs was started from.
#[derive(Debug)]
pub struct There {
    /// The version that runs.
    runs: String,
    kept: Kept,
}

#[derive(Debug)]
enum Kept {
    /// By Bazhen itself, whose link says which is in use.
    Here(Places),
    /// By another program, which only the `bazhen` it put there can say the version of.
    Else {
        bazhen: PathBuf,
        /// The one that was there as this one started.
        first: Mark,
        /// The last one asked: it is asked once.
        asked: Mutex<Option<Asked>>,
    },
}

#[derive(Debug)]
struct Asked {
    of: Mark,
    /// Its version, once it says one. It is left alone however long that takes.
    answer: Receiver<String>,
    version: Option<String>,
}

/// How long a look waits for a program's answer. One that comes later is found by the next look: a Mac
/// checks a program before its first start.
const WAITED: Duration = Duration::from_secs(5);

impl There {
    /// That of `this`, read at its start, before anything can have replaced it. None for a checkout,
    /// where each build would count.
    pub fn of(this: &ThisBazhen) -> Option<Self> {
        if this.checkout {
            return None;
        }
        let folder = Path::new(&this.folder);
        let kept = if let Some(places) = Places::around(folder) {
            Kept::Here(places)
        } else {
            let bazhen = lasting(&folder.join("bazhen"));
            let first = mark(&bazhen)?;
            Kept::Else {
                bazhen,
                first,
                asked: Mutex::default(),
            }
        };
        Some(Self {
            runs: this.version.clone(),
            kept,
        })
    }

    /// The path of the `bazhen` there, which lasts past an update.
    pub fn bazhen(&self) -> PathBuf {
        match &self.kept {
            Kept::Here(places) => places.in_use("bazhen"),
            Kept::Else { bazhen, .. } => bazhen.clone(),
        }
    }

    /// Where this Bazhen's versions are, for an install of its own.
    pub fn places(&self) -> Option<&Places> {
        match &self.kept {
            Kept::Here(places) => Some(places),
            Kept::Else { .. } => None,
        }
    }

    /// The version that is installed, where it is another than the one that runs. It blocks, for five
    /// seconds at most. In the middle of an upgrade, with the program missing or half there, it says none.
    pub fn another(&self) -> Option<String> {
        self.another_within(WAITED)
    }

    fn another_within(&self, limit: Duration) -> Option<String> {
        let installed = match &self.kept {
            Kept::Here(places) => places.version_in_use()?,
            Kept::Else {
                bazhen,
                first,
                asked,
            } => {
                let now = mark(bazhen).filter(|now| now != first)?;
                let mut asked = asked.lock().unwrap_or_else(PoisonError::into_inner);
                if asked.as_ref().is_none_or(|last| last.of != now) {
                    let answer = ask(bazhen);
                    *asked = Some(Asked {
                        of: now,
                        answer,
                        version: None,
                    });
                }
                let last = asked.as_mut()?;
                if last.version.is_none() {
                    match last.answer.recv_timeout(limit) {
                        Ok(version) => last.version = Some(version),
                        Err(RecvTimeoutError::Timeout) => {}
                        // It ended without one, as where it is half there: the next look asks again.
                        Err(RecvTimeoutError::Disconnected) => *asked = None,
                    }
                }
                asked.as_ref()?.version.clone()?
            }
        };
        (installed != self.runs).then_some(installed)
    }
}

fn mark(program: &Path) -> Option<Mark> {
    let file = fs::metadata(program).ok()?;
    Some((file.dev(), file.ino(), file.mtime(), file.mtime_nsec()))
}

/// Has a thread ask the program `bazhen` for its version, which nobody has to wait for.
fn ask(bazhen: &Path) -> Receiver<String> {
    let (answers, answer) = channel();
    let bazhen = bazhen.to_owned();
    // Without a thread there is no answer either.
    let _ = thread::Builder::new().spawn(move || version_of(&bazhen).map(|its| answers.send(its)));
    answer
}

/// What the program `bazhen` says its version is.
fn version_of(bazhen: &Path) -> Option<String> {
    let said = Command::new(bazhen)
        .arg("--version")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let said = String::from_utf8(said.stdout).ok()?;
    let version = said.trim_end().strip_prefix("bazhen ")?;
    is_version(version).then(|| version.to_owned())
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::{PermissionsExt as _, symlink};

    use bazhen_protocol::daemon::InstalledBy;

    use super::*;
    use crate::testing::TempDir;

    fn this(folder: &Path, by: InstalledBy, checkout: bool) -> ThisBazhen {
        ThisBazhen {
            version: "0.2.0".to_owned(),
            folder: folder.to_str().unwrap().to_owned(),
            by: Some(by),
            checkout,
        }
    }

    /// Has the `bazhen` in `folder` be another file, which says `said` and that it was asked.
    fn put(folder: &Path, said: &str) {
        fs::create_dir_all(folder).unwrap();
        let (fresh, asked) = (folder.join("fresh"), folder.join("asked"));
        let script = format!(
            "#!/bin/sh\necho \"$1\" >>'{}'\necho '{said}'\n",
            asked.display()
        );
        fs::write(&fresh, script).unwrap();
        fs::set_permissions(&fresh, fs::Permissions::from_mode(0o755)).unwrap();
        fs::rename(&fresh, folder.join("bazhen")).unwrap();
    }

    #[test]
    fn goes_by_the_link_of_an_install_of_its_own() {
        let dir = TempDir::new("there-own");
        let places = Places::of_home(dir.path());
        let folder = places.root.join("0.2.0");
        fs::create_dir_all(&folder).unwrap();
        let link = places.root.join("current");
        symlink("0.2.0", &link).unwrap();
        let there = There::of(&this(&folder, InstalledBy::Bazhen, false)).unwrap();
        let before = there.another();
        fs::remove_file(&link).unwrap();
        let gone = there.another();
        symlink("0.3.0", &link).unwrap();
        assert_eq!(
            [before, gone, there.another()],
            [None, None, Some("0.3.0".to_owned())]
        );
        assert_eq!(
            (there.places(), there.bazhen()),
            (Some(&places), link.join("bazhen"))
        );
    }

    #[test]
    fn asks_a_program_that_another_put_there_once_for_each_that_takes_its_place() {
        let dir = TempDir::new("there-npm");
        let folder = dir.path().join("node_modules/bazhen");
        put(&folder, "bazhen 0.2.0");
        let there = There::of(&this(&folder, InstalledBy::Npm, false)).unwrap();
        let mut said = vec![there.another()];
        fs::remove_file(folder.join("bazhen")).unwrap();
        said.push(there.another());
        put(&folder, "half of it");
        said.push(there.another());
        put(&folder, "bazhen 0.3.0");
        said.extend([there.another(), there.another()]);
        put(&folder, "bazhen 0.2.0");
        said.push(there.another());
        let newer = Some("0.3.0".to_owned());
        assert_eq!(said, [None, None, None, newer.clone(), newer, None]);
        let asked = fs::read_to_string(folder.join("asked")).unwrap();
        assert_eq!(asked, "--version\n".repeat(3));
    }

    #[test]
    fn waits_no_longer_than_it_may_for_a_program_and_finds_its_late_answer() {
        let dir = TempDir::new("there-late");
        let install = StandIn::that("", dir.path()).unwrap();
        let there = There::of(&install.this()).unwrap();
        let script = "echo \"$1\" >>asked; while [ -e asked ] && [ ! -e go ]; do sleep 0.02; done; \
                      echo bazhen 0.3.0";
        install.put(script).unwrap();
        let soon = Duration::from_millis(50);
        let early = [there.another_within(soon), there.another_within(soon)];
        fs::write(dir.path().join("go"), "").unwrap();
        assert_eq!(
            (early, there.another()),
            ([None, None], Some("0.3.0".to_owned()))
        );
        let asked = fs::read_to_string(dir.path().join("asked")).unwrap();
        assert_eq!(asked, "--version\n");
    }

    #[test]
    fn follows_homebrews_link_into_the_folder_of_the_next_version() {
        let dir = TempDir::new("there-brew");
        let cellar = |version: &str| dir.path().join(format!("Cellar/bazhen/{version}/libexec"));
        put(&cellar("0.2.0"), "bazhen 0.2.0");
        put(&cellar("0.3.0"), "bazhen 0.3.0");
        let link = dir.path().join("opt/bazhen");
        fs::create_dir(dir.path().join("opt")).unwrap();
        symlink("../Cellar/bazhen/0.2.0", &link).unwrap();
        let there = There::of(&this(&cellar("0.2.0"), InstalledBy::Homebrew, false)).unwrap();
        let before = there.another();
        fs::remove_file(&link).unwrap();
        symlink("../Cellar/bazhen/0.3.0", &link).unwrap();
        assert_eq!((before, there.another()), (None, Some("0.3.0".to_owned())));
        assert_eq!(there.bazhen(), link.join("libexec/bazhen"));
    }

    #[test]
    fn says_nothing_of_a_checkout() {
        let dir = TempDir::new("there-checkout");
        put(dir.path(), "bazhen 0.3.0");
        let of = |checkout| There::of(&this(dir.path(), InstalledBy::Archive, checkout)).is_some();
        assert_eq!([of(false), of(true)], [true, false]);
    }
}
