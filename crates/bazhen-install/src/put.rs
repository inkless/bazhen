//! How a Bazhen is put in the install: its files whole in a folder of their own, then the link to it.
//! Whoever runs them meanwhile goes on: nothing that runs is ever written over.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use rustix::fs::{CWD, FlockOperation, RenameFlags, flock, renameat_with};
use rustix::io::Errno;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::Failed;
use crate::files::{INSTALL_MAX, State, bytes, copied, hashes_in, settled, state_of, written};
use crate::places::{COPIED, CURRENT, FRESH, INSTALL_BEFORE, OLD, Places, is_passing, is_version};

/// The file that whoever changes the install holds a lock on. It is never removed: a lock on a file that
/// is gone keeps nobody out.
pub(crate) const LOCK: &str = ".lock";
/// What [`INSTALL_BEFORE`] calls the version before.
const BEFORE: &str = "before";
/// What it calls the last update.
const UPDATE: &str = "update";

/// What became of putting a version there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Put {
    /// The very same was there, whole.
    Same,
    /// The same version was there, and a file of it was missing or changed.
    Mended,
    New,
}

/// An update that was begun, and how it ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Update {
    pub from: String,
    pub to: String,
    pub ended: Ended,
    /// The copy of the database that a way back begun puts in its place, by its path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy: Option<String>,
    /// Whether the new version answered before it ended.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub answered: bool,
    /// Whether it is a person's wish to have the version `from` again, which was in use before `to`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub asked: bool,
    /// The copy as it was before what was taken away since was carried into it, by its path. It goes once
    /// `from` runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub untouched: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Ended {
    /// It hasn't, or was cut short: the old version was about to be stopped.
    Begun,
    /// It hasn't, or was cut short: the old version was about to be put in use again.
    GoesBack,
    /// The new version runs.
    Updated,
    /// It didn't start, and the one it came from runs again.
    WentBack,
    /// Neither started.
    Down,
}

/// An install, held against every other that would change it.
#[derive(Debug)]
pub struct Install<'a> {
    pub(crate) places: &'a Places,
    /// Held until this drops, or the process ends.
    _lock: File,
}

impl<'a> Install<'a> {
    /// Begins to change the install at `places`, and clears away what a step that was cut short left.
    ///
    /// # Errors
    ///
    /// [`Failed::Busy`] where another does; or its folder can't be made.
    pub fn begin(places: &'a Places) -> Result<Self, Failed> {
        let root = &places.root;
        fs::create_dir_all(root).map_err(Failed::at(root))?;
        let path = root.join(LOCK);
        let lock = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .map_err(Failed::at(&path))?;
        match flock(&lock, FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => {}
            Err(Errno::WOULDBLOCK) => return Err(Failed::Busy),
            Err(why) => return Err(Failed::at(path)(why.into())),
        }
        let install = Self {
            places,
            _lock: lock,
        };
        install.remove(is_passing);
        Ok(install)
    }

    /// Whether the version `version` is there, each file as it was put there. It reads all of it.
    pub fn is_whole(&self, version: &str) -> bool {
        matches!(state_of(&self.places.root.join(version)), State::Whole(_))
    }

    /// Puts the files in `from` that this version knows there as `version`. Others under that version
    /// give way.
    ///
    /// # Errors
    ///
    /// Why it couldn't be done; what was there is then as it was, and nothing half made is left.
    pub fn put(&self, from: &Path, version: &str) -> Result<Put, Failed> {
        self.put_files(from, &COPIED, version)
    }

    /// The same with the files `names` of `from`, further ones of a later version's among them.
    pub(crate) fn put_files(
        &self,
        from: &Path,
        names: &[&str],
        version: &str,
    ) -> Result<Put, Failed> {
        if !is_version(version) {
            return Err(Failed::NoVersion(version.to_owned()));
        }
        let root = &self.places.root;
        let folder = root.join(version);
        let put = match state_of(&folder) {
            State::Whole(there) if there == hashes_in(from, names.iter().copied())? => {
                return Ok(Put::Same);
            }
            State::Damaged => Put::Mended,
            State::Whole(_) | State::Absent => Put::New,
        };
        let fresh = beside(&folder, FRESH);
        let placed = copied(from, names, &fresh)
            .and_then(|()| exchanged(&folder, &fresh, swapped).map_err(Failed::at(&folder)))
            .and_then(|()| settled(root));
        // What it takes the place of; or what was half made, which gives back a full disk.
        let _ = fs::remove_dir_all(&fresh);
        placed.map(|()| put)
    }

    /// Has `version`, which is there, be the one in use, and keeps in mind which was before it.
    ///
    /// # Errors
    ///
    /// Why it couldn't be done; the one in use is then as it was.
    pub fn turn(&self, version: &str) -> Result<(), Failed> {
        let root = &self.places.root;
        // Before the link, so that a cut in between names the one in use, never one long gone.
        if let Some(before) = self.places.version_in_use()
            && before != version
        {
            self.keep(BEFORE, Some(before.into()))?;
        }
        self.lead_to(version)?;
        settled(root)
    }

    /// Takes back a turn away from `version`, which then is in use again, with `before` as the one before
    /// it, as it was: else the one that was just left would be.
    ///
    /// # Errors
    ///
    /// Why the link couldn't be turned. What was before is written down after it, and may be missing: a
    /// full disk has room for a link, but not always for that.
    pub fn turn_back(&self, version: &str, before: Option<&str>) -> Result<(), Failed> {
        self.lead_to(version)?;
        let _ = self.keep(BEFORE, before.map(Into::into));
        settled(&self.places.root)
    }

    /// Writes down how far an update came, or that there was none.
    ///
    /// # Errors
    ///
    /// Why it couldn't be written; what was there is then as it was.
    pub fn note(&self, update: Option<&Update>) -> Result<(), Failed> {
        let update = update.and_then(|update| serde_json::to_value(update).ok());
        self.keep(UPDATE, update)
    }

    fn lead_to(&self, version: &str) -> Result<(), Failed> {
        let link = self.places.root.join(CURRENT);
        relinked(Path::new(version), &link, &beside(&link, FRESH)).map_err(Failed::at(&link))
    }

    /// Writes `value` down as `name`, or that there is none. What else a later version wrote there stays.
    fn keep(&self, name: &str, value: Option<Value>) -> Result<(), Failed> {
        let path = self.places.root.join(INSTALL_BEFORE);
        let mut kept = turned(self.places);
        match value {
            Some(value) => kept.insert(name.to_owned(), value),
            None => kept.remove(name),
        };
        let fresh = beside(&path, FRESH);
        let kept = written(&fresh, &format!("{}\n", Value::Object(kept)))
            .and_then(|()| fs::rename(&fresh, &path).map_err(Failed::at(&path)));
        if kept.is_err() {
            // What is left of it would be in the way of the next.
            let _ = fs::remove_file(&fresh);
        }
        kept
    }

    /// Clears away every version but the one in use and the one before it. One that can't be cleared
    /// is left for the next time.
    pub fn clear(&self) {
        let kept = [self.places.version_in_use(), before(self.places)];
        if kept.first().is_some_and(Option::is_none) {
            return;
        }
        self.remove(|name| is_version(name) && !kept.iter().flatten().any(|kept| kept == name));
    }

    /// Removes what of the root is named as `which` says.
    fn remove(&self, which: impl Fn(&str) -> bool) {
        let entries = fs::read_dir(&self.places.root).into_iter().flatten();
        for entry in entries.flatten() {
            if !entry.file_name().to_str().is_some_and(&which) {
                continue;
            }
            let path = entry.path();
            // Never through a link.
            let _ = match entry.file_type() {
                Ok(kind) if kind.is_dir() => fs::remove_dir_all(path),
                _ => fs::remove_file(path),
            };
        }
    }
}

/// What the install at `places` keeps of the versions it turned to; nothing where it can't be read.
fn turned(places: &Places) -> Map<String, Value> {
    let read = bytes(&places.root.join(INSTALL_BEFORE), INSTALL_MAX).ok();
    match read.and_then(|bytes| bazhen_json::from_slice(&bytes).ok()) {
        Some(Value::Object(kept)) => kept,
        _ => Map::new(),
    }
}

/// The version that was in use before this one, if any was. One is never before itself, as a turn that was
/// cut short or taken back may have it.
pub fn before(places: &Places) -> Option<String> {
    let kept = turned(places);
    let before = kept.get(BEFORE)?.as_str()?;
    let is_another = places.version_in_use().as_deref() != Some(before);
    (is_another && is_version(before)).then(|| before.to_owned())
}

/// The last update and how it ended, if any was made and this build can read it.
pub fn last_update(places: &Places) -> Option<Update> {
    let update = turned(places).remove(UPDATE)?;
    let update = serde_json::from_value::<Update>(update).ok()?;
    (is_version(&update.from) && is_version(&update.to)).then_some(update)
}

/// The version that a person went back from, at `places`, also as the older one is only starting. They know
/// of it, so only a newer one is news.
pub fn left(places: &Places) -> Option<String> {
    let last = last_update(places).filter(|last| last.asked)?;
    (places.version_in_use().as_deref() == Some(&last.from)).then_some(last.to)
}

/// `path` with `end` after its name.
pub(crate) fn beside(path: &Path, end: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(end);
    name.into()
}

/// Puts a link to `to` at `path`, in one step, in place of what is there, by way of one at `fresh`.
pub(crate) fn relinked(to: &Path, path: &Path, fresh: &Path) -> io::Result<()> {
    symlink(to, fresh)?;
    fs::rename(fresh, path).inspect_err(|_| {
        let _ = fs::remove_file(fresh);
    })
}

/// Has the two folders change names, in one step.
fn swapped(one: &Path, other: &Path) -> Result<(), Errno> {
    renameat_with(CWD, one, CWD, other, RenameFlags::EXCHANGE)
}

/// Puts the folder `fresh` in the place of `folder`, which is there or isn't, and leaves at `fresh`
/// what it took the place of. By `swap` there is one or the other at every moment. Where the file
/// system can't do that, the old one goes away under another name first, and is back where the new
/// one can't take its place.
fn exchanged(
    folder: &Path,
    fresh: &Path,
    swap: impl FnOnce(&Path, &Path) -> Result<(), Errno>,
) -> io::Result<()> {
    if folder.symlink_metadata().is_err() {
        return fs::rename(fresh, folder);
    }
    match swap(folder, fresh) {
        Ok(()) => return Ok(()),
        Err(Errno::INVAL | Errno::NOSYS | Errno::NOTSUP) => {}
        Err(why) => return Err(why.into()),
    }
    let old = beside(folder, OLD);
    fs::rename(folder, &old)?;
    if let Err(why) = fs::rename(fresh, folder) {
        let _ = fs::rename(&old, folder);
        return Err(why);
    }
    fs::rename(old, fresh)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{TempDir, names};

    const V: &str = "0.1.0-dev+52b92b426";

    fn places(dir: &TempDir) -> Places {
        Places::of_home(dir.path())
    }

    /// What the files of `version` say.
    fn says(places: &Places, version: &str) -> String {
        let said = fs::read_to_string(places.root.join(version).join("bazhen")).unwrap();
        said.strip_prefix("bazhen ").unwrap().to_owned()
    }

    #[test]
    fn puts_a_version_in_a_folder_of_its_own_which_counts_once_the_link_leads_there() {
        let dir = TempDir::new("put");
        let places = places(&dir);
        let install = Install::begin(&places).unwrap();
        assert_eq!(install.put(&dir.unpacked("a"), V).unwrap(), Put::New);
        assert_eq!(names(&places.root), [LOCK, V]);
        assert_eq!(places.version_in_use(), None);
        install.turn(V).unwrap();
        assert_eq!(places.version_in_use().as_deref(), Some(V));
        let program = places.in_use("bazhen").canonicalize().unwrap();
        assert_eq!(program, places.root.join(V).join("bazhen"));
        assert_eq!(names(&places.root), [LOCK, V, CURRENT]);
    }

    #[test]
    fn leaves_the_same_files_as_they_are_and_puts_others_or_damaged_ones_right() {
        let dir = TempDir::new("again");
        let places = places(&dir);
        let install = Install::begin(&places).unwrap();
        let (a, b) = (dir.unpacked("a"), dir.unpacked("b"));
        let harm = |name: &str| fs::write(places.root.join(V).join(name), "cut").unwrap();
        let mut put = vec![install.put(&a, V).unwrap(), install.put(&a, V).unwrap()];
        put.push(install.put(&b, V).unwrap());
        assert_eq!(says(&places, V), "b");
        harm("bazhen");
        assert!(!install.is_whole(V));
        put.push(install.put(&b, V).unwrap());
        assert_eq!(put, [Put::New, Put::Same, Put::New, Put::Mended]);
        assert!(install.is_whole(V));
        assert_eq!(
            (says(&places, V), names(&places.root)),
            ("b".into(), vec![LOCK.into(), V.into()])
        );
    }

    #[test]
    fn a_program_that_runs_keeps_its_file_as_its_version_is_put_right() {
        use std::os::unix::fs::MetadataExt as _;
        let dir = TempDir::new("runs");
        let places = places(&dir);
        let install = Install::begin(&places).unwrap();
        install.put(&dir.unpacked("a"), V).unwrap();
        let held = File::open(places.root.join(V).join("bazhen")).unwrap();
        install.put(&dir.unpacked("b"), V).unwrap();
        let mut said = String::new();
        io::Read::read_to_string(&mut &held, &mut said).unwrap();
        assert_eq!(said, "bazhen a");
        let now = fs::metadata(places.root.join(V).join("bazhen")).unwrap();
        assert_ne!(held.metadata().unwrap().ino(), now.ino());
    }

    #[test]
    fn a_file_system_that_exchanges_nothing_is_done_with_two_renames() {
        let dir = TempDir::new("renames");
        let (folder, fresh) = (dir.path().join(V), dir.path().join("fresh"));
        for (at, text) in [(&folder, "a"), (&fresh, "b")] {
            fs::create_dir(at).unwrap();
            fs::write(at.join("said"), text).unwrap();
        }
        let said = |at: &Path| fs::read_to_string(at.join("said")).unwrap();
        exchanged(&folder, &fresh, |_, _| Err(Errno::INVAL)).unwrap();
        assert_eq!([said(&folder), said(&fresh)], ["b", "a"]);
        fs::remove_dir_all(&fresh).unwrap();
        exchanged(&folder, &fresh, |_, _| Err(Errno::INVAL)).unwrap_err();
        assert_eq!(
            (said(&folder), names(dir.path())),
            ("b".into(), vec![V.to_owned()])
        );
        exchanged(&folder, &fresh, |_, _| Err(Errno::ACCESS)).unwrap_err();
        assert_eq!(names(dir.path()), [V]);
    }

    #[test]
    fn leaves_nothing_half_made_where_it_fails() {
        let dir = TempDir::new("fails");
        let places = places(&dir);
        let install = Install::begin(&places).unwrap();
        let (a, b) = (dir.unpacked("a"), dir.unpacked("b"));
        install.put(&a, V).unwrap();
        fs::remove_file(b.join("licences.txt")).unwrap();
        install.put(&b, V).unwrap_err();
        install.put(&b, "0.2.0").unwrap_err();
        assert_eq!(
            (says(&places, V), names(&places.root)),
            ("a".into(), vec![LOCK.into(), V.into()])
        );
    }

    #[test]
    fn clears_what_a_cut_step_left_and_nothing_else() {
        let dir = TempDir::new("cleared");
        let places = places(&dir);
        let others = ["current-2.new", "letter.new", "photos.old"];
        let passing = [
            "0.1.0.new",
            "0.1.0.old",
            "0.1.0.part",
            "0.1.0.unpacked",
            "current.new",
            "turned.json.new",
        ];
        for name in others.iter().chain(&passing) {
            fs::create_dir_all(places.root.join(name).join("in")).unwrap();
        }
        Install::begin(&places).unwrap();
        let mut kept = vec![LOCK.to_owned()];
        kept.extend(others.map(str::to_owned));
        assert_eq!(names(&places.root), kept);
    }

    #[test]
    fn keeps_the_version_in_use_and_the_one_before_it() {
        let dir = TempDir::new("two");
        let places = places(&dir);
        let install = Install::begin(&places).unwrap();
        let from = dir.unpacked("a");
        for version in ["0.1.0", "0.2.0", "0.3.0", "0.3.0"] {
            install.put(&from, version).unwrap();
            install.turn(version).unwrap();
            install.clear();
        }
        assert_eq!(before(&places).as_deref(), Some("0.2.0"));
        assert_eq!(
            names(&places.root),
            [LOCK, "0.2.0", "0.3.0", CURRENT, INSTALL_BEFORE]
        );
    }

    #[test]
    fn a_turn_taken_back_leaves_no_trace_but_how_the_update_ended() {
        let dir = TempDir::new("taken-back");
        let places = places(&dir);
        let install = Install::begin(&places).unwrap();
        let from = dir.unpacked("a");
        for version in ["0.1.0", "0.2.0", "0.3.0"] {
            install.put(&from, version).unwrap();
        }
        install.turn("0.1.0").unwrap();
        install.turn("0.2.0").unwrap();
        let had = before(&places);
        install.turn("0.3.0").unwrap();
        assert_eq!(before(&places).as_deref(), Some("0.2.0"));
        install.turn_back("0.2.0", had.as_deref()).unwrap();
        let now = || (places.version_in_use(), before(&places));
        let two = |one: &str, other: &str| (Some(one.to_owned()), Some(other.to_owned()));
        assert_eq!(now(), two("0.2.0", "0.1.0"));
        assert_eq!(last_update(&places), None);
        let update = Update {
            from: "0.2.0".to_owned(),
            to: "0.3.0".to_owned(),
            ended: Ended::GoesBack,
            copy: Some("/data/copy.db".to_owned()),
            answered: true,
            asked: false,
            untouched: None,
        };
        install.note(Some(&update)).unwrap();
        assert_eq!(
            (last_update(&places), now()),
            (Some(update.clone()), two("0.2.0", "0.1.0"))
        );
        assert_eq!(left(&places), None, "it didn't start");
        let asked = |from: &str, to: &str| Update {
            from: from.to_owned(),
            to: to.to_owned(),
            asked: true,
            ..update.clone()
        };
        install.note(Some(&asked("0.2.0", "0.3.0"))).unwrap();
        assert_eq!(left(&places).as_deref(), Some("0.3.0"));
        install.note(Some(&asked("0.1.0", "0.2.0"))).unwrap();
        assert_eq!(left(&places), None, "it was never left");
        install.note(None).unwrap();
        assert_eq!(
            (last_update(&places), now().1),
            (None, Some("0.1.0".to_owned()))
        );
        // The first of all had none before it, and a note that couldn't be written names itself.
        install.turn("0.1.0").unwrap();
        install.turn_back("0.2.0", None).unwrap();
        assert_eq!(now(), (Some("0.2.0".to_owned()), None));
        install.keep(BEFORE, Some("0.2.0".into())).unwrap();
        assert_eq!(now(), (Some("0.2.0".to_owned()), None));
    }

    #[test]
    fn a_note_that_couldnt_be_written_leaves_nothing_in_the_way_of_the_next() {
        let dir = TempDir::new("noted");
        let places = places(&dir);
        let install = Install::begin(&places).unwrap();
        let notes = places.root.join(INSTALL_BEFORE);
        fs::create_dir(&notes).unwrap();
        let keeps = || install.keep(BEFORE, Some("0.1.0".into()));
        assert!(keeps().is_err());
        assert!(!beside(&notes, FRESH).exists());
        fs::remove_dir(&notes).unwrap();
        keeps().unwrap();
        assert_eq!(before(&places).as_deref(), Some("0.1.0"));
    }

    #[test]
    fn clears_no_version_where_none_is_in_use_and_keeps_what_a_later_bazhen_wrote() {
        let dir = TempDir::new("later");
        let places = places(&dir);
        let install = Install::begin(&places).unwrap();
        let from = dir.unpacked("a");
        install.put(&from, "0.1.0").unwrap();
        install.put(&from, "0.2.0").unwrap();
        install.clear();
        assert_eq!(names(&places.root), [LOCK, "0.1.0", "0.2.0"]);
        fs::write(
            places.root.join(INSTALL_BEFORE),
            r#"{"later": 1, "before": "../x"}"#,
        )
        .unwrap();
        assert_eq!(before(&places), None);
        install.turn("0.1.0").unwrap();
        install.turn("0.2.0").unwrap();
        let kept = turned(&places);
        assert_eq!(
            Value::Object(kept),
            serde_json::json!({ "later": 1, "before": "0.1.0" })
        );
    }

    #[test]
    fn lets_one_change_it_at_a_time() {
        let dir = TempDir::new("lock");
        let places = places(&dir);
        let first = Install::begin(&places).unwrap();
        let second = Install::begin(&places).unwrap_err();
        assert!(matches!(second, Failed::Busy), "{second}");
        drop(first);
        Install::begin(&places).unwrap();
    }

    #[test]
    fn takes_no_version_that_would_lead_elsewhere_and_says_where_it_cannot_write() {
        let dir = TempDir::new("elsewhere");
        let at = places(&dir);
        let install = Install::begin(&at).unwrap();
        let why = install.put(&dir.unpacked("a"), "../0.1.0").unwrap_err();
        assert_eq!(why.to_string(), r#""../0.1.0" isn't a version"#);
        let home = dir.path().join("other");
        fs::create_dir(&home).unwrap();
        fs::write(home.join(".local"), "").unwrap();
        let there = Places::of_home(&home);
        let why = Install::begin(&there).unwrap_err().to_string();
        let said = format!(
            "{} can't be written: a file is where a folder has to be.",
            there.root.display()
        );
        assert_eq!(why, said);
    }
}
