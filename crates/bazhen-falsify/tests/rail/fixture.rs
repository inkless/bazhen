//! A throwaway repository whose main has a TypeScript source and test, and a branch in a linked
//! worktree that changes both, as `scripts/falsify.medium.test.ts` builds it; with the stub tools
//! on PATH, and a bogus `GIT_DIR` and `GIT_INDEX_FILE` that must never reach git or the tests.

use std::error::Error;
use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bazhen_falsify::rust_half::{Branch, Judgement, RUST_DEADLINE, judge_within};
use bazhen_test_signal::{Signal, signal_group};
use serde_json::{Value, json};

use crate::stubs::{
    STUB_CARGO, STUB_LLVM_COV, STUB_LLVM_PROFDATA, STUB_MUTANTS, STUB_NEXTEST, STUB_PNPM,
    STUB_RUSTC,
};

pub(crate) type Result<T, E = Box<dyn Error>> = std::result::Result<T, E>;

pub(crate) const LIB: &str = "crates/x/src/lib.rs";
pub(crate) const SOURCE: &str = "packages/a/src/x.ts";
pub(crate) const TEST: &str = "packages/a/src/x.test.ts";
/// A trailer that answers the branch's TypeScript test, and names no Rust test.
pub(crate) const CONTROL: &str =
    "Control: packages/a/src/x.test.ts › caps: return v = 1 -> expected 2, got 1";

pub(crate) const FALSIFY: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../scripts/falsify.ts");
pub(crate) const RAIL: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../scripts/xtask.sh");
const RAIL_ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

/// Which falsify judges a branch's TypeScript tests: `scripts/falsify.ts`, or the rail itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Half {
    Node,
    /// Only the vitest half's cases, which run on Linux alone, judge through the rail.
    #[cfg(target_os = "linux")]
    Rail,
}

/// Runs `case` on a fixture of its own.
pub(crate) fn with_fixture(case: impl FnOnce(&mut Fx) -> Result<()>) -> Result<()> {
    case(&mut Fx::new()?)
}

/// How a run of falsify ended, and what it said on stdout, then stderr.
#[derive(Debug)]
pub(crate) struct Outcome {
    pub(crate) status: Option<i32>,
    pub(crate) output: String,
}

pub(crate) struct Fx {
    pub(crate) root: PathBuf,
    pub(crate) repo: PathBuf,
    pub(crate) linked: PathBuf,
    pub(crate) tmp: PathBuf,
    log: PathBuf,
    pub(crate) base: String,
}

impl Drop for Fx {
    fn drop(&mut self) {
        // A fixture left behind is only space in the temporary folder.
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// A run a case started in a process group of its own. A case that ends before it is reaped, at a
/// failed assertion or `?`, kills its group and reaps it, so nothing it started outlives the case.
pub(crate) struct Running {
    child: Child,
    reaped: bool,
}

impl Running {
    fn new(child: Child) -> Self {
        Self {
            child,
            reaped: false,
        }
    }

    pub(crate) fn id(&self) -> u32 {
        self.child.id()
    }

    /// Whether it has ended, without waiting.
    pub(crate) fn has_ended(&mut self) -> Result<bool> {
        let ended = self.child.try_wait()?.is_some();
        self.reaped |= ended;
        Ok(ended)
    }

    /// Waits for it to end, and its exit code: none when a signal ended it.
    pub(crate) fn wait(&mut self) -> Result<Option<i32>> {
        let status = self.child.wait()?;
        self.reaped = true;
        Ok(status.code())
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if !self.reaped {
            // Its group may be gone already; either way it is reaped.
            let _ = signal_group(self.child.id(), Signal::KILL);
            let _ = self.child.wait();
        }
    }
}

/// Writes `text` to `file` under `dir`, making its folders.
pub(crate) fn write(dir: &Path, file: &str, text: &str) -> Result<()> {
    let path = dir.join(file);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, text)?;
    Ok(())
}

/// The cargo home the caller builds with: the rail links its downloads to build itself and capped.
fn real_cargo_home() -> PathBuf {
    std::env::var_os("CARGO_HOME").map_or_else(
        || PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".cargo"),
        PathBuf::from,
    )
}

impl Fx {
    pub(crate) fn new() -> Result<Self> {
        static FIXTURES: AtomicUsize = AtomicUsize::new(0);
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let name = format!(
            "bz-fixture-falsify-{}-{}-{nanos}",
            std::process::id(),
            FIXTURES.fetch_add(1, Ordering::SeqCst)
        );
        let made = std::env::temp_dir().join(name);
        fs::create_dir(&made)?;
        let root = made.canonicalize()?;
        let mut fx = Self {
            repo: root.join("repo"),
            linked: root.join("linked"),
            tmp: root.join("tmp"),
            log: root.join("stub.log"),
            base: String::new(),
            root,
        };
        fs::create_dir(&fx.tmp)?;
        for (name, text) in [
            ("pnpm", STUB_PNPM),
            ("cargo-nextest", STUB_NEXTEST),
            ("cargo-mutants", STUB_MUTANTS),
            ("cargo", STUB_CARGO),
        ] {
            let path = fx.root.join("bin").join(name);
            write(&fx.root, &format!("bin/{name}"), text)?;
            fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
        }
        // A cargo home of the fixture's own, for the configs a case puts there, with the caller's
        // downloads, which the rail builds from.
        let home = fx.root.join("cargo-home");
        fs::create_dir(&home)?;
        for downloads in ["registry", "git"] {
            symlink(real_cargo_home().join(downloads), home.join(downloads))?;
        }
        fs::write(&fx.log, "")?;

        fs::create_dir(&fx.repo)?;
        let repo = fx.repo.clone();
        fx.git(&repo, &["init", "--quiet", "--initial-branch=main"])?;
        fx.git(&repo, &["config", "user.name", "Falsify Test"])?;
        fx.git(&repo, &["config", "user.email", "falsify@example.com"])?;
        write(&repo, SOURCE, "export const v = 1;\n")?;
        write(
            &repo,
            TEST,
            "import { v } from \"./x.ts\";\nit(\"v\", () => {});\n",
        )?;
        fx.git(&repo, &["add", SOURCE, TEST])?;
        fx.git(&repo, &["commit", "--quiet", "-m", "feat: v1"])?;
        fx.git(&repo, &["rev-parse", "HEAD"])?
            .trim()
            .clone_into(&mut fx.base);
        let linked = fx.linked.to_string_lossy().into_owned();
        fx.git(
            &repo,
            &["worktree", "add", "--quiet", "-b", "work", &linked],
        )?;

        let linked = fx.linked.clone();
        write(&linked, SOURCE, "export const v = 2;\n")?;
        write(
            &linked,
            TEST,
            "import { v } from \"./x.ts\";\nit(\"v\", () => {});\nit(\"caps\", () => {});\n",
        )?;
        fx.git(&linked, &["add", SOURCE, TEST])?;
        fx.git(&linked, &["commit", "--quiet", "-m", "feat: v2"])?;
        Ok(fx)
    }

    /// The environment for every command: no inherited repository, no user or system git config.
    fn env(&self, extra: &[(&str, &str)]) -> Vec<(OsString, OsString)> {
        let mut env: Vec<(OsString, OsString)> = std::env::vars_os()
            .filter(|(name, _)| {
                let name = name.to_string_lossy();
                // The rail judges as it does by default, whatever the run's own environment says.
                !name.starts_with("GIT_") && name != "BZ_FALSIFY_VITEST_HALF"
            })
            .collect();
        let mut path = OsString::from(self.root.join("bin"));
        path.push(":");
        path.push(std::env::var_os("PATH").unwrap_or_default());
        let set: [(&str, OsString); 7] = [
            ("GIT_CONFIG_GLOBAL", "/dev/null".into()),
            ("GIT_CONFIG_NOSYSTEM", "1".into()),
            ("PATH", path),
            ("TMPDIR", self.tmp.clone().into()),
            ("STUB_LOG", self.log.clone().into()),
            ("STUB_STATUS", "failed".into()),
            ("CARGO_HOME", self.root.join("cargo-home").into()),
        ];
        let extra = extra.iter().map(|(k, v)| (*k, OsString::from(v)));
        for (name, value) in set.into_iter().chain(extra) {
            env.retain(|(n, _)| n != name);
            env.push((name.into(), value));
        }
        env
    }

    /// Runs git in `cwd`, and returns what it printed.
    pub(crate) fn git(&self, cwd: &Path, args: &[&str]) -> Result<String> {
        let out = Command::new("git")
            .args(args)
            .current_dir(cwd)
            .env_clear()
            .envs(self.env(&[]))
            .stdin(Stdio::null())
            .output()?;
        if !out.status.success() {
            return Err(format!("git {args:?}: {}", String::from_utf8_lossy(&out.stderr)).into());
        }
        Ok(String::from_utf8(out.stdout)?)
    }

    /// falsify with `args` in the branch's worktree, ready to start: `node scripts/falsify.ts`, or
    /// `scripts/xtask.sh falsify`, which judges it all itself by default.
    fn half_command(&self, half: Half, args: &[&str], extra: &[(&str, &str)]) -> Command {
        let mut command = match half {
            Half::Node => {
                let mut node = Command::new("node");
                node.arg(FALSIFY);
                node
            }
            #[cfg(target_os = "linux")]
            Half::Rail => {
                let mut rail = Command::new(RAIL);
                rail.arg("falsify");
                rail
            }
        };
        let bogus = [
            ("GIT_DIR", self.root.join("bogus.git")),
            ("GIT_INDEX_FILE", self.root.join("bogus-index")),
        ];
        command
            .args(args)
            .current_dir(&self.linked)
            .env_clear()
            .envs(self.env(extra))
            .envs(bogus)
            .stdin(Stdio::null());
        command
    }

    /// Runs falsify with `args` through `half`, to its end.
    pub(crate) fn falsify(
        &self,
        half: Half,
        args: &[&str],
        extra: &[(&str, &str)],
    ) -> Result<Outcome> {
        let out = self.half_command(half, args, extra).output()?;
        Ok(Outcome {
            status: out.status.code(),
            output: format!(
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            ),
        })
    }

    /// Starts falsify against the base through `half`, in a process group of its own, its output
    /// discarded.
    pub(crate) fn start_half(&self, half: Half, extra: &[(&str, &str)]) -> Result<Running> {
        let child = self
            .half_command(half, &["--base", &self.base], extra)
            .process_group(0)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        Ok(Running::new(child))
    }

    /// Runs falsify against the base, to its end.
    pub(crate) fn against_base(&self, extra: &[(&str, &str)]) -> Result<Outcome> {
        self.falsify(Half::Node, &["--base", &self.base], extra)
    }

    /// Starts falsify against the base in a process group of its own, its output discarded.
    pub(crate) fn start(&self, extra: &[(&str, &str)]) -> Result<Running> {
        self.start_half(Half::Node, extra)
    }

    /// Starts falsify against the base in a process group of its own, its output written to `to`.
    pub(crate) fn start_writing(&self, extra: &[(&str, &str)], to: &Path) -> Result<Running> {
        let out = fs::File::create(to)?;
        let child = self
            .half_command(Half::Node, &["--base", &self.base], extra)
            .process_group(0)
            .stdout(out.try_clone()?)
            .stderr(out)
            .spawn()?;
        Ok(Running::new(child))
    }

    /// Starts the rail's Rust half on the branch against the base, with no `scripts/falsify.ts`
    /// around it, in a process group of its own, its output discarded.
    pub(crate) fn start_rail(&self, extra: &[(&str, &str)]) -> Result<Running> {
        let head = self.git(&self.linked, &["rev-parse", "HEAD"])?;
        let child = Command::new(RAIL)
            .args([
                "falsify",
                "--rust-half",
                "--base",
                &self.base,
                "--head",
                head.trim(),
            ])
            .current_dir(&self.linked)
            .env_clear()
            .envs(self.env(extra))
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        Ok(Running::new(child))
    }

    /// The rail's Rust half on the branch against the base, in this process rather than through
    /// `scripts/falsify.ts`, so a case can give it a cap of a few mutants.
    pub(crate) fn judge_at_most(&self, max_mutants: usize) -> Result<Judgement> {
        let start = std::time::Instant::now();
        self.judge_within(max_mutants, RUST_DEADLINE, &|| start.elapsed())
    }

    /// The branch judged with `deadline`, by the clock `elapsed`.
    pub(crate) fn judge_within(
        &self,
        max_mutants: usize,
        deadline: Duration,
        elapsed: &dyn Fn() -> Duration,
    ) -> Result<Judgement> {
        let head = self.git(&self.linked, &["rev-parse", "HEAD"])?;
        let branch = Branch {
            top: self.linked.clone(),
            rail_root: Path::new(RAIL_ROOT).canonicalize()?,
            base: self.base.clone(),
            head: head.trim().to_owned(),
            env: self.env(&[]).into_iter().collect(),
            ports: Vec::new(),
        };
        Ok(judge_within(&branch, max_mutants, deadline, elapsed)?)
    }

    pub(crate) fn stub_log(&self) -> String {
        fs::read_to_string(&self.log).unwrap_or_default()
    }

    /// The pid on the stub log's first `<word> <pid>` line, once one is there within `bound`.
    pub(crate) fn logged_pid(&self, word: &str, bound: Duration) -> Option<i32> {
        let start = Instant::now();
        while start.elapsed() < bound {
            let found = self
                .stub_log()
                .lines()
                .find_map(|line| line.strip_prefix(word)?.strip_prefix(' ')?.parse().ok());
            if found.is_some() {
                return found;
            }
            thread::sleep(Duration::from_millis(100));
        }
        None
    }

    /// How many runs of the Rust tests the stub logged.
    pub(crate) fn runs(&self) -> usize {
        self.stub_log()
            .lines()
            .filter(|l| l.starts_with("RUN: "))
            .count()
    }

    /// falsify's worktrees registered with the repository.
    pub(crate) fn falsify_worktrees(&self) -> Result<Vec<String>> {
        Ok(self
            .git(&self.repo, &["worktree", "list", "--porcelain"])?
            .lines()
            .filter(|l| {
                l.strip_prefix("worktree ")
                    .and_then(|path| path.rsplit('/').next())
                    .is_some_and(|name| name.starts_with("bz-falsify-"))
            })
            .map(str::to_owned)
            .collect())
    }

    /// What a run left: its worktrees, and anything in the temporary folder.
    pub(crate) fn leftovers(&self) -> Result<Vec<String>> {
        let mut left = self.falsify_worktrees()?;
        for entry in fs::read_dir(&self.tmp)? {
            left.push(entry?.file_name().to_string_lossy().into_owned());
        }
        Ok(left)
    }

    /// The environment that gives port-cover a toolchain of stubs, made here: a `rustc` first on
    /// PATH, in a folder of its own, that names a sysroot holding `llvm-profdata` and `llvm-cov`.
    pub(crate) fn cover_toolchain(&self) -> Result<[(&'static str, String); 2]> {
        let bin = "lib/rustlib/stub-host/bin";
        for (file, text) in [
            ("cover-bin/rustc".to_owned(), STUB_RUSTC),
            (format!("sysroot/{bin}/llvm-profdata"), STUB_LLVM_PROFDATA),
            (format!("sysroot/{bin}/llvm-cov"), STUB_LLVM_COV),
        ] {
            write(&self.root, &file, text)?;
            fs::set_permissions(self.root.join(file), fs::Permissions::from_mode(0o755))?;
        }
        let path = std::env::join_paths(
            [self.root.join("cover-bin"), self.root.join("bin")]
                .into_iter()
                .chain(std::env::split_paths(
                    &std::env::var_os("PATH").unwrap_or_default(),
                )),
        )?;
        Ok([
            ("PATH", path.into_string().map_err(|_| "PATH isn't UTF-8")?),
            (
                "STUB_SYSROOT",
                self.root.join("sysroot").to_string_lossy().into_owned(),
            ),
        ])
    }

    /// Commits a Cargo workspace whose tests are `names`, on the branch.
    pub(crate) fn add_rust_tests(&self, names: &[&str]) -> Result<()> {
        write(&self.linked, "Cargo.toml", "[workspace]\n")?;
        write(&self.linked, "rust-tests.txt", &lines(names))?;
        self.git(&self.linked, &["add", "Cargo.toml", "rust-tests.txt"])?;
        self.commit(&["-m", "test: rust", "-m", CONTROL])
    }

    /// Commits on the branch, with `args` after `git commit --quiet`.
    pub(crate) fn commit(&self, args: &[&str]) -> Result<()> {
        let mut all = vec!["commit", "--quiet"];
        all.extend(args);
        self.git(&self.linked, &all).map(drop)
    }

    /// Gives main a Cargo workspace whose tests are `names`, and rebases the branch onto it.
    pub(crate) fn rust_on_main(&mut self, names: &[&str], extra: &[(&str, &str)]) -> Result<()> {
        let repo = self.repo.clone();
        write(&repo, "Cargo.toml", "[workspace]\n")?;
        write(&repo, "rust-tests.txt", &lines(names))?;
        let mut add = vec!["add", "Cargo.toml", "rust-tests.txt"];
        for (file, text) in extra {
            write(&repo, file, text)?;
            add.push(file);
        }
        self.git(&repo, &add)?;
        self.git(&repo, &["commit", "--quiet", "-m", "build: rust"])?;
        self.git(&repo, &["rev-parse", "HEAD"])?
            .trim()
            .clone_into(&mut self.base);
        self.git(&self.linked, &["rebase", "--quiet", "main"])
            .map(drop)
    }

    /// Main has a crate whose test is `tests::kept`; the branch adds `b` and `tests`, with
    /// `mutants` listed and these `marker|test|panic location` kills, under a trailer that names
    /// no Rust test.
    pub(crate) fn mutated_branch(
        &mut self,
        tests: &[&str],
        mutants: &[Value],
        kills: &[&str],
        extra: &[(&str, &str)],
    ) -> Result<()> {
        self.rust_on_main(&["tests::kept"], &[(LIB, LIB_BEFORE)])?;
        let linked = self.linked.clone();
        write(&linked, LIB, &lib_after())?;
        let mut all = vec!["tests::kept"];
        all.extend(tests);
        write(&linked, "rust-tests.txt", &lines(&all))?;
        write(
            &linked,
            "mutants.json",
            &Value::from(mutants.to_vec()).to_string(),
        )?;
        write(&linked, "kills.txt", &lines(kills))?;
        let mut add = vec!["add", LIB, "rust-tests.txt", "mutants.json", "kills.txt"];
        for (file, text) in extra {
            write(&linked, file, text)?;
            add.push(file);
        }
        self.git(&linked, &add)?;
        self.commit(&["-m", "feat: b", "-m", CONTROL])
    }
}

pub(crate) fn lines(items: &[&str]) -> String {
    items.iter().flat_map(|i| [*i, "\n"]).collect()
}

const LIB_BEFORE: &str = "fn a() -> u8 {\n    1\n}\n";

/// `b`, then its tests, as rustfmt writes them; the tests' lines are 8 to 15.
pub(crate) fn lib_after() -> String {
    [
        LIB_BEFORE,
        "fn b() -> u8 {\n    2\n}\n",
        "\n#[cfg(test)]\nmod tests {\n    use super::*;\n\n    fn twice() {\n        \
         assert_eq!(b(), 2);\n    }\n}\n",
    ]
    .concat()
}

/// A panic on a line of the tests.
pub(crate) const ASSERTION: &str = "crates/x/src/lib.rs:13:9";
/// A panic in `b`, which the branch adds.
pub(crate) const IN_PRODUCT: &str = "crates/x/src/lib.rs:5:5";
/// A panic in `a`, which the branch leaves as it was.
pub(crate) const IN_UNCHANGED_PRODUCT: &str = "crates/x/src/lib.rs:2:5";

/// A cargo-mutants listing entry for a mutant of `b` that makes its `    2` into `    0`.
pub(crate) fn mutant_of_b(name: &str) -> Value {
    mutant_of_b_as(name, "    2", "    0 /* MUTATED */")
}

/// A cargo-mutants listing entry for a mutant of `b`, whose patch makes `from` into `to`.
pub(crate) fn mutant_of_b_as(name: &str, from: &str, to: &str) -> Value {
    json!({
        "name": format!("{LIB}:5:5: {name}"),
        "file": LIB,
        "span": { "start": { "line": 5, "column": 5 }, "end": { "line": 5, "column": 6 } },
        "function": {
            "function_name": "b",
            "return_type": "-> u8",
            "span": { "start": { "line": 4, "column": 1 }, "end": { "line": 6, "column": 2 } },
        },
        "diff": format!("--- {LIB}\n+++ {name}\n@@ -4,3 +4,3 @@\n fn b() -> u8 {{\n-{from}\n+{to}\n }}\n"),
    })
}

/// Whether `pid` runs: listed, and not a zombie waiting to be reaped.
pub(crate) fn alive(pid: i32) -> bool {
    fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
        stat.rsplit_once(") ")
            .is_some_and(|(_, fields)| !fields.starts_with('Z'))
    })
}

/// Whether `pid` has stopped within `bound`.
pub(crate) fn stops_within(pid: i32, bound: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < bound {
        if !alive(pid) {
            return true;
        }
        thread::sleep(Duration::from_millis(50));
    }
    !alive(pid)
}
