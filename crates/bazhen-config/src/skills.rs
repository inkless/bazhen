//! The person's skills as each harness reads them: a folder of the daemon's own, whose links lead to
//! theirs, so that a skill's text and the files beside it are always the person's. It is brought up
//! to date as an agent starts. Codex and Claude Code go on reading it for as long as an agent of
//! theirs runs, so a link that belongs there never goes, not for a moment.

use std::collections::BTreeMap;
use std::fmt;
use std::io::ErrorKind;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use bazhen_client::errno_name;
use bazhen_harness::{SkillFolders, skill_links, skills_manifest};
use bazhen_protocol::presets::PresetProblem;

use crate::launchers::write_private;
use crate::private_dir::ensure_private_dir;

/// Each skill there is now, by name, with the folder it is in; none where that can't be known, and
/// what an earlier start linked stays.
pub type SkillsNow = Arc<dyn Fn() -> Option<BTreeMap<String, PathBuf>> + Send + Sync>;

/// What a start gives its agent of the person's skills. By default there are none.
#[derive(Clone, Default)]
pub struct GivenSkills(Option<Arc<Given>>);

struct Given {
    now: SkillsNow,
    links: Links,
}

impl fmt::Debug for GivenSkills {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let dir = self.0.as_ref().map(|given| &given.links.dir);
        f.debug_tuple("GivenSkills").field(&dir).finish()
    }
}

impl GivenSkills {
    /// Those `now` reads, linked in the folder `dir`, which is the daemon's own and private to `uid`.
    #[must_use]
    pub fn new(now: SkillsNow, dir: PathBuf, uid: u32) -> Self {
        let links = Links {
            dir,
            uid,
            problems: Mutex::default(),
        };
        Self(Some(Arc::new(Given { now, links })))
    }

    /// The folders a start may name now; none where there is no skill. It reads and writes files, so
    /// never call it on the async threads.
    #[must_use]
    pub fn folders(&self) -> Option<SkillFolders> {
        let given = self.0.as_ref()?;
        given.links.bring(&given.now)
    }

    /// What the last start found in the way of a link.
    #[must_use]
    pub fn problems(&self) -> Vec<PresetProblem> {
        self.0.as_ref().map_or_else(Vec::new, |given| {
            let problems = given.links.problems.lock();
            problems.unwrap_or_else(PoisonError::into_inner).clone()
        })
    }
}

struct Links {
    dir: PathBuf,
    uid: u32,
    /// Held while the links are brought up to date, so that one start at a time does it, each by the
    /// skills as they are then.
    problems: Mutex<Vec<PresetProblem>>,
}

impl Links {
    fn bring(&self, now: &SkillsNow) -> Option<SkillFolders> {
        let mut problems = self.problems.lock().unwrap_or_else(PoisonError::into_inner);
        let skills = now()?;
        problems.clear();
        // With no skill ever, nothing is made; with none any more, what was linked goes.
        if skills.is_empty() && !self.dir.exists() {
            return None;
        }
        let [plugin, named] = ["plugin", "named"].map(|folder| self.dir.join(folder));
        let brought = self
            .make(&plugin, &named)
            .and_then(|()| self.link(&plugin, &named, &skills, &mut problems));
        if let Err((path, problem)) = brought {
            tracing::warn!("bazhen: agents start without your skills: {path}: {problem}");
            problems.push(PresetProblem {
                file: path,
                problem: format!("{problem}; agents start without your skills"),
            });
            return None;
        }
        let [plugin, named] = [plugin, named].map(|path| path.to_str().map(str::to_owned));
        (!skills.is_empty()).then_some(SkillFolders {
            plugin: plugin?,
            named: named?,
        })
    }

    /// Makes the folders the links are in, and the file that makes the one a plugin.
    fn make(&self, plugin: &Path, named: &Path) -> Result<(), (String, String)> {
        for dir in [&self.dir, plugin, &plugin.join("skills"), named] {
            ensure_private_dir(dir, self.uid)
                .map_err(|err| (dir.display().to_string(), err.to_string()))?;
        }
        let manifest = skills_manifest();
        let path = plugin.join(manifest.path);
        if std::fs::read_to_string(&path).is_ok_and(|text| text == manifest.text) {
            return Ok(());
        }
        write_private(&path, &manifest.text, self.uid).map_err(|err| failed(&path, &err))
    }

    /// Links each of `skills` in both folders, and lets go of each link to one that is no more.
    fn link(
        &self,
        plugin: &Path,
        named: &Path,
        skills: &BTreeMap<String, PathBuf>,
        problems: &mut Vec<PresetProblem>,
    ) -> Result<(), (String, String)> {
        let mut wanted = BTreeMap::new();
        for (name, folder) in skills {
            let [in_plugin, by_name] = skill_links(name);
            wanted.insert(plugin.join(in_plugin), folder);
            wanted.insert(named.join(by_name), folder);
        }
        let mut in_the_way = |path: &Path| {
            problems.push(PresetProblem {
                file: path.display().to_string(),
                problem: "it isn't a link Bazhen made, so it stays: move it out of this folder, \
                          which is Bazhen's own"
                    .to_owned(),
            });
        };
        for (path, folder) in &wanted {
            match std::fs::read_link(path) {
                Ok(target) if target == **folder => {}
                // Renamed over the old one, or into a place where nothing is.
                Ok(_) => self.put(path, folder)?,
                Err(err) if err.kind() == ErrorKind::NotFound => self.put(path, folder)?,
                Err(err) if err.kind() == ErrorKind::InvalidInput => in_the_way(path),
                Err(err) => return Err(failed(path, &err)),
            }
        }
        for dir in [&plugin.join("skills"), named] {
            for entry in std::fs::read_dir(dir).map_err(|err| failed(dir, &err))? {
                let entry = entry.map_err(|err| failed(dir, &err))?;
                let path = entry.path();
                if wanted.contains_key(&path) {
                    continue;
                }
                let kind = entry.file_type().map_err(|err| failed(&path, &err))?;
                if !kind.is_symlink() {
                    in_the_way(&path);
                } else if let Err(err) = std::fs::remove_file(&path) {
                    return Err(failed(&path, &err));
                }
            }
        }
        Ok(())
    }

    fn put(&self, path: &Path, folder: &Path) -> Result<(), (String, String)> {
        let partial = self.dir.join("link.tmp");
        match std::fs::remove_file(&partial) {
            Err(err) if err.kind() != ErrorKind::NotFound => return Err(failed(&partial, &err)),
            _ => {}
        }
        symlink(folder, &partial)
            .and_then(|()| std::fs::rename(&partial, path))
            .map_err(|err| failed(path, &err))
    }
}

fn failed(path: &Path, err: &std::io::Error) -> (String, String) {
    (path.display().to_string(), errno_name(err).to_owned())
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;
    use crate::testing::TempDir;

    /// Skills that a test changes, and what a start is given of them.
    struct World {
        dir: TempDir,
        skills: Arc<Mutex<Option<BTreeMap<String, PathBuf>>>>,
        given: GivenSkills,
    }

    impl World {
        fn new(names: &[&str]) -> Self {
            let dir = TempDir::new("skills");
            let skills = Arc::new(Mutex::new(None));
            let read = Arc::clone(&skills);
            let now: SkillsNow = Arc::new(move || read.lock().unwrap().clone());
            let uid = rustix::process::getuid().as_raw();
            let given = GivenSkills::new(now, dir.path().join("state"), uid);
            let world = Self { dir, skills, given };
            world.are(names);
            world
        }

        fn are(&self, names: &[&str]) {
            let folder =
                |name: &&str| ((*name).to_owned(), self.dir.path().join("mine").join(name));
            *self.skills.lock().unwrap() = Some(names.iter().map(folder).collect());
        }

        fn state(&self) -> PathBuf {
            self.dir.path().join("state")
        }

        /// The names in both folders, each with the last part of what it links to.
        fn links(&self) -> [Vec<String>; 2] {
            ["plugin/skills", "named"].map(|folder| {
                let entries = std::fs::read_dir(self.state().join(folder)).unwrap();
                let mut links: Vec<String> = entries
                    .map(|entry| {
                        let path = entry.unwrap().path();
                        let name = path.file_name().unwrap().to_str().unwrap().to_owned();
                        std::fs::read_link(&path).map_or(name.clone(), |to| {
                            format!("{name} -> {}", to.file_name().unwrap().display())
                        })
                    })
                    .collect();
                links.sort();
                links
            })
        }
    }

    #[test]
    fn makes_nothing_where_there_was_never_a_skill() {
        let world = World::new(&[]);
        assert_eq!(world.given.folders(), None);
        assert!(!world.state().exists());
        assert_eq!(GivenSkills::default().folders(), None);
    }

    #[test]
    fn links_each_skill_as_a_harness_reads_it_and_follows_what_is_added_and_removed() {
        let world = World::new(&["ask", "note"]);
        let folders = world.given.folders().unwrap();
        let at = |folder: &str| world.state().join(folder).to_str().unwrap().to_owned();
        assert_eq!([folders.plugin, folders.named], [at("plugin"), at("named")]);
        assert_eq!(
            world.links(),
            [
                vec!["ask -> ask".to_owned(), "note -> note".to_owned()],
                vec![
                    "bazhen:ask -> ask".to_owned(),
                    "bazhen:note -> note".to_owned()
                ],
            ]
        );
        let manifest = world.state().join("plugin/.claude-plugin/plugin.json");
        assert_eq!(
            std::fs::read_to_string(manifest).unwrap(),
            skills_manifest().text
        );
        world.are(&["note", "plan"]);
        assert!(world.given.folders().is_some());
        assert_eq!(world.links()[0], ["note -> note", "plan -> plan"]);
        world.are(&[]);
        assert_eq!(world.given.folders(), None);
        assert_eq!(world.links(), [Vec::<String>::new(), Vec::new()]);
        assert_eq!(world.given.problems(), []);
    }

    #[test]
    fn a_link_that_leads_elsewhere_is_led_to_the_skill_and_unread_skills_change_no_link() {
        let world = World::new(&["ask"]);
        assert!(world.given.folders().is_some());
        let link = world.state().join("plugin/skills/ask");
        std::fs::remove_file(&link).unwrap();
        symlink("/nowhere/old", &link).unwrap();
        assert!(world.given.folders().is_some());
        assert_eq!(world.links()[0], ["ask -> ask"]);
        *world.skills.lock().unwrap() = None;
        assert_eq!(world.given.folders(), None);
        assert_eq!(world.links()[0], ["ask -> ask"]);
    }

    #[test]
    fn what_isnt_a_link_stays_and_is_named() {
        let world = World::new(&["ask", "note"]);
        assert!(world.given.folders().is_some());
        let skills = world.state().join("plugin/skills");
        std::fs::write(skills.join("mine.md"), "mine").unwrap();
        std::fs::remove_file(skills.join("ask")).unwrap();
        std::fs::create_dir(skills.join("ask")).unwrap();
        assert!(world.given.folders().is_some());
        assert_eq!(world.links()[0], ["ask", "mine.md", "note -> note"]);
        let named: Vec<PathBuf> = world
            .given
            .problems()
            .into_iter()
            .map(|problem| problem.file.into())
            .collect();
        assert_eq!(named, [skills.join("ask"), skills.join("mine.md")]);
    }

    /// A harness reads the folder while other starts bring it up to date.
    #[test]
    fn a_link_that_belongs_there_is_there_at_every_moment_of_other_starts() {
        let world = World::new(&["ask", "note"]);
        assert!(world.given.folders().is_some());
        let links = ["plugin/skills/ask", "named/bazhen:ask"].map(|link| world.state().join(link));
        let over = AtomicBool::new(false);
        let missing = std::thread::scope(|scope| {
            let reading = scope.spawn(|| {
                let mut missing = 0;
                while !over.load(Ordering::Relaxed) {
                    let gone = |link: &PathBuf| std::fs::read_link(link).is_err();
                    missing += links.iter().filter(|link| gone(link)).count();
                }
                missing
            });
            let starts = [["ask", "note"], ["ask", "plan"]].map(|names| {
                let world = &world;
                scope.spawn(move || {
                    for _ in 0..200 {
                        world.are(&names);
                        assert!(world.given.folders().is_some());
                    }
                })
            });
            for start in starts {
                start.join().unwrap();
            }
            over.store(true, Ordering::Relaxed);
            reading.join().unwrap()
        });
        assert_eq!(missing, 0);
    }
}
