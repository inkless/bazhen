//! The Rust test targets a branch moved whole, into another crate or under another name. Nextest
//! names a test by its target, so each test of such a target lists at HEAD under a name the base
//! doesn't have; it is still the base's test, when every file of the target moved byte for byte
//! and the target compiles nothing from outside them. Whatever can't be shown so is no move.

use std::collections::{BTreeMap, BTreeSet};

use crate::nextest::RustTest;
use crate::port::package_name;

/// A file the branch moved with its bytes and mode unchanged: the same blob at both paths.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Renamed {
    pub from: String,
    pub to: String,
}

/// The renames of `git diff --raw -z --no-abbrev` whose blob and mode didn't change. Git pairs a
/// rename by a similarity it scores, which can be 100 for a file whose lines were reordered, so
/// the blob ids decide.
#[must_use]
pub fn exact_renames(raw: &str) -> Vec<Renamed> {
    let mut renamed = Vec::new();
    let mut fields = raw.split('\0');
    while let Some(header) = fields.next() {
        let parts: Vec<&str> = header.trim_start_matches(':').split(' ').collect();
        let [old_mode, new_mode, old_blob, new_blob, status] = parts[..] else {
            break;
        };
        let paths = if status.starts_with(['R', 'C']) { 2 } else { 1 };
        let paths: Vec<&str> = fields.by_ref().take(paths).collect();
        if let [from, to] = paths[..]
            && status.starts_with('R')
            && old_mode == new_mode
            && old_blob == new_blob
        {
            renamed.push(Renamed {
                from: from.to_owned(),
                to: to.to_owned(),
            });
        }
    }
    renamed
}

/// Where an integration test target's files may live: the folder `crates/<crate>/tests/<bin>/`,
/// a target when it holds `main.rs`, or the one file `crates/<crate>/tests/<bin>.rs`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct TargetRoot {
    /// The crate's folder, `crates/<crate>`.
    pub krate: String,
    pub bin: String,
    pub folder: bool,
}

impl TargetRoot {
    /// The root `path` would belong to, and `path` within it: empty for a one-file target.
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

    /// The path `git ls-tree` lists the root's files under.
    #[must_use]
    pub fn path(&self) -> String {
        if self.folder {
            format!("{}/tests/{}/", self.krate, self.bin)
        } else {
            format!("{}/tests/{}.rs", self.krate, self.bin)
        }
    }

    fn manifest(&self) -> String {
        format!("{}/Cargo.toml", self.krate)
    }
}

/// Which side of the branch a lookup reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Base,
    Head,
}

/// What `moved_targets` reads of either side: the files under a root, and a file's text. `None`
/// when it can't be read, which no move survives.
pub struct Sides<'a> {
    pub files: &'a dyn Fn(Side, &TargetRoot) -> Option<BTreeSet<String>>,
    pub text: &'a dyn Fn(Side, &str) -> Option<String>,
}

impl std::fmt::Debug for Sides<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sides").finish_non_exhaustive()
    }
}

/// Each target HEAD has that is a base target moved whole, as nextest names it, mapped to the
/// base's name for it. Every file under the base's root moved unchanged to the same place under
/// HEAD's root, which holds no other; a folder holds `main.rs`, so is a target; neither crate's
/// manifest declares or turns off its test targets; and no moved file reaches outside the root,
/// by `#[path]`, an `include` macro, or in a one-file target, a module of its own file.
#[must_use]
pub fn moved_targets(renamed: &[Renamed], sides: &Sides<'_>) -> BTreeMap<String, String> {
    let mut pairs: BTreeMap<(TargetRoot, TargetRoot), BTreeMap<String, String>> = BTreeMap::new();
    for r in renamed {
        let (Some((from, from_within)), Some((to, to_within))) =
            (TargetRoot::of(&r.from), TargetRoot::of(&r.to))
        else {
            continue;
        };
        if from_within == to_within {
            pairs
                .entry((from, to))
                .or_default()
                .insert(r.from.clone(), r.to.clone());
        }
    }
    pairs
        .iter()
        .filter_map(|((from, to), files)| {
            let olds: BTreeSet<String> = files.keys().cloned().collect();
            let news: BTreeSet<String> = files.values().cloned().collect();
            let whole = (sides.files)(Side::Base, from)? == olds
                && (sides.files)(Side::Head, to)? == news
                && (!from.folder || olds.contains(&format!("{}main.rs", from.path())));
            let closed = news.iter().all(|new| {
                (sides.text)(Side::Head, new).is_some_and(|text| !reaches_out(&text, to.folder))
            });
            let from_package = package_of(sides, Side::Base, from)?;
            let to_package = package_of(sides, Side::Head, to)?;
            (whole && closed).then(|| {
                (
                    format!("{to_package}::{}", to.bin),
                    format!("{from_package}::{}", from.bin),
                )
            })
        })
        .collect()
}

/// The package a root's crate names, unless its manifest can't be read or declares test targets
/// of its own (`[[test]]`) or turns off finding them (`autotests`), either of which can make a
/// target of files outside its root.
fn package_of(sides: &Sides<'_>, side: Side, root: &TargetRoot) -> Option<String> {
    let manifest = (sides.text)(side, &root.manifest())?;
    let declares = manifest.lines().any(|line| {
        let line = line.trim_start();
        line.starts_with("[[test]]") || line.starts_with("autotests")
    });
    if declares {
        return None;
    }
    package_name(&manifest).map(str::to_owned)
}

/// Whether a moved file can compile code from outside its target's root: by `#[path]` or an
/// `include` macro, or in a one-file target, by a module declared without its body, whose file
/// lies beside the target.
fn reaches_out(text: &str, folder: bool) -> bool {
    text.lines().any(|line| {
        let line = line.trim();
        line.contains("#[path")
            || line.contains("include!")
            || line.contains("include_str!")
            || line.contains("include_bytes!")
            || (!folder && line.contains("mod ") && line.ends_with(';'))
    })
}

/// Splits the tests HEAD adds into those a moved target holds, which the base has under the
/// target it moved from, and the rest. `moved` maps a target name at HEAD to its name at the base,
/// as nextest names them. A base test HEAD still lists isn't free to take, and each one free is
/// taken by one HEAD test at most.
#[must_use]
pub fn moved_tests(
    added: Vec<RustTest>,
    at_base: &[String],
    at_head: &[String],
    moved: &BTreeMap<String, String>,
) -> (Vec<RustTest>, Vec<RustTest>) {
    let mut left: BTreeMap<&str, isize> = BTreeMap::new();
    for id in at_base {
        *left.entry(id).or_default() += 1;
    }
    for id in at_head {
        if let Some(n) = left.get_mut(id.as_str()) {
            *n -= 1;
        }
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

    fn renamed(from: &str, to: &str) -> Renamed {
        Renamed {
            from: from.to_owned(),
            to: to.to_owned(),
        }
    }

    const MANIFEST_A: &str = "[package]\nname = \"a\"\n";
    const MANIFEST_B: &str = "[package]\nname = \"b\"\n";
    const MANIFEST_C: &str = "[package]\nname = \"c\"\n";

    /// Two sides of a branch, each its files and their text.
    struct Tree {
        base: BTreeMap<String, String>,
        head: BTreeMap<String, String>,
    }

    impl Tree {
        fn new(base: &[(&str, &str)], head: &[(&str, &str)]) -> Self {
            let side = |files: &[(&str, &str)]| {
                files
                    .iter()
                    .map(|(p, t)| ((*p).to_owned(), (*t).to_owned()))
                    .collect()
            };
            Self {
                base: side(base),
                head: side(head),
            }
        }

        fn side(&self, side: Side) -> &BTreeMap<String, String> {
            if side == Side::Base {
                &self.base
            } else {
                &self.head
            }
        }

        fn moved(&self, renamed: &[Renamed]) -> BTreeMap<String, String> {
            let files = |side, root: &TargetRoot| {
                let under = root.path();
                Some(
                    self.side(side)
                        .keys()
                        .filter(|p| {
                            if root.folder {
                                p.starts_with(&under)
                            } else {
                                **p == under
                            }
                        })
                        .cloned()
                        .collect(),
                )
            };
            let text = |side, path: &str| self.side(side).get(path).cloned();
            moved_targets(
                renamed,
                &Sides {
                    files: &files,
                    text: &text,
                },
            )
        }
    }

    const MAIN: &str = "mod launch;\n#[test]\nfn starts() {}\n";
    const LAUNCH: &str = "#[test]\nfn launches() {}\n";

    /// Crate a's folder target `api` and one-file target `refusals`, and crate b's manifest.
    fn base() -> Vec<(&'static str, &'static str)> {
        vec![
            ("crates/a/Cargo.toml", MANIFEST_A),
            ("crates/a/tests/api/main.rs", MAIN),
            ("crates/a/tests/api/launch.rs", LAUNCH),
            ("crates/a/tests/refusals.rs", LAUNCH),
            ("crates/b/Cargo.toml", MANIFEST_B),
        ]
    }

    /// The base's targets, moved unchanged into crate b.
    fn head() -> Vec<(&'static str, &'static str)> {
        vec![
            ("crates/a/Cargo.toml", MANIFEST_A),
            ("crates/b/Cargo.toml", MANIFEST_B),
            ("crates/b/tests/api/main.rs", MAIN),
            ("crates/b/tests/api/launch.rs", LAUNCH),
            ("crates/b/tests/refusals.rs", LAUNCH),
        ]
    }

    fn moves() -> Vec<Renamed> {
        vec![
            renamed("crates/a/tests/api/main.rs", "crates/b/tests/api/main.rs"),
            renamed(
                "crates/a/tests/api/launch.rs",
                "crates/b/tests/api/launch.rs",
            ),
            renamed("crates/a/tests/refusals.rs", "crates/b/tests/refusals.rs"),
        ]
    }

    fn named(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(to, from)| ((*to).to_owned(), (*from).to_owned()))
            .collect()
    }

    /// `files` with `path`'s entry dropped, replaced or added.
    fn with(
        files: Vec<(&'static str, &'static str)>,
        path: &'static str,
        text: Option<&'static str>,
    ) -> Vec<(&'static str, &'static str)> {
        let mut files: Vec<_> = files.into_iter().filter(|(p, _)| *p != path).collect();
        files.extend(text.map(|t| (path, t)));
        files
    }

    #[test]
    fn takes_as_moved_only_a_rename_whose_blob_and_mode_stayed_the_same() {
        let raw = [
            ":100644 100644 aaa aaa R100",
            "crates/a/tests/t.rs",
            "crates/b/tests/t.rs",
            ":100644 100644 bbb ccc R100",
            "crates/a/tests/reordered.rs",
            "crates/b/tests/reordered.rs",
            ":100644 100755 ddd ddd R100",
            "crates/a/tests/mode.rs",
            "crates/b/tests/mode.rs",
            ":100644 100644 eee eee C100",
            "crates/a/tests/copied.rs",
            "crates/b/tests/copied.rs",
            ":100644 100644 fff 111 M",
            "crates/a/src/lib.rs",
            ":100644 100644 222 222 R100",
            "crates/a/tests/last.rs",
            "crates/b/tests/last.rs",
            "",
        ]
        .join("\0");
        assert_eq!(
            exact_renames(&raw),
            [
                renamed("crates/a/tests/t.rs", "crates/b/tests/t.rs"),
                renamed("crates/a/tests/last.rs", "crates/b/tests/last.rs"),
            ]
        );
        assert_eq!(exact_renames(""), []);
    }

    #[test]
    fn reads_the_root_a_test_file_would_belong_to_and_its_place_in_it() {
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
        assert_eq!(
            Tree::new(&base(), &head()).moved(&moves()),
            named(&[("b::api", "a::api"), ("b::refusals", "a::refusals")])
        );
    }

    #[test]
    fn takes_no_target_as_moved_when_a_file_stayed_or_gained_a_neighbour() {
        let left_behind = with(base(), "crates/a/tests/api/kept.rs", Some(LAUNCH));
        let gained = with(head(), "crates/b/tests/api/new.rs", Some(LAUNCH));
        let refusals = named(&[("b::refusals", "a::refusals")]);
        assert_eq!(
            [
                Tree::new(&left_behind, &head()).moved(&moves()),
                Tree::new(&base(), &gained).moved(&moves()),
            ],
            [refusals.clone(), refusals]
        );
    }

    #[test]
    fn takes_no_target_as_moved_when_its_files_land_apart_change_shape_or_join_another() {
        let base = [
            ("crates/a/Cargo.toml", MANIFEST_A),
            ("crates/a/tests/api/main.rs", MAIN),
            ("crates/a/tests/api/launch.rs", LAUNCH),
            ("crates/a/tests/one.rs", LAUNCH),
            ("crates/b/Cargo.toml", MANIFEST_B),
            ("crates/c/Cargo.toml", MANIFEST_C),
        ];
        let moved = |head: &[(&str, &str)], renames: &[(&str, &str)]| {
            let renames: Vec<Renamed> = renames.iter().map(|(f, t)| renamed(f, t)).collect();
            Tree::new(&base, head).moved(&renames)
        };
        let main = ("crates/a/tests/api/main.rs", "crates/b/tests/api/main.rs");
        let launch = (
            "crates/a/tests/api/launch.rs",
            "crates/b/tests/api/launch.rs",
        );
        assert_eq!(
            [
                // Regrouped within: launch.rs lands under sub/.
                moved(
                    &[
                        ("crates/b/Cargo.toml", MANIFEST_B),
                        ("crates/b/tests/api/main.rs", MAIN),
                        ("crates/b/tests/api/sub/launch.rs", LAUNCH),
                    ],
                    &[
                        main,
                        (
                            "crates/a/tests/api/launch.rs",
                            "crates/b/tests/api/sub/launch.rs"
                        )
                    ],
                ),
                // Split between two crates.
                moved(
                    &[
                        ("crates/b/Cargo.toml", MANIFEST_B),
                        ("crates/c/Cargo.toml", MANIFEST_C),
                        ("crates/b/tests/api/main.rs", MAIN),
                        ("crates/c/tests/api/launch.rs", LAUNCH),
                    ],
                    &[
                        main,
                        (
                            "crates/a/tests/api/launch.rs",
                            "crates/c/tests/api/launch.rs"
                        )
                    ],
                ),
                // A folder target turned to a one-file target.
                moved(
                    &[
                        ("crates/b/Cargo.toml", MANIFEST_B),
                        ("crates/b/tests/api.rs", MAIN),
                    ],
                    &[("crates/a/tests/api/main.rs", "crates/b/tests/api.rs")],
                ),
                // Two targets merged into one: one.rs joins api's folder.
                moved(
                    &[
                        ("crates/b/Cargo.toml", MANIFEST_B),
                        ("crates/b/tests/api/main.rs", MAIN),
                        ("crates/b/tests/api/launch.rs", LAUNCH),
                        ("crates/b/tests/api/one.rs", LAUNCH),
                    ],
                    &[
                        main,
                        launch,
                        ("crates/a/tests/one.rs", "crates/b/tests/api/one.rs")
                    ],
                ),
            ],
            [
                BTreeMap::new(),
                BTreeMap::new(),
                BTreeMap::new(),
                BTreeMap::new()
            ]
        );
    }

    #[test]
    fn takes_no_target_as_moved_when_either_manifest_cant_be_read_or_declares_test_targets() {
        let declared = "[package]\nname = \"b\"\n\n[[test]]\nname = \"api\"\npath = \"x/api.rs\"\n";
        let off = "[package]\nname = \"a\"\nautotests = false\n";
        let moved = |base: Vec<(&'static str, &'static str)>,
                     head: Vec<(&'static str, &'static str)>| {
            Tree::new(&base, &head).moved(&moves())
        };
        assert_eq!(
            [
                moved(with(base(), "crates/a/Cargo.toml", None), head()),
                moved(base(), with(head(), "crates/b/Cargo.toml", None)),
                moved(base(), with(head(), "crates/b/Cargo.toml", Some(declared))),
                moved(with(base(), "crates/a/Cargo.toml", Some(off)), head()),
            ],
            [
                BTreeMap::new(),
                BTreeMap::new(),
                BTreeMap::new(),
                BTreeMap::new()
            ]
        );
    }

    #[test]
    fn takes_no_target_as_moved_that_compiles_a_file_from_outside_it_or_holds_no_main() {
        let reaching = |path: &'static str, text: &'static str| {
            let to = path.replacen("crates/a/", "crates/b/", 1);
            let mut head = head();
            for (p, t) in &mut head {
                if *p == to {
                    *t = text;
                }
            }
            Tree::new(&with(base(), path, Some(text)), &head).moved(&moves())
        };
        let api = named(&[("b::api", "a::api")]);
        let refusals = named(&[("b::refusals", "a::refusals")]);
        let common = [
            ("crates/a/Cargo.toml", MANIFEST_A),
            ("crates/a/tests/common/mod.rs", LAUNCH),
            ("crates/b/Cargo.toml", MANIFEST_B),
        ];
        let common_moved = [
            ("crates/a/Cargo.toml", MANIFEST_A),
            ("crates/b/Cargo.toml", MANIFEST_B),
            ("crates/b/tests/common/mod.rs", LAUNCH),
        ];
        let launch = "crates/a/tests/api/launch.rs";
        assert_eq!(
            [
                reaching(launch, "#[path = \"../x.rs\"]\nmod x;\n"),
                reaching(launch, "include!(\"../x.rs\");\n"),
                reaching(launch, "const X: &str = include_str!(\"x\");\n"),
                reaching(
                    "crates/a/tests/refusals.rs",
                    "mod common;\n#[test]\nfn t() {}\n"
                ),
                reaching("crates/a/tests/refusals.rs", "pub(crate) mod common;\n"),
                reaching(launch, "mod inner;\n"),
                Tree::new(&common, &common_moved).moved(&[renamed(
                    "crates/a/tests/common/mod.rs",
                    "crates/b/tests/common/mod.rs",
                )]),
            ],
            [
                refusals.clone(),
                refusals.clone(),
                refusals,
                api.clone(),
                api,
                named(&[("b::api", "a::api"), ("b::refusals", "a::refusals")]),
                BTreeMap::new(),
            ]
        );
    }

    fn test(target: &str, path: &str) -> RustTest {
        RustTest {
            target: target.to_owned(),
            path: path.to_owned(),
        }
    }

    #[test]
    fn counts_a_moved_target_s_test_as_the_base_s_only_once_and_only_when_head_dropped_it() {
        let moved = named(&[("b::api", "a::api")]);
        let at_base = [
            "a::api launch::starts".to_owned(),
            "a::api launch::stays".to_owned(),
            "a::lib x".to_owned(),
        ];
        let at_head = ["a::api launch::stays".to_owned(), "a::lib x".to_owned()];
        let added = vec![
            test("b::api", "launch::starts"),
            test("b::api", "launch::starts"),
            test("b::api", "launch::stays"),
            test("b::api", "launch::added_since"),
            test("c::api", "launch::starts"),
        ];
        assert_eq!(
            moved_tests(added, &at_base, &at_head, &moved),
            (
                vec![test("b::api", "launch::starts")],
                vec![
                    test("b::api", "launch::starts"),
                    test("b::api", "launch::stays"),
                    test("b::api", "launch::added_since"),
                    test("c::api", "launch::starts"),
                ]
            )
        );
    }
}
