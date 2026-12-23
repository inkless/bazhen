//! `scripts/xtask.sh falsify records --base <ref>`: the branch's recorded Rust controls, checked
//! before a push with no test run and nothing built. It runs the checks a judging run makes before
//! its first test ([`breaks::check`]), answered from the source and `cargo metadata`, and refuses
//! only what falsify is sure to refuse: what the source can't settle is a warning, and CI's
//! falsify says.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;

use bazhen_rails::Env;
use serde_json::Value;

use super::breaks::{self, Answers, Checkout, RustBreak};
use super::{TEST_BUILD, Unjudged, git, isolated};
use crate::build_scope::{built_with, package_dir};
use crate::changes::is_script;
use crate::guards::{Break, breaks_of};
use crate::moved_rust::{Tree, Written, is_test, shown, written};
use crate::moved_targets::Side;
use crate::nextest::RustTest;

/// What the check of the branch's records came to, each a line to print.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Records {
    /// What falsify is sure to refuse.
    pub refused: Vec<String>,
    /// What only a run of falsify can settle.
    pub warned: Vec<String>,
}

/// The answers source and `cargo metadata` give: a crate is taken to compile every tracked file
/// but those of a crate its build doesn't reach, and of `tests/` folders.
struct BySource<'a> {
    checkout: Checkout<'a>,
    /// Every file git tracks.
    tracked: &'a [String],
    metadata: RefCell<Option<Value>>,
}

impl BySource<'_> {
    fn read_metadata(&self) -> Result<Value, Unjudged> {
        if let Some(read) = &*self.metadata.borrow() {
            return Ok(read.clone());
        }
        let out = Command::new("cargo")
            .args(["metadata", "--format-version", "1"])
            .args(TEST_BUILD)
            .current_dir(self.checkout.dir)
            .env_clear()
            .envs(isolated(self.checkout.env))
            .output()?;
        let read = |why: &str| Unjudged::Refused(format!("falsify: `cargo metadata` {why}"));
        if !out.status.success() {
            return Err(read(&format!(
                "failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            )));
        }
        let value: Value = serde_json::from_slice(&out.stdout)
            .map_err(|e| read(&format!("printed what isn't JSON: {e}")))?;
        *self.metadata.borrow_mut() = Some(value.clone());
        Ok(value)
    }
}

impl Answers for BySource<'_> {
    fn package(&self, test: &RustTest) -> Result<String, String> {
        Ok(package_of(&test.target).to_owned())
    }

    fn metadata(&self) -> Result<Result<Value, String>, Unjudged> {
        self.read_metadata().map(Ok)
    }

    fn compiled(
        &self,
        package: &str,
        root: &str,
    ) -> Result<Result<BTreeSet<String>, String>, Unjudged> {
        let metadata = self.read_metadata()?;
        let unread = |e: crate::Unreadable| Unjudged::Refused(format!("falsify: {e}"));
        let built = built_with(&metadata, package).map_err(unread)?;
        let dirs = |of: &dyn Fn(&str) -> bool| -> Vec<String> {
            metadata
                .get("packages")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|p| p.get("name").and_then(Value::as_str))
                .filter(|name| of(name))
                .filter_map(|name| package_dir(&metadata, root, name))
                .collect()
        };
        let mut left_out = dirs(&|name| !built.contains(name));
        left_out.extend(
            dirs(&|name| built.contains(name))
                .iter()
                .map(|dir| format!("{dir}tests/")),
        );
        Ok(Ok(self
            .tracked
            .iter()
            .filter(|file| !left_out.iter().any(|dir| file.starts_with(dir.as_str())))
            .cloned()
            .collect()))
    }
}

/// The package a test's target is in.
fn package_of(target: &str) -> &str {
    target
        .split_once("::")
        .map_or(target, |(package, _)| package)
}

/// The paths `subject` may name a Rust test by, each a whole path as `holds_path` reads one.
fn paths_in(subject: &str) -> Vec<&str> {
    subject
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != ':')
        .map(|word| word.trim_matches(':'))
        .filter(|word| {
            !word.is_empty() && !word.split("::").any(|s| s.is_empty() || s.contains(':'))
        })
        .collect()
}

/// The targets whose tests a path may name, of the `tracked` files: each package, for its library
/// and binaries, and each file or folder of its `tests/`.
fn targets_of(tracked: &[String], text: &dyn Fn(Side, &str) -> Option<String>) -> Vec<Target> {
    let mut targets = Vec::new();
    for manifest in tracked {
        let Some(dir) = manifest
            .strip_prefix("crates/")
            .and_then(|m| m.strip_suffix("/Cargo.toml"))
            .filter(|dir| !dir.contains('/'))
        else {
            continue;
        };
        let Some(package) = text(Side::Head, manifest)
            .and_then(|t| t.parse::<toml::Table>().ok())
            .and_then(|t| Some(t.get("package")?.get("name")?.as_str()?.to_owned()))
        else {
            continue;
        };
        let own = format!("crates/{dir}/");
        let (mut words, mut fns) = (BTreeSet::new(), BTreeSet::new());
        for file in tracked
            .iter()
            .filter(|f| f.starts_with(&own) && Path::new(f).extension().is_some_and(|e| e == "rs"))
        {
            let source = text(Side::Head, file).unwrap_or_default();
            let mut after_fn = false;
            for word in words_in(&source) {
                if after_fn {
                    fns.insert(word.to_owned());
                }
                after_fn = word == "fn";
                words.insert(word.to_owned());
            }
        }
        let (words, fns) = (Rc::new(words), Rc::new(fns));
        let target = |name: String| Target {
            name,
            words: Rc::clone(&words),
            fns: Rc::clone(&fns),
        };
        let tests = format!("crates/{dir}/tests/");
        for file in tracked.iter().filter_map(|f| f.strip_prefix(&tests)) {
            let found = match file.split_once('/') {
                None => file.strip_suffix(".rs"),
                Some((folder, "main.rs")) => Some(folder),
                Some(_) => None,
            };
            targets.extend(found.map(|t| target(format!("{package}::{t}"))));
        }
        targets.push(target(package));
    }
    targets
}

/// What the source says a `Control:` line's subject names.
#[derive(Debug, PartialEq, Eq)]
enum Named {
    /// Tests new on the branch.
    New(Vec<RustTest>),
    /// No new test, and tests the base has too.
    Old(Vec<RustTest>),
    /// It can't be told, and why.
    CantTell(String),
    Nothing,
}

/// The words of `text`, as a name is one.
fn words_in(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .filter(|word| !word.is_empty())
}

/// A target whose tests a line may name, and every word of its package's Rust source. A name that
/// isn't one of them names no test of the target, not even one a macro makes, which takes its name
/// from its call or its definition.
struct Target {
    name: String,
    words: Rc<BTreeSet<String>>,
    /// The words that follow a `fn`.
    fns: Rc<BTreeSet<String>>,
}

/// What `subject` names of the tests of `targets`.
fn named(subject: &str, targets: &[Target], tree: &Tree<'_>) -> Named {
    let (mut new, mut old, mut cant_tell) = (Vec::new(), Vec::new(), None);
    // As falsify prints a test: its target, then its path.
    let (of, subject) = subject.split_once(" › ").unwrap_or(("", subject));
    // After a file, a TypeScript test's title is prose.
    let titled = is_script(of);
    for (at, path) in paths_in(subject).into_iter().enumerate() {
        for target in targets {
            // A word of the subject's prose is no path a macro may have made a test at.
            let meant = (at == 0 && !titled) || path.contains("::");
            let name = path.rsplit("::").next().unwrap_or(path);
            // What only a macro may make is of no use in prose, so a word there must be a `fn`'s.
            let known = if meant { &target.words } else { &target.fns };
            if !known.contains(name) {
                continue;
            }
            let test = RustTest {
                target: target.name.clone(),
                path: path.to_owned(),
            };
            match written(tree, Side::Head, &test) {
                // The prose may name any `fn`, and falsify looks only for tests.
                Written::Here if !is_test(tree, Side::Head, &test) => {
                    if meant {
                        cant_tell = Some(format!("{} has no #[test]", shown(&test)));
                    }
                }
                // A `fn` of the base that wasn't a test there is a new test. One a macro may have
                // made there is taken for new too: were it old, falsify would refuse its line.
                Written::Here => match written(tree, Side::Base, &test) {
                    Written::Here if is_test(tree, Side::Base, &test) => old.push(test),
                    Written::Here | Written::Nowhere | Written::CantTell(_) => new.push(test),
                },
                Written::CantTell(why) if meant => cant_tell = Some(why),
                Written::CantTell(_) | Written::Nowhere => {}
            }
        }
    }
    if !new.is_empty() {
        Named::New(new)
    } else if let Some(why) = cant_tell {
        Named::CantTell(why)
    } else if !old.is_empty() {
        Named::Old(old)
    } else {
        Named::Nothing
    }
}

/// The new tests the `Control:` lines of `commits` name, in the order found, with what is wrong of
/// each line that names none told in `records`.
fn new_tests(
    commits: &[Break],
    taken: &BTreeSet<String>,
    targets: &[Target],
    tree: &Tree<'_>,
    records: &mut Records,
) -> Vec<RustTest> {
    let mut added: Vec<RustTest> = Vec::new();
    for commit in commits {
        let short = commit.commit.get(..12).unwrap_or(&commit.commit);
        for subject in commit.controls.iter().filter(|s| !taken.contains(*s)) {
            let line = format!("{short}: Control: {subject}");
            match named(subject, targets, tree) {
                Named::New(tests) => {
                    for test in tests {
                        if !added.contains(&test) {
                            added.push(test);
                        }
                    }
                }
                Named::Old(tests) => records.refused.push(format!(
                    "{line}\n  {} isn't new on this branch, and a Control: line names a new test. \
                     Say in prose in the commit's body what you broke, without the Control: prefix.",
                    tests.iter().map(shown).collect::<Vec<_>>().join(", ")
                )),
                Named::Nothing => records.refused.push(format!(
                    "{line}\n  names no test of this branch. Name a new Rust test by the whole path \
                     nextest lists, such as `module::tests::name`, and a TypeScript one as \
                     `<file> › <title>`, or say it in prose without the Control: prefix."
                )),
                Named::CantTell(why) => records.warned.push(format!(
                    "{line}\n  can't be matched to a test from the source ({why}), so CI's falsify \
                     will say."
                )),
            }
        }
    }
    added
}

/// Why each of `breaks` can't run for the tests of `added` it names, one line for the tests that
/// share a reason.
fn refusals(
    checkout: Checkout<'_>,
    tracked: &[String],
    breaks: &[RustBreak],
    added: &[RustTest],
) -> Result<Vec<String>, Unjudged> {
    // Parsing every crate takes half a minute. What gates a module is in its own crate, so a break
    // needs its crates' sources alone, but one of a script needs any that may name it.
    let asked = |file: &str| {
        let own = file
            .strip_prefix("crates/")
            .and_then(|rest| rest.split_once('/'))
            .map(|(dir, _)| format!("crates/{dir}/"));
        own.is_some_and(|own| {
            breaks
                .iter()
                .any(|b| b.patch.contains(&own) || b.patch.contains("scripts/"))
        })
    };
    let mut sources = BTreeMap::new();
    for file in tracked
        .iter()
        .filter(|f| Path::new(f).extension().is_some_and(|e| e == "rs") && asked(f))
    {
        sources.insert(file.clone(), fs::read_to_string(checkout.dir.join(file))?);
    }
    let answers = BySource {
        checkout,
        tracked,
        metadata: RefCell::new(None),
    };
    let runnable: BTreeSet<String> = added.iter().map(RustTest::key).collect();
    let mut said = Vec::new();
    // One git can't parse would end the check, so it is told of here and the others are checked.
    let mut parsed = Vec::new();
    for brk in breaks {
        let unparsed = if brk.patch.is_empty() {
            None
        } else {
            breaks::unparsed(checkout, &brk.patch)?
        };
        if let Some(why) = unparsed {
            said.push(format!(
                "{}: the control of {}\n  its ```diff blocks can't be read as a patch: {why}",
                brk.short(),
                brk.tests.iter().map(shown).collect::<Vec<_>>().join(", ")
            ));
        } else {
            parsed.push(brk.clone());
        }
    }
    for checked in breaks::check(checkout, &answers, &sources, &parsed, &runnable)? {
        let mut by_reason: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        for test in &checked.brk.tests {
            if let Some(why) = checked.refused.get(&test.key()) {
                by_reason.entry(why).or_default().push(shown(test));
            }
        }
        said.extend(by_reason.into_iter().map(|(why, tests)| {
            format!(
                "{}: the control of {}\n  {why}",
                checked.brk.short(),
                tests.join(", ")
            )
        }));
    }
    Ok(said)
}

/// Checks the recorded Rust controls of the branch checked out in `here` since its merge base with
/// `base`. The `Control:` subjects of `taken` are the TypeScript half's, which has checked them.
///
/// # Errors
///
/// No merge base, files not committed, or a git or cargo command that failed.
pub fn check_records(
    here: &Path,
    env: &Env,
    base: &str,
    taken: &BTreeSet<String>,
) -> Result<Records, Unjudged> {
    let top = PathBuf::from(git(&["rev-parse", "--show-toplevel"], here, env)?.trim_end());
    let run = |args: &[&str]| git(args, &top, env);
    let base = run(&["merge-base", base, "HEAD"])?.trim_end().to_owned();
    let log = run(&["log", "--format=%H%x00%B%x00", &format!("{base}..HEAD")])?;
    let mut records = Records::default();
    let commits: Vec<_> = breaks_of(&log)
        .into_iter()
        .filter(|b| b.guards.is_empty() && b.controls.iter().any(|s| !taken.contains(s)))
        .collect();
    if commits.is_empty() {
        return Ok(records);
    }
    let changed = run(&[
        "--no-optional-locks",
        "status",
        "--porcelain",
        "--untracked-files=no",
    ])?;
    if !changed.is_empty() {
        return Err(Unjudged::Refused(format!(
            "falsify: records are checked against what is committed, and these aren't:\n{changed}"
        )));
    }
    let tracked: Vec<String> = run(&["ls-files"])?.lines().map(str::to_owned).collect();
    let read: RefCell<BTreeMap<(bool, String), Option<String>>> = RefCell::default();
    let text = |side: Side, path: &str| {
        let key = (side == Side::Base, path.to_owned());
        if let Some(held) = read.borrow().get(&key) {
            return held.clone();
        }
        let got = if side == Side::Base {
            run(&["show", &format!("{base}:{path}")]).ok()
        } else {
            fs::read_to_string(top.join(path)).ok()
        };
        read.borrow_mut().insert(key, got.clone());
        got
    };
    let crates = |side: Side| {
        let rev = if side == Side::Base { &base } else { "HEAD" };
        run(&["ls-tree", "-d", "--name-only", rev, "crates/"]).map_or_else(
            |_| Vec::new(),
            |out| out.lines().map(str::to_owned).collect(),
        )
    };
    let listed = (crates(Side::Base), crates(Side::Head));
    let crates = |side: Side| {
        if side == Side::Base {
            listed.0.clone()
        } else {
            listed.1.clone()
        }
    };
    let tree = Tree {
        text: &text,
        crates: &crates,
    };
    let targets = targets_of(&tracked, &text);
    let added = new_tests(&commits, taken, &targets, &tree, &mut records);
    let breaks = breaks::rust_breaks(&commits, &added);
    records.refused.extend(
        breaks::too_many(&breaks).map(|why| why.trim_start_matches("falsify: ").to_owned()),
    );
    // A test one of these lines covers may be cleared without its control.
    let cleared_otherwise = log
        .lines()
        .any(|l| l.starts_with("Moved: ") || l.starts_with("Port: "));
    for said in refusals(Checkout { dir: &top, env }, &tracked, &breaks, &added)? {
        if cleared_otherwise {
            records.warned.push(format!(
                "{said}\n  It still passes if a Moved: or Port: line clears the test."
            ));
        } else {
            records.refused.push(said);
        }
    }
    Ok(records)
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use super::*;

    const LIB: &str = "crates/x/src/lib.rs";
    const LIB_AT_BASE: &str = "pub fn a() -> u8 {\n    1\n}\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n\n    #[test]\n    fn old() {\n        assert_eq!(a(), 1);\n    }\n}\n";
    const NEW_TEST: &str = "    #[test]\n    fn new() {\n        assert_eq!(a(), 1);\n    }\n}\n";
    const BREAKS_A: &str = "```diff\n--- a/crates/x/src/lib.rs\n+++ b/crates/x/src/lib.rs\n@@ -1,3 +1,3 @@\n pub fn a() -> u8 {\n-    1\n+    2\n }\n```\n";
    const CONTROLS_NEW: &str = "Control: tests::new: return 2 -> expected 1, got 2";

    /// A repository whose main has the crates `x`, `used`, which `x` depends on, and `apart`,
    /// which only `x`'s tests do, and whose branch adds `tests::new` to `x`.
    struct Fixture {
        dir: PathBuf,
        env: Env,
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            // A folder it can't delete is only space in the temporary folder.
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    impl Fixture {
        fn new(name: &str) -> Result<Self, Unjudged> {
            let dir =
                std::env::temp_dir().join(format!("falsify-records-{name}-{}", std::process::id()));
            let env: Env = [
                "PATH",
                "HOME",
                "CARGO_HOME",
                "RUSTUP_HOME",
                "RUSTUP_TOOLCHAIN",
            ]
            .iter()
            .filter_map(|k| Some((OsString::from(k), std::env::var_os(k)?)))
            .chain([
                ("GIT_CONFIG_GLOBAL".into(), "/dev/null".into()),
                ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
            ])
            .collect();
            let fx = Self { dir, env };
            let package = |name: &str, more: &str| {
                format!(
                    "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n{more}"
                )
            };
            let lock = "version = 4\n\n[[package]]\nname = \"apart\"\nversion = \"0.1.0\"\n\n[[package]]\nname = \"used\"\nversion = \"0.1.0\"\n\n[[package]]\nname = \"x\"\nversion = \"0.1.0\"\ndependencies = [\n \"apart\",\n \"used\",\n]\n";
            for (path, text) in [
                (
                    "Cargo.toml",
                    "[workspace]\nresolver = \"3\"\nmembers = [\"crates/*\"]\n".to_owned(),
                ),
                ("Cargo.lock", lock.to_owned()),
                (
                    "crates/x/Cargo.toml",
                    package(
                        "x",
                        "[dependencies]\nused = { path = \"../used\" }\n[dev-dependencies]\napart = { path = \"../apart\" }\n",
                    ),
                ),
                ("crates/used/Cargo.toml", package("used", "")),
                ("crates/apart/Cargo.toml", package("apart", "")),
                (LIB, LIB_AT_BASE.to_owned()),
                (
                    "crates/used/src/lib.rs",
                    "pub fn u() -> u8 {\n    1\n}\n".to_owned(),
                ),
                (
                    "crates/apart/src/lib.rs",
                    "pub fn p() -> u8 {\n    1\n}\n".to_owned(),
                ),
            ] {
                fx.write(path, &text)?;
            }
            fx.git(&["init", "--quiet", "--initial-branch=main"])?;
            fx.git(&["config", "user.name", "Falsify Test"])?;
            fx.git(&["config", "user.email", "falsify@example.com"])?;
            fx.git(&["add", "."])?;
            fx.git(&["commit", "--quiet", "-m", "base"])?;
            fx.git(&["checkout", "--quiet", "-b", "work"])?;
            let at_base = LIB_AT_BASE.strip_suffix("}\n").unwrap_or(LIB_AT_BASE);
            fx.write(LIB, &format!("{at_base}\n{NEW_TEST}"))?;
            fx.git(&["commit", "--quiet", "-am", "a new test"])?;
            Ok(fx)
        }

        fn write(&self, path: &str, text: &str) -> Result<(), Unjudged> {
            let path = self.dir.join(path);
            if let Some(folder) = path.parent() {
                fs::create_dir_all(folder)?;
            }
            Ok(fs::write(path, text)?)
        }

        fn git(&self, args: &[&str]) -> Result<String, Unjudged> {
            git(args, &self.dir, &self.env)
        }

        /// Commits `message` alone, and what the check then says.
        fn records(&self, message: &str) -> Result<Records, Unjudged> {
            self.git(&[
                "commit",
                "--quiet",
                "--allow-empty",
                "--cleanup=verbatim",
                "-m",
                message,
            ])?;
            check_records(&self.dir, &self.env, "main", &BTreeSet::new())
        }
    }

    /// `BREAKS_A` of the crate `name`'s one function instead.
    fn breaks_in(name: &str, function: char) -> String {
        BREAKS_A
            .replace("crates/x/", &format!("crates/{name}/"))
            .replace("fn a()", &format!("fn {function}()"))
    }

    #[test]
    fn passes_a_new_tests_control_leaving_the_checkout_as_it_was() -> Result<(), Unjudged> {
        let fx = Fixture::new("passes")?;
        let index = fs::read(fx.dir.join(".git/index"))?;
        let said = fx.records(&format!("control\n\n{BREAKS_A}\n{CONTROLS_NEW}\n"))?;
        assert_eq!(said, Records::default());
        assert_eq!(fx.git(&["status", "--porcelain"])?, "");
        assert_eq!(fs::read(fx.dir.join(".git/index"))?, index);
        Ok(())
    }

    #[test]
    fn leaves_the_index_the_caller_s_environment_names_as_it_was() -> Result<(), Unjudged> {
        let mut fx = Fixture::new("inherited")?;
        let message = format!("control\n\n{BREAKS_A}\n{CONTROLS_NEW}\n");
        fx.git(&[
            "commit",
            "--quiet",
            "--allow-empty",
            "--cleanup=verbatim",
            "-m",
            &message,
        ])?;
        let named = fx.dir.join(".git/index");
        let before = fs::read(&named)?;
        fx.env
            .insert("GIT_INDEX_FILE".into(), named.clone().into_os_string());
        let said = check_records(&fx.dir, &fx.env, "main", &BTreeSet::new())?;
        assert_eq!((said, fs::read(&named)?), (Records::default(), before));
        Ok(())
    }

    #[test]
    fn tells_of_a_patch_git_can_t_parse_and_checks_the_next_commit() -> Result<(), Unjudged> {
        let fx = Fixture::new("corrupt")?;
        let corrupt = BREAKS_A.replace("-    1\n", "?    1\n");
        let message = format!("corrupt\n\n{corrupt}\n{CONTROLS_NEW}\n");
        fx.git(&[
            "commit",
            "--quiet",
            "--allow-empty",
            "--cleanup=verbatim",
            "-m",
            &message,
        ])?;
        let said = fx.records(&format!("bare\n\n{CONTROLS_NEW}\n"));
        assert!(
            matches!(&said, Ok(Records { refused, .. }) if matches!(
                refused.as_slice(),
                [one, two] if one.contains("can't be read as a patch")
                    && two.contains("holds no ```diff block")
            )),
            "{said:?}"
        );
        Ok(())
    }

    #[test]
    fn refuses_a_break_outside_what_the_tests_crate_builds_and_takes_one_in_its_dependency()
    -> Result<(), Unjudged> {
        for (name, function, refused) in [("used", 'u', false), ("apart", 'p', true)] {
            let fx = Fixture::new(name)?;
            let diff = breaks_in(name, function);
            let said = fx.records(&format!("control\n\n{diff}\n{CONTROLS_NEW}\n"))?;
            let why = format!("crates/{name}/src/lib.rs isn't code `cargo build -p x` compiles");
            assert_eq!(
                (
                    said.refused.len(),
                    said.refused.iter().any(|r| r.contains(&why)),
                    said.warned
                ),
                (usize::from(refused), refused, Vec::new()),
                "{name}: {:?}",
                said.refused
            );
        }
        Ok(())
    }

    #[test]
    fn checks_a_control_of_a_test_beside_a_macro_and_an_old_test_a_macro_elsewhere_cant_make()
    -> Result<(), Unjudged> {
        let fx = Fixture::new("macros")?;
        fx.git(&["checkout", "--quiet", "main"])?;
        let made = "\ncases!(other);\n";
        fx.write("crates/apart/src/lib.rs", made)?;
        let beside = LIB_AT_BASE.replace(
            "    use super::*;\n",
            "    use super::*;\n    cases!(other);\n",
        );
        fx.write(LIB, &beside)?;
        fx.git(&["commit", "--quiet", "-am", "macros at the base"])?;
        fx.git(&["checkout", "--quiet", "-B", "work"])?;
        let open = beside.strip_suffix("}\n").unwrap_or(&beside);
        fx.write(LIB, &format!("{open}\n{NEW_TEST}"))?;
        fx.git(&["commit", "--quiet", "-am", "a new test"])?;
        let stale = BREAKS_A.replace("-    1", "-    9");
        for (diff, line, why) in [
            (stale.as_str(), CONTROLS_NEW, "doesn't apply to HEAD"),
            (
                BREAKS_A,
                "Control: tests::old: return 2 -> fails",
                "isn't new on this branch",
            ),
            (
                BREAKS_A,
                "Control: x › tests::old: return 2 -> fails",
                "isn't new on this branch",
            ),
        ] {
            fx.git(&["checkout", "--quiet", "-B", "case", "work"])?;
            let said = fx.records(&format!("control\n\n{diff}\n{line}\n"));
            assert!(
                matches!(&said, Ok(Records { refused, warned }) if warned.is_empty()
                    && matches!(refused.as_slice(), [one] if one.contains(why))),
                "{said:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn takes_no_fn_the_lines_prose_names_for_a_test() -> Result<(), Unjudged> {
        let fx = Fixture::new("prose")?;
        fx.write(
            "crates/apart/src/lib.rs",
            "pub fn p() -> u8 {\n    1\n}\n\npub fn expected() {}\n",
        )?;
        fx.git(&["commit", "--quiet", "-am", "a fn the prose names"])?;
        let said = fx.records(&format!(
            "control\n\n{BREAKS_A}\nControl: tests::new: made expected wrong -> fails\n"
        ))?;
        assert_eq!(said, Records::default());
        Ok(())
    }

    #[test]
    fn refuses_a_line_that_names_no_new_test_saying_which_it_is() -> Result<(), Unjudged> {
        for (name, line, why) in [
            (
                "old",
                "Control: tests::old: return 2 -> fails",
                "x › tests::old isn't new on this branch",
            ),
            (
                "gone",
                "Control: tests::gone: return 2 -> fails",
                "names no test of this branch",
            ),
        ] {
            let fx = Fixture::new(name)?;
            let said = fx.records(&format!("control\n\n{BREAKS_A}\n{line}\n"))?;
            assert!(
                matches!(said.refused.as_slice(), [one] if one.contains(why))
                    && said.warned.is_empty(),
                "{said:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn refuses_a_break_that_doesnt_apply_or_is_missing() -> Result<(), Unjudged> {
        for (name, block, why) in [
            (
                "stale",
                BREAKS_A.replace("-    1", "-    9"),
                "doesn't apply to HEAD",
            ),
            ("bare", String::new(), "holds no ```diff block"),
        ] {
            let fx = Fixture::new(name)?;
            let said = fx.records(&format!("control\n\n{block}\n{CONTROLS_NEW}\n"))?;
            assert!(
                matches!(said.refused.as_slice(), [one] if one.contains(why)),
                "{said:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn warns_of_what_only_a_run_can_settle_and_refuses_none_of_it() -> Result<(), Unjudged> {
        let fx = Fixture::new("warns")?;
        let lib = fs::read_to_string(fx.dir.join(LIB))?;
        fx.write(LIB, &format!("{lib}\nmod made {{\n    cases!(one);\n}}\n"))?;
        fx.git(&["commit", "--quiet", "-am", "a macro"])?;
        let said = fx.records(&format!(
            "control\n\n{BREAKS_A}\nControl: made::one: return 2 -> fails\n"
        ))?;
        assert_eq!(said.refused, Vec::<String>::new());
        assert!(
            matches!(said.warned.as_slice(), [one] if one.contains("a macro crates/x/src/lib.rs runs may make it")),
            "{said:?}"
        );
        let moved = fx.records(&format!(
            "moved\n\nMoved: x › a -> x › tests\n{CONTROLS_NEW}\n"
        ))?;
        assert_eq!(
            (moved.refused.len(), moved.warned.len()),
            (0, 2),
            "{moved:?}"
        );
        Ok(())
    }
}
