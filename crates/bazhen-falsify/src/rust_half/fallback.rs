//! A base whose Rust tests don't list, as when main itself doesn't compile: every test target that
//! builds there is listed there, and only each one cargo couldn't compile is listed at the newest
//! of the base's first-parent ancestors where it builds, within [`BASE_WALK`]. Without it, every
//! pull request would be refused until main compiled again, the one that fixes it included.
//!
//! No test is told the base's by its name: in a target listed at an ancestor, every test new since
//! then is judged, so a fallback never judges fewer tests than the base would.

use std::collections::BTreeSet;
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;

use super::{Branch, Runner, Unjudged, counted, git, say};
use crate::nextest::rust_test_ids;

/// The most ancestors of the base at which falsify lists a target that doesn't build there, each
/// one test build of the target. main gathers commits it can't list only through merges falsify
/// didn't pass, as every other pull request's HEAD carries the break and is refused there.
pub(super) const BASE_WALK: usize = 3;

/// The most listings of the base that each find more targets that don't build, as cargo stops
/// starting builds after the first that fails.
const ROUNDS: usize = 4;

/// The targets of the base that don't build, and where each was listed instead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fallback {
    pub listed: Vec<ListedAt>,
}

/// A target of the base that doesn't build, listed at an ancestor of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedAt {
    /// The target, as cargo names it: `` `bazhen-falsify` (test "census") ``.
    pub target: String,
    /// The ancestor's commit.
    pub at: String,
    /// How many first-parent commits before the base it is.
    pub back: usize,
}

/// A target of tests cargo couldn't compile.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Target {
    package: String,
    kind: Kind,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Lib,
    Bin(String),
    Test(String),
}

impl Target {
    /// cargo's arguments that select the target's tests, alone.
    fn selection(&self) -> Vec<&str> {
        let mut args = vec!["--package", self.package.as_str()];
        args.extend(self.kind.selector());
        args
    }
}

impl Kind {
    fn selector(&self) -> Vec<&str> {
        match self {
            Self::Lib => vec!["--lib"],
            Self::Bin(name) => vec!["--bin", name],
            Self::Test(name) => vec!["--test", name],
        }
    }
}

impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = match &self.kind {
            Kind::Lib => "lib test".to_owned(),
            Kind::Bin(name) => format!("bin \"{name}\" test"),
            Kind::Test(name) => format!("test \"{name}\""),
        };
        write!(f, "`{}` ({kind})", self.package)
    }
}

/// The targets of tests cargo says it couldn't compile, in what a listing said: each `could not
/// compile `PKG` (KIND)` line, KIND a library's tests, a binary or its tests, or a test target.
/// `None` when there is no such line, or one whose KIND is anything else, a library itself
/// included, as every target of its package and of those that use it then fails.
#[must_use]
pub(super) fn broken_targets(said: &str) -> Option<BTreeSet<Target>> {
    let mut broken = BTreeSet::new();
    for line in said.lines().map(without_escapes) {
        let Some((_, rest)) = line.split_once("could not compile `") else {
            continue;
        };
        let (package, rest) = rest.split_once('`')?;
        let (kind, _) = rest.trim_start().strip_prefix('(')?.split_once(')')?;
        let kind = if kind == "lib test" {
            Kind::Lib
        } else if let Some(test) = kind.strip_prefix("test ") {
            Kind::Test(quoted(test)?.to_owned())
        } else {
            let bin = kind.strip_prefix("bin ")?;
            let bin = bin.strip_suffix(" test").unwrap_or(bin);
            Kind::Bin(quoted(bin)?.to_owned())
        };
        broken.insert(Target {
            package: package.to_owned(),
            kind,
        });
    }
    (!broken.is_empty()).then_some(broken)
}

/// `"name"`'s name, if that is all it is.
fn quoted(text: &str) -> Option<&str> {
    let name = text.strip_prefix('"')?.strip_suffix('"')?;
    (!name.is_empty() && !name.contains('"')).then_some(name)
}

/// `line` without its terminal escapes, as a cargo told to colour its output writes them.
fn without_escapes(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            chars.by_ref().find(char::is_ascii_alphabetic);
        } else {
            out.push(c);
        }
    }
    out
}

/// The base's test ids, from `at_base`, its listing, where it listed: else each test target that
/// builds there, listed there, and each that doesn't, listed at the newest of the base's
/// first-parent ancestors where it does, at most [`BASE_WALK`] back, starting none once `elapsed`
/// reaches `deadline`. Each commit is checked out in the runner's worktree in turn, and HEAD again
/// after.
///
/// # Errors
///
/// Refused, with what [`unlisted`] says, when what the listing said names no target that doesn't
/// build, a listing of what does build fails too, or a target lists at no ancestor tried; refused,
/// saying so, once `elapsed` reaches `deadline`;
/// or git couldn't check a commit out.
pub(super) fn base_listing(
    runner: &Runner,
    branch: &Branch,
    (at_base, said): (Option<Value>, String),
    (deadline, elapsed): (Duration, &dyn Fn() -> Duration),
) -> Result<(Vec<String>, Option<Fallback>), Unjudged> {
    if let Some(report) = at_base {
        return Ok((ids(&report)?, None));
    }
    let refused = |tried: &[String]| Unjudged::Refused(unlisted(&branch.base, tried));
    let checkout = |commit: &str| {
        git(
            &["checkout", "--quiet", "--detach", commit],
            &runner.dir,
            &branch.env,
        )
    };
    let in_time = || {
        if elapsed() >= deadline {
            Err(Unjudged::Refused(out_of_time(&branch.base)))
        } else {
            Ok(())
        }
    };
    let mut broken = broken_targets(&said).ok_or_else(|| refused(&[]))?;
    in_time()?;
    checkout(&branch.base)?;
    let metadata: Metadata = runner
        .metadata()?
        .ok()
        .and_then(|m| serde_json::from_value(m).ok())
        .ok_or_else(|| refused(&[]))?;
    let mut base_ids = None;
    for _ in 0..ROUNDS {
        in_time()?;
        let (found, more) = list_what_builds(runner, &metadata, &broken)?;
        let more = more.ok_or_else(|| refused(&[]))?;
        if more.is_empty() {
            base_ids = Some(found);
            break;
        }
        if more.is_subset(&broken) {
            return Err(refused(&[]));
        }
        broken.extend(more);
    }
    let mut base_ids = base_ids.ok_or_else(|| refused(&[]))?;
    let walk = git(
        &[
            "rev-list",
            "--first-parent",
            &format!("--max-count={}", BASE_WALK + 1),
            &branch.base,
        ],
        &branch.top,
        &branch.env,
    )?;
    let mut listed = Vec::new();
    for target in &broken {
        let folder = metadata
            .folder_of(&target.package, &runner.dir)
            .ok_or_else(|| refused(&[]))?;
        let mut tried = Vec::new();
        let mut found = None;
        for (back, commit) in walk.lines().skip(1).enumerate() {
            in_time()?;
            let window = git(
                &["diff", commit, &branch.base, "--", &folder],
                &branch.top,
                &branch.env,
            )?;
            if may_remove_a_test(&window) {
                return Err(Unjudged::Refused(removed(&branch.base, target, commit)));
            }
            checkout(commit)?;
            if let (Some(report), _) = runner.list_said(&target.selection())? {
                found = Some((ids(&report)?, commit, back + 1));
                break;
            }
            tried.push(commit.to_owned());
        }
        let Some((ids, at, back)) = found else {
            return Err(refused(&tried));
        };
        base_ids.extend(ids);
        let at = ListedAt {
            target: target.to_string(),
            at: at.to_owned(),
            back,
        };
        say(&fallback_line(&branch.base, &at));
        listed.push(at);
    }
    checkout(&branch.head)?;
    Ok((base_ids, Some(Fallback { listed })))
}

/// The test ids of every target of the base but `broken`: the workspace's but the packages of
/// `broken`, then each such package's other targets. With the targets the listings that failed
/// say don't build too, or `None` for them when one said nothing falsify can read; no targets
/// when every listing listed.
fn list_what_builds(
    runner: &Runner,
    metadata: &Metadata,
    broken: &BTreeSet<Target>,
) -> Result<(Vec<String>, Option<BTreeSet<Target>>), Unjudged> {
    let packages: BTreeSet<&str> = broken.iter().map(|t| t.package.as_str()).collect();
    let mut selections = vec![
        packages
            .iter()
            .fold(vec!["--workspace"], |mut args, package| {
                args.extend(["--exclude", package]);
                args
            }),
    ];
    let others: Vec<(&str, Vec<Kind>)> = packages
        .iter()
        .map(|package| {
            let builds = |kind: &Kind| {
                !broken.contains(&Target {
                    package: (*package).to_owned(),
                    kind: kind.clone(),
                })
            };
            (
                *package,
                metadata.tests_of(package).filter(builds).collect(),
            )
        })
        .collect();
    for (package, kinds) in &others {
        if !kinds.is_empty() {
            let mut args = vec!["--package", *package];
            args.extend(kinds.iter().flat_map(Kind::selector));
            selections.push(args);
        }
    }
    let mut found = Vec::new();
    let mut more = Some(BTreeSet::new());
    for selection in &selections {
        match runner.list_said(selection)? {
            (Some(report), _) => found.extend(ids(&report)?),
            (None, said) => {
                more = more.zip(broken_targets(&said)).map(|(mut more, newly)| {
                    more.extend(newly);
                    more
                });
            }
        }
    }
    Ok((found, more))
}

fn ids(report: &Value) -> Result<Vec<String>, Unjudged> {
    rust_test_ids(report).map_err(|e| Unjudged::Refused(e.to_string()))
}

/// What `cargo metadata` says of the packages, as far as their targets of tests.
#[derive(Debug, Deserialize)]
struct Metadata {
    packages: Vec<Package>,
}

#[derive(Debug, Deserialize)]
struct Package {
    name: String,
    targets: Vec<CargoTarget>,
    manifest_path: PathBuf,
}

#[derive(Debug, Deserialize)]
struct CargoTarget {
    name: String,
    kind: Vec<String>,
    /// Whether the target's tests are built by default: cargo says so of each.
    #[serde(default = "yes")]
    test: bool,
}

const fn yes() -> bool {
    true
}

impl Metadata {
    /// The folder of `package`, relative to the worktree `root`, as git names paths.
    fn folder_of(&self, package: &str, root: &Path) -> Option<String> {
        let manifest = &self
            .packages
            .iter()
            .find(|p| p.name == package)?
            .manifest_path;
        let roots = [root.to_path_buf(), root.canonicalize().ok()?];
        let folder = roots
            .iter()
            .find_map(|root| manifest.parent()?.strip_prefix(root).ok())?;
        let folder = folder.to_str()?;
        Some(if folder.is_empty() {
            ".".to_owned()
        } else {
            folder.to_owned()
        })
    }

    /// The targets of `package` whose tests a listing of it builds by default.
    fn tests_of<'a>(&'a self, package: &'a str) -> impl Iterator<Item = Kind> + 'a {
        self.packages
            .iter()
            .filter(move |p| p.name == package)
            .flat_map(|p| &p.targets)
            .filter(|t| t.test)
            .filter_map(|t| {
                let is = |kind: &str| t.kind.iter().any(|k| k == kind);
                if is("lib") || is("rlib") || is("proc-macro") {
                    Some(Kind::Lib)
                } else if is("bin") {
                    Some(Kind::Bin(t.name.clone()))
                } else if is("test") {
                    Some(Kind::Test(t.name.clone()))
                } else {
                    None
                }
            })
    }
}

/// Whether `patch` could take a test away: a line it deletes that declares a `fn` or a `mod`, or
/// is an attribute that makes a test or a test's case; or a line it adds or deletes that holds a
/// `cfg` attribute, a `#[path]` or an `include!`, which can turn a file or a test off. Read loosely,
/// as a line it takes for one only refuses a fallback that would have judged as many tests.
#[must_use]
pub(super) fn may_remove_a_test(patch: &str) -> bool {
    patch
        .lines()
        .filter(|line| !line.starts_with("---") && !line.starts_with("+++"))
        .any(|line| {
            let (deleted, line) = match line.split_at_checked(1) {
                Some(("-", rest)) => (true, rest),
                Some(("+", rest)) => (false, rest),
                _ => return false,
            };
            let words = |word: &str| {
                line.split(|c: char| !(c.is_alphanumeric() || c == '_'))
                    .any(|w| w == word)
            };
            let attribute =
                line.trim_start().starts_with("#[") || line.trim_start().starts_with("#![");
            let turns_off = (attribute && (words("cfg") || words("cfg_attr") || words("path")))
                || line.contains("include!");
            turns_off
                || (deleted
                    && (words("fn")
                        || words("mod")
                        || (attribute && (line.contains("test") || line.contains("case")))))
        })
}

/// The refusal when the commits from an ancestor `at` to the base may take a test away from the
/// package of `target`, which doesn't build at the base ([`may_remove_a_test`]): its tests at `at`
/// could include one the base doesn't have and the branch adds back.
#[must_use]
pub(super) fn removed(base: &str, target: &Target, at: &str) -> String {
    format!(
        "falsify: `cargo-nextest nextest list` failed at the base, {}, as {target} doesn't \
         compile, and the commits since {} delete a `fn`, a `mod` or a test attribute in its \
         package, or change a `cfg`, a `#[path]` or an `include!` there, so the tests the branch adds can't be told from those it keeps. Run `make \
         test-rust` there to see why",
        short(base),
        short(at)
    )
}

/// The refusal when the Rust half's time runs out before the tests of a base that doesn't compile
/// are listed: no compile error of its own, but the time the listings took.
#[must_use]
pub(super) fn out_of_time(base: &str) -> String {
    format!(
        "falsify: `cargo-nextest nextest list` failed at the base, {}, and the Rust half's time \
         ran out before the targets that compile there, and those that don't at the commits \
         before it, were listed, so the tests the branch adds can't be told from those it keeps. \
         The listings, not a compile error of the branch, took the time",
        short(base)
    )
}

/// What falsify says of a target it lists at an ancestor of the base.
#[must_use]
pub(super) fn fallback_line(base: &str, at: &ListedAt) -> String {
    format!(
        "falsify: {} doesn't compile at the base, {}, so its tests are listed at {}, {} back; \
         every other target is listed at the base. Each test of it new since {} is judged.",
        at.target,
        short(base),
        short(&at.at),
        counted(at.back, "commit"),
        short(&at.at)
    )
}

/// The refusal when the base's tests can't be told: no ancestor `tried` lists a target that
/// doesn't build at the base, or none was tried, as what the base's listing said couldn't be read.
#[must_use]
pub(super) fn unlisted(base: &str, tried: &[String]) -> String {
    let ancestors = tried.last().map_or_else(String::new, |oldest| {
        format!(
            ", nor at the {} before it, back to {}",
            counted(tried.len(), "commit"),
            short(oldest)
        )
    });
    format!(
        "falsify: `cargo-nextest nextest list` failed at the base, {}{ancestors}, so the tests the \
         branch adds can't be told from those it keeps. Run `make test-rust` there to see why",
        short(base)
    )
}

pub(super) fn short(commit: &str) -> &str {
    commit.get(..12).unwrap_or(commit)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(package: &str, kind: Kind) -> Target {
        Target {
            package: package.to_owned(),
            kind,
        }
    }

    #[test]
    fn reads_each_target_of_tests_cargo_couldnt_compile() {
        let said = "   Compiling bazhen-falsify v0.1.0\n\
            error[E0308]: mismatched types\n\
            \u{1b}[1m\u{1b}[91merror\u{1b}[0m\u{1b}[1m:\u{1b}[0m could not compile `bazhen-falsify` \
            (test \"census\") due to 1 previous error\n\
            error: could not compile `a` (lib test) due to 2 previous errors; 1 warning emitted\n\
            error: could not compile `b` (bin \"bz\" test) due to 1 previous error\n\
            error: could not compile `b` (bin \"bz\") due to 1 previous error\n\
            warning: build failed, waiting for other jobs to finish...\n";
        assert_eq!(
            broken_targets(said),
            Some(BTreeSet::from([
                target("bazhen-falsify", Kind::Test("census".to_owned())),
                target("a", Kind::Lib),
                target("b", Kind::Bin("bz".to_owned())),
            ]))
        );
        assert_eq!(
            target("bazhen-falsify", Kind::Test("census".to_owned())).to_string(),
            "`bazhen-falsify` (test \"census\")"
        );
    }

    #[test]
    fn reads_nothing_it_cant_be_sure_of() {
        for said in [
            "",
            "error: no such command: `nextest`\n",
            "error: could not compile `a` (lib) due to 1 previous error\n",
            "error: could not compile `a` (build script) due to 1 previous error\n",
            "error: could not compile `a` (example \"e\") due to 1 previous error\n",
            "error: could not compile `a` due to 1 previous error\n",
            "error: could not compile `a` (test census) due to 1 previous error\n",
            "error: could not compile `a` (test \"census\") due to 1 previous error\n\
             error: could not compile `b` (lib) due to 1 previous error\n",
        ] {
            assert_eq!(broken_targets(said), None, "{said}");
        }
    }

    #[test]
    fn takes_a_deleted_fn_mod_or_test_attribute_or_any_changed_cfg_for_a_test_taken_away() {
        let header = "--- a/crates/a/tests/census.rs\n+++ b/crates/a/tests/census.rs\n";
        let removes = [
            "-fn counts_six() {}\n",
            "-    pub(crate) async fn helper() {}\n",
            "-mod cases;\n",
            "-    #[test]\n",
            "-#[tokio::test]\n",
            "-    #[case(1, 2)]\n",
            "-#[rstest]\n#[case(1)]\n",
            "+#[cfg(target_os = \"linux\")]\n",
            "+#![cfg(any())]\n",
            "-#[cfg(unix)]\n+#[cfg(all(unix, not(unix)))]\n",
            "+    #[cfg_attr(miri, ignore)]\n",
            "+#[path = \"elsewhere.rs\"]\n",
            "+include!(\"cases.rs\");\n",
        ];
        let keeps = [
            "+fn added() {}\n",
            "-const RUNS_BINARIES: usize = 5;\n+const RUNS_BINARIES: usize = 6;\n",
            "-    \"bazhen-functional\",\n",
            "-#[derive(Debug)]\n",
            " fn context() {}\n",
            " #[cfg(unix)]\n",
            "+#[test]\n+fn new_one() {}\n",
        ];
        assert_eq!(
            (
                removes.map(|patch| may_remove_a_test(&format!("{header}{patch}"))),
                keeps.map(|patch| may_remove_a_test(&format!("{header}{patch}")))
            ),
            ([true; 13], [false; 7])
        );
    }

    #[test]
    fn says_the_time_ran_out_rather_than_that_something_doesnt_compile() {
        assert_eq!(
            out_of_time("0123456789abcdef"),
            "falsify: `cargo-nextest nextest list` failed at the base, 0123456789ab, and the Rust \
             half's time ran out before the targets that compile there, and those that don't at \
             the commits before it, were listed, so the tests the branch adds can't be told from \
             those it keeps. The listings, not a compile error of the branch, took the time"
        );
    }

    #[test]
    fn says_which_target_it_listed_where() {
        let at = ListedAt {
            target: "`a` (test \"census\")".to_owned(),
            at: "fedcba9876543210".to_owned(),
            back: 1,
        };
        assert_eq!(
            fallback_line("0123456789abcdef", &at),
            "falsify: `a` (test \"census\") doesn't compile at the base, 0123456789ab, so its \
             tests are listed at fedcba987654, 1 commit back; every other target is listed at the \
             base. Each test of it new since fedcba987654 is judged."
        );
    }

    #[test]
    fn names_how_far_back_it_tried_when_no_ancestor_lists() {
        let tried = ["1111111111119".to_owned(), "2222222222229".to_owned()];
        assert_eq!(
            [
                unlisted("0123456789abcdef", &tried),
                unlisted("0123456789abcdef", &[])
            ],
            [
                "falsify: `cargo-nextest nextest list` failed at the base, 0123456789ab, nor at \
                 the 2 commits before it, back to 222222222222, so the tests the branch adds \
                 can't be told from those it keeps. Run `make test-rust` there to see why",
                "falsify: `cargo-nextest nextest list` failed at the base, 0123456789ab, so the \
                 tests the branch adds can't be told from those it keeps. Run `make test-rust` \
                 there to see why",
            ]
        );
    }
}
