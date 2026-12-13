//! The Rust test targets a branch moved whole, into another crate or under another name. Nextest
//! names a test by its target, so each test of such a target lists at HEAD under a name the base
//! doesn't have; it is still the base's test, when every file of the target moved unchanged.

use std::collections::{BTreeMap, BTreeSet};

use crate::changes::Change;
use crate::nextest::RustTest;

/// Where an integration test target's files live: the folder `crates/<crate>/tests/<bin>/`, or
/// the one file `crates/<crate>/tests/<bin>.rs`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct TargetRoot {
    /// The crate's folder, `crates/<crate>`.
    pub krate: String,
    pub bin: String,
    pub folder: bool,
}

impl TargetRoot {
    /// The root of the target `path` belongs to, and `path` within it: empty for a one-file target.
    #[must_use]
    pub fn of(path: &str) -> Option<(Self, String)> {
        let (krate, rest) = path.strip_prefix("crates/")?.split_once('/')?;
        let rest = rest.strip_prefix("tests/")?;
        let (bin, within, folder) = match rest.split_once('/') {
            Some((bin, within)) => (bin, within, true),
            None => (rest.strip_suffix(".rs")?, "", false),
        };
        if krate.is_empty() || bin.is_empty() || (folder && within.is_empty()) {
            return None;
        }
        let root = Self {
            krate: format!("crates/{krate}"),
            bin: bin.to_owned(),
            folder,
        };
        Some((root, within.to_owned()))
    }

    /// The path `git ls-tree` lists the target's files under.
    #[must_use]
    pub fn path(&self) -> String {
        if self.folder {
            format!("{}/tests/{}/", self.krate, self.bin)
        } else {
            format!("{}/tests/{}.rs", self.krate, self.bin)
        }
    }
}

/// Which side of the branch a lookup reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Base,
    Head,
}

/// Each target HEAD has that is a base target moved whole, mapped to that base target: every file
/// `files` gives for the base's root was renamed with nothing changed, to the same place within
/// HEAD's root, and HEAD's root has no other file. A target split between two, or two merged into
/// one, is no move.
#[must_use]
pub fn moved_targets(
    changes: &[Change],
    files: &dyn Fn(Side, &TargetRoot) -> BTreeSet<String>,
) -> BTreeMap<TargetRoot, TargetRoot> {
    let mut pairs: BTreeMap<(TargetRoot, TargetRoot), BTreeSet<(String, String)>> = BTreeMap::new();
    for c in changes
        .iter()
        .filter(|c| c.status == 'R' && c.similarity == Some(100))
    {
        let Some(old) = c.old_path.as_deref() else {
            continue;
        };
        let (Some((from, from_within)), Some((to, to_within))) =
            (TargetRoot::of(old), TargetRoot::of(&c.path))
        else {
            continue;
        };
        if from.folder == to.folder && from_within == to_within {
            pairs
                .entry((from, to))
                .or_default()
                .insert((old.to_owned(), c.path.clone()));
        }
    }
    pairs
        .iter()
        .filter(|((from, to), renamed)| {
            let olds: BTreeSet<String> = renamed.iter().map(|(old, _)| old.clone()).collect();
            let news: BTreeSet<String> = renamed.iter().map(|(_, new)| new.clone()).collect();
            files(Side::Base, from) == olds && files(Side::Head, to) == news
        })
        .map(|((from, to), _)| (to.clone(), from.clone()))
        .collect()
}

/// Splits the tests HEAD adds into those a moved target holds, which the base has under the
/// target it moved from, and the rest. `moved` maps a target name at HEAD to its name at the base,
/// as nextest names them; each base test is taken by one HEAD test at most.
#[must_use]
pub fn moved_tests(
    added: Vec<RustTest>,
    at_base: &[String],
    moved: &BTreeMap<String, String>,
) -> (Vec<RustTest>, Vec<RustTest>) {
    let mut left: BTreeMap<&str, usize> = BTreeMap::new();
    for id in at_base {
        *left.entry(id).or_default() += 1;
    }
    added.into_iter().partition(|t| {
        let Some(from) = moved.get(&t.target) else {
            return false;
        };
        let id = format!("{from} {}", t.path);
        match left.get_mut(id.as_str()) {
            Some(n) if *n > 0 => {
                *n -= 1;
                true
            }
            _ => false,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn renamed(old: &str, new: &str, similarity: u8) -> Change {
        Change {
            status: 'R',
            path: new.to_owned(),
            old_path: Some(old.to_owned()),
            similarity: Some(similarity),
        }
    }

    fn root(path: &str) -> TargetRoot {
        TargetRoot::of(path).map(|(root, _)| root).unwrap()
    }

    /// The files each side holds, by path, as `git ls-tree` would list them under a root.
    fn tree(base: &[&str], head: &[&str]) -> impl Fn(Side, &TargetRoot) -> BTreeSet<String> {
        let base: Vec<String> = base.iter().map(|p| (*p).to_owned()).collect();
        let head: Vec<String> = head.iter().map(|p| (*p).to_owned()).collect();
        move |side, root| {
            let under = root.path();
            let listed = if side == Side::Base { &base } else { &head };
            listed
                .iter()
                .filter(|p| {
                    if root.folder {
                        p.starts_with(&under)
                    } else {
                        **p == under
                    }
                })
                .cloned()
                .collect()
        }
    }

    const API_MAIN: &str = "crates/a/tests/api/main.rs";
    const API_LAUNCH: &str = "crates/a/tests/api/launch.rs";
    const API_PACKAGE: &str = "crates/a/tests/api/package.json";
    const MOVED_MAIN: &str = "crates/b/tests/api/main.rs";
    const MOVED_LAUNCH: &str = "crates/b/tests/api/launch.rs";
    const MOVED_PACKAGE: &str = "crates/b/tests/api/package.json";

    fn api_moved(launch_similarity: u8) -> Vec<Change> {
        vec![
            renamed(API_MAIN, MOVED_MAIN, 100),
            renamed(API_LAUNCH, MOVED_LAUNCH, launch_similarity),
            renamed(API_PACKAGE, MOVED_PACKAGE, 100),
        ]
    }

    #[test]
    fn reads_the_target_a_test_file_belongs_to_and_its_place_in_it() {
        assert_eq!(
            [
                "crates/a/tests/api/support/daemon.rs",
                "crates/a/tests/signals.rs",
                "crates/a/tests/api/package.json",
                "crates/a/src/lib.rs",
                "crates/a/tests/notes.md",
                "crates/a/tests/api/",
                "tests/e2e/x.rs",
            ]
            .map(|p| TargetRoot::of(p).map(|(r, within)| (r.path(), within))),
            [
                Some((
                    "crates/a/tests/api/".to_owned(),
                    "support/daemon.rs".to_owned()
                )),
                Some(("crates/a/tests/signals.rs".to_owned(), String::new())),
                Some(("crates/a/tests/api/".to_owned(), "package.json".to_owned())),
                None,
                None,
                None,
                None,
            ]
        );
    }

    #[test]
    fn takes_a_target_moved_whole_and_unchanged_into_another_crate_as_moved() {
        let files = tree(
            &[
                API_MAIN,
                API_LAUNCH,
                API_PACKAGE,
                "crates/a/tests/refusals.rs",
            ],
            &[
                MOVED_MAIN,
                MOVED_LAUNCH,
                MOVED_PACKAGE,
                "crates/b/tests/refusals.rs",
            ],
        );
        let mut changes = api_moved(100);
        changes.push(renamed(
            "crates/a/tests/refusals.rs",
            "crates/b/tests/refusals.rs",
            100,
        ));
        assert_eq!(
            moved_targets(&changes, &files),
            BTreeMap::from([
                (root(MOVED_MAIN), root(API_MAIN)),
                (
                    root("crates/b/tests/refusals.rs"),
                    root("crates/a/tests/refusals.rs")
                ),
            ])
        );
    }

    #[test]
    fn takes_no_target_as_moved_when_any_of_its_files_changed_stayed_or_gained_a_neighbour() {
        let base = [API_MAIN, API_LAUNCH, API_PACKAGE];
        let head = [MOVED_MAIN, MOVED_LAUNCH, MOVED_PACKAGE];
        let left_behind = [
            API_MAIN,
            API_LAUNCH,
            API_PACKAGE,
            "crates/a/tests/api/kept.rs",
        ];
        let gained = [
            MOVED_MAIN,
            MOVED_LAUNCH,
            MOVED_PACKAGE,
            "crates/b/tests/api/new.rs",
        ];
        assert_eq!(
            [
                moved_targets(&api_moved(99), &tree(&base, &head)),
                moved_targets(&api_moved(100), &tree(&left_behind, &head)),
                moved_targets(&api_moved(100), &tree(&base, &gained)),
            ],
            [BTreeMap::new(), BTreeMap::new(), BTreeMap::new()]
        );
    }

    #[test]
    fn takes_no_target_as_moved_when_its_files_land_elsewhere_in_it_or_in_two_targets() {
        let base = [API_MAIN, API_LAUNCH];
        let regrouped = [
            "crates/b/tests/api/main.rs",
            "crates/b/tests/api/sub/launch.rs",
        ];
        let split = [MOVED_MAIN, "crates/c/tests/api/launch.rs"];
        assert_eq!(
            [
                moved_targets(
                    &[
                        renamed(API_MAIN, MOVED_MAIN, 100),
                        renamed(API_LAUNCH, "crates/b/tests/api/sub/launch.rs", 100),
                    ],
                    &tree(&base, &regrouped),
                ),
                moved_targets(
                    &[
                        renamed(API_MAIN, MOVED_MAIN, 100),
                        renamed(API_LAUNCH, "crates/c/tests/api/launch.rs", 100),
                    ],
                    &tree(&base, &split),
                ),
            ],
            [BTreeMap::new(), BTreeMap::new()]
        );
    }

    fn test(target: &str, path: &str) -> RustTest {
        RustTest {
            target: target.to_owned(),
            path: path.to_owned(),
        }
    }

    #[test]
    fn counts_a_moved_target_s_test_as_the_base_s_only_once_and_only_when_the_base_has_it() {
        let moved = BTreeMap::from([("b::api".to_owned(), "a::api".to_owned())]);
        let at_base = ["a::api launch::starts".to_owned(), "a::lib x".to_owned()];
        let added = vec![
            test("b::api", "launch::starts"),
            test("b::api", "launch::starts"),
            test("b::api", "launch::added_since"),
            test("c::api", "launch::starts"),
        ];
        assert_eq!(
            moved_tests(added, &at_base, &moved),
            (
                vec![test("b::api", "launch::starts")],
                vec![
                    test("b::api", "launch::starts"),
                    test("b::api", "launch::added_since"),
                    test("c::api", "launch::starts"),
                ]
            )
        );
    }
}
