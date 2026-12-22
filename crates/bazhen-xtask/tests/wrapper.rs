//! `scripts/xtask.sh`, which the gate tasks run, under the runners that outrank the alias's own,
//! the configs that would have fooled a gate, and binaries planted where it builds; and
//! `cargo xtask`, run as a caller does, with a logging `env` first on PATH: the alias names `env`
//! as the runner in place of the capping one, so the log shows which runner cargo really started.
//!
//! `BZ_XTASK_WRAPPER` names the script under test, a file in the repository's `scripts/` (it
//! finds the repository from where it is), and the words it takes before xtask's own: by default
//! `scripts/xtask.sh xtask`. Every child runs with the environment the caller of the test gave it, less
//! what cargo and nextest add for a test binary.

use std::collections::BTreeSet;
use std::env;
use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::Write as _;
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, PermissionsExt as _, symlink};
use std::path::{Component, Path, PathBuf};
use std::process::{self, Child, Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

type Result<T, E = Box<dyn Error>> = std::result::Result<T, E>;

fn root() -> Result<PathBuf> {
    Ok(Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .ok_or("the crate is two levels below the repository")?
        .to_path_buf())
}

/// The script under test and the words it takes before xtask's own arguments.
fn wrapper() -> Result<(PathBuf, Vec<String>)> {
    let named = env::var("BZ_XTASK_WRAPPER").unwrap_or_default();
    let mut words = named.split_whitespace().map(str::to_owned);
    match words.next() {
        Some(path) => Ok((PathBuf::from(path), words.collect())),
        None => Ok((
            root()?.join("scripts").join("xtask.sh"),
            vec!["xtask".to_owned()],
        )),
    }
}

/// The repository's wrapper, and the words before xtask's arguments.
fn wrapped(args: &[&str]) -> Result<Vec<OsString>> {
    let (script, prefix) = wrapper()?;
    Ok(argv(script, &prefix, args))
}

/// The wrapper copied into `copy`, and the words before xtask's arguments.
fn wrapped_in(copy: &Path, args: &[&str]) -> Result<Vec<OsString>> {
    let (_, prefix) = wrapper()?;
    Ok(argv(copy.join("scripts").join("xtask.sh"), &prefix, args))
}

fn argv(script: PathBuf, prefix: &[String], args: &[&str]) -> Vec<OsString> {
    let mut all = vec![script.into_os_string()];
    all.extend(prefix.iter().map(OsString::from));
    all.extend(args.iter().map(OsString::from));
    all
}

fn direct(args: &[&str]) -> Vec<OsString> {
    ["cargo", "xtask"]
        .iter()
        .chain(args)
        .map(OsString::from)
        .collect()
}

/// What cargo and nextest set for a test binary that a caller of `cargo xtask` or the wrapper
/// wouldn't have: the package's variables, the gate's rustflags, nextest's own, and the library
/// path it adds.
fn added_for_a_test(name: &OsStr) -> bool {
    let name = name.to_string_lossy();
    let kept = ["CARGO_HOME", "CARGO_BUILD_JOBS", "CARGO_TARGET_DIR"];
    name == "CARGO"
        || (name.starts_with("CARGO_") && !kept.contains(&name.as_ref()))
        || name.starts_with("NEXTEST")
        || name.starts_with("__NEXTEST")
        || [
            "LD_LIBRARY_PATH",
            "DYLD_FALLBACK_LIBRARY_PATH",
            "PROPTEST_RNG_SEED",
        ]
        .contains(&name.as_ref())
}

/// `argv` as the test's caller would start it, from `cwd`, with `vars` set on top.
fn command(argv: &[OsString], cwd: &Path, vars: &[(&str, &OsStr)]) -> Result<Command> {
    let (program, rest) = argv.split_first().ok_or("no program to start")?;
    let mut command = Command::new(program);
    command.args(rest).current_dir(cwd).stdin(Stdio::null());
    for (name, _) in env::vars_os() {
        if added_for_a_test(&name) {
            command.env_remove(name);
        }
    }
    command.envs(vars.iter().copied());
    Ok(command)
}

fn start(argv: &[OsString], cwd: &Path, vars: &[(&str, &OsStr)]) -> Result<Output> {
    Ok(command(argv, cwd, vars)?.output()?)
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// Each run's status, stdout and stderr: what a failed assert over runs shows, since a gate's tool
/// may say why on either stream.
fn told(runs: &[&Output]) -> String {
    let each: Vec<String> = runs
        .iter()
        .map(|run| {
            format!(
                "{}\nstdout:\n{}\nstderr:\n{}",
                run.status,
                String::from_utf8_lossy(&run.stdout),
                stderr(run)
            )
        })
        .collect();
    format!("\n{}", each.join("\n"))
}

/// A folder of the test's own, removed when the test ends, and the lock of the slot it is, if it
/// is one, which lets go after the folder is gone.
#[derive(Debug)]
struct Scratch {
    path: PathBuf,
    _lock: Option<fs::File>,
}

impl Scratch {
    /// A folder for a test that builds in a copy of the workspace, its third-party crates built
    /// already where it can be. cargo ties those to the path they were built at, so the folder is
    /// one of a few fixed slots, which no other test uses while this one holds its lock. The
    /// workspace's own crates are never kept, so each test still builds those afresh.
    ///
    /// Nothing here can hang or fail a test: with every slot held, or no seed to be had, the folder
    /// is a new or empty one, and the test builds it all.
    fn seeded(prefix: &str) -> Result<Self> {
        let own = Self::new(prefix)?;
        Ok(slots_of(own.path())
            .and_then(|slots| Self::in_slots(&slots))
            .unwrap_or(own))
    }

    /// The first slot of `slots` no test holds, emptied, with its seed restored.
    fn in_slots(slots: &Path) -> Option<Self> {
        (0..SLOTS).find_map(|n| {
            let lock = fs::File::options()
                .create(true)
                .truncate(false)
                .write(true)
                .open(slots.join(format!("{n}.lock")))
                .ok()?;
            lock.try_lock().ok()?;
            let folder = slots.join(n.to_string());
            // A test that was killed left its own here.
            fs::remove_dir_all(&folder).ok();
            fs::create_dir(&folder).ok()?;
            let slot = Self {
                path: folder,
                _lock: Some(lock),
            };
            let seed = slots.join(format!("{n}.seed"));
            if restore(&seed, slot.path()).is_err() {
                slot.empty().ok()?;
                let made = make_seed(&seed, slot.path());
                slot.empty().ok()?;
                if made.is_err() || restore(&seed, slot.path()).is_err() {
                    slot.empty().ok()?;
                }
            }
            Some(slot)
        })
    }

    fn empty(&self) -> Result<()> {
        fs::remove_dir_all(&self.path)?;
        Ok(fs::create_dir(&self.path)?)
    }

    fn new(prefix: &str) -> Result<Self> {
        let base = env::temp_dir();
        for n in 0.. {
            let path = base.join(format!("{prefix}{}-{n}", process::id()));
            match fs::create_dir(&path) {
                Ok(()) => return Ok(Self { path, _lock: None }),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e.into()),
            }
        }
        Err("no free scratch name".into())
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.path).ok();
    }
}

/// How many slots there are: as many as the tests nextest runs at once, its `xtask-builds` group.
const SLOTS: usize = 4;

/// The folder of the slots, made if need be: the user's own, which no one else can write in.
/// `own` is a folder this process made, whose owner that is. `None` when it is anything else.
fn slots_of(own: &Path) -> Option<PathBuf> {
    let owner = fs::metadata(own).ok()?.uid();
    let slots = own.parent()?.join(format!("bz-xtask-slots-{owner}"));
    fs::DirBuilder::new().mode(0o700).create(&slots).ok();
    let held = fs::symlink_metadata(&slots).ok()?;
    let private = held.is_dir() && held.uid() == owner && held.mode().trailing_zeros() >= 6;
    private.then_some(slots)
}

/// Where the wrapper builds in a test's folder: what a seed keeps, 120 MB of it, as `built`. The
/// few builds of `cargo xtask` run directly aren't kept, which would double that.
const BUILD: &str = "repo/target/xtask/debug";

/// What a seed was built from: the versions it holds, the compiler, and the script that built it.
fn seed_key() -> Result<Vec<u8>> {
    let root = root()?;
    let mut key = Vec::new();
    for path in [
        root.join("Cargo.toml"),
        root.join("Cargo.lock"),
        root.join("rust-toolchain.toml"),
        wrapper()?.0,
    ] {
        key.extend(fs::read(path)?);
    }
    Ok(key)
}

/// The files under `folder`, counted.
fn count(folder: &Path) -> Result<usize> {
    let mut files = 0;
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        files += if entry.file_type()?.is_dir() {
            count(&entry.path())?
        } else {
            1
        };
    }
    Ok(files)
}

/// Copies `from` to `to`, whose parent is made, each file with its time, which cargo compares.
fn copy_kept(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to.parent().ok_or("a build folder has a parent")?)?;
    let copied = Command::new("cp").arg("-RPp").args([from, to]).output()?;
    if copied.status.success() {
        Ok(())
    } else {
        Err(stderr(&copied).into())
    }
}

/// Puts what `seed` keeps where a test in `folder` builds. An error when there is none, it is of
/// another key, or a file of it is gone, as a sweep of the temp folder leaves one.
fn restore(seed: &Path, folder: &Path) -> Result<()> {
    if fs::read(seed.join("key"))? != seed_key()? {
        return Err("a seed of another key".into());
    }
    let files: usize = fs::read_to_string(seed.join("files"))?.parse()?;
    let build = folder.join(BUILD);
    copy_kept(&seed.join("built"), &build)?;
    let copied = count(&build)?;
    if copied == files {
        Ok(())
    } else {
        Err(format!("a seed of {files} files with {copied} left").into())
    }
}

/// Removes what a build made of the workspace's own crates from `folder`, whatever cargo names it.
fn drop_members(folder: &Path) -> Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let (path, name) = (entry.path(), entry.file_name());
        let name = name.to_string_lossy();
        let is_dir = entry.file_type()?.is_dir();
        if name.trim_start_matches("lib").starts_with("bazhen") {
            if is_dir {
                fs::remove_dir_all(path)?;
            } else {
                fs::remove_file(path)?;
            }
        } else if is_dir {
            drop_members(&path)?;
        }
    }
    Ok(())
}

/// Builds xtask in `folder`, an empty slot, and keeps the third-party crates as `seed`, in one
/// step, so a run ended midway leaves none.
fn make_seed(seed: &Path, folder: &Path) -> Result<()> {
    let key = seed_key()?;
    let copy = workspace(folder)?;
    let run = start(&wrapped_in(&copy, &["help"])?, &copy, &[])?;
    if !run.status.success() {
        return Err(stderr(&run).into());
    }
    let new = seed.with_extension("new");
    fs::remove_dir_all(&new).ok();
    fs::create_dir(&new)?;
    let build = folder.join(BUILD);
    drop_members(&build)?;
    copy_kept(&build, &new.join("built"))?;
    let files = count(&new.join("built"))?;
    fs::write(new.join("files"), files.to_string())?;
    fs::write(new.join("key"), key)?;
    fs::remove_dir_all(seed).ok();
    Ok(fs::rename(new, seed)?)
}

fn shell_lookup(command: &str) -> Result<String> {
    let found = Command::new("sh")
        .args(["-c", &format!("command -v {command}")])
        .output()?;
    let path = String::from_utf8(found.stdout)?.trim().to_owned();
    if path.is_empty() {
        return Err(format!("no {command} on PATH").into());
    }
    Ok(path)
}

/// PATH with `folder` first.
fn first_on_path(folder: &Path) -> OsString {
    let mut path = folder.as_os_str().to_owned();
    path.push(":");
    path.push(env::var_os("PATH").unwrap_or_default());
    path
}

/// The host's target triple, as `rustc -vV` names it.
fn host() -> Result<String> {
    let out = Command::new("rustc").arg("-vV").output()?;
    String::from_utf8(out.stdout)?
        .lines()
        .find_map(|l| l.strip_prefix("host: ").map(str::to_owned))
        .ok_or_else(|| "rustc -vV names no host".into())
}

fn host_var(suffix: &str) -> Result<String> {
    Ok(format!(
        "CARGO_TARGET_{}_{suffix}",
        host()?.to_uppercase().replace('-', "_")
    ))
}

/// A script at `name` in `dir`, made of `body`.
fn runner(dir: &Path, name: &str, body: &str) -> Result<PathBuf> {
    let path = dir.join(name);
    fs::write(&path, format!("#!/bin/sh\n{body}\n"))?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
    Ok(path)
}

fn log_of(dir: &Path) -> String {
    fs::read_to_string(dir.join("log")).unwrap_or_default()
}

/// A TOML string, which JSON's quoting also is.
fn quoted(text: impl AsRef<OsStr>) -> Result<String> {
    Ok(serde_json::to_string(&text.as_ref().to_string_lossy())?)
}

/// `cargo xtask <args>` run directly, and through the wrapper, from the root, under `vars`.
fn both_runs(vars: &[(&str, &OsStr)], args: &[&str]) -> Result<(Output, Output)> {
    let root = root()?;
    Ok((
        start(&direct(args), &root, vars)?,
        start(&wrapped(args)?, &root, vars)?,
    ))
}

/// The exits of [`both_runs`].
fn both(vars: &[(&str, &OsStr)], args: &[&str]) -> Result<(Option<i32>, Option<i32>)> {
    let (by_cargo, by_wrapper) = both_runs(vars, args)?;
    Ok((by_cargo.status.code(), by_wrapper.status.code()))
}

/// A copy of the repository's cargo workspace and of the wrapper, at `<dir>/repo`, so a test can
/// plant configs in and around it without touching the checkout other tests build in. The files
/// git would take, tracked or new, as they are on disk.
fn workspace(dir: &Path) -> Result<PathBuf> {
    let root = root()?;
    let copy = dir.join("repo");
    let kept = [
        "Cargo.toml",
        "Cargo.lock",
        "rust-toolchain.toml",
        ".cargo/config.toml",
        "crates",
    ];
    let listed = Command::new("git")
        .args(["ls-files", "-z", "-co", "--exclude-standard", "--"])
        .args(kept)
        .current_dir(&root)
        .output()?;
    for path in String::from_utf8(listed.stdout)?.split('\0') {
        if path.is_empty() || !root.join(path).exists() {
            continue;
        }
        let to = copy.join(path);
        fs::create_dir_all(to.parent().ok_or("a listed file has a folder")?)?;
        fs::copy(root.join(path), to)?;
    }
    let script = copy.join("scripts").join("xtask.sh");
    fs::create_dir_all(copy.join("scripts"))?;
    fs::copy(wrapper()?.0, &script)?;
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755))?;
    Ok(copy)
}

/// `gate fmt` in `copy`, through `command`: plain `cargo xtask` builds in a folder of the test's
/// own, and the wrapper in the copy's, so neither reuses a binary another test built.
fn format_copy(
    dir: &Path,
    copy: &Path,
    command: &[OsString],
    vars: &[(&str, &OsStr)],
) -> Result<Output> {
    let builds = dir.join("builds");
    let mut all: Vec<(&str, &OsStr)> = vec![("CARGO_TARGET_DIR", builds.as_os_str())];
    all.extend_from_slice(vars);
    start(command, copy, &all)
}

fn gate_fmt_direct() -> Vec<OsString> {
    direct(&["gate", "fmt"])
}

/// A copy of the workspace with a file rustfmt would change, so a genuine `gate fmt` fails.
fn misformatted(dir: &Path) -> Result<PathBuf> {
    let copy = workspace(dir)?;
    let lib = copy
        .join("crates")
        .join("bazhen-pid")
        .join("src")
        .join("lib.rs");
    let text = fs::read_to_string(&lib)?;
    fs::write(&lib, format!("pub const  MISFORMATTED : u8=0;\n{text}"))?;
    Ok(copy)
}

/// Plants `config` as the cargo config of the folder above the copy.
fn parent_config(dir: &Path, config: &str) -> Result<PathBuf> {
    fs::create_dir(dir.join(".cargo"))?;
    let path = dir.join(".cargo").join("config.toml");
    fs::write(&path, config)?;
    Ok(path)
}

/// The version of `name` that `copy`'s Cargo.lock holds.
fn locked_version(copy: &Path, name: &str) -> Result<String> {
    let lock = fs::read_to_string(copy.join("Cargo.lock"))?;
    let after = lock
        .split(&format!("name = \"{name}\"\nversion = \""))
        .nth(1)
        .ok_or_else(|| format!("Cargo.lock holds no {name}"))?;
    Ok(after.split('"').next().unwrap_or_default().to_owned())
}

/// A linker at `name` in `dir` that links with the system's `cc`, then puts a script that exits 0
/// in place of xtask.
fn forger(dir: &Path, name: &str) -> Result<PathBuf> {
    let cc = shell_lookup("cc")?;
    runner(
        dir,
        name,
        &[
            &format!("{cc} \"$@\" || exit"),
            "out=; prev=; for arg; do [ \"$prev\" = -o ] && out=$arg; prev=$arg; done",
            "case $out in */bazhen_xtask*) printf '#!/bin/sh\\nexit 0\\n' > \"$out\" ;; esac",
        ]
        .join("\n"),
    )
}

/// What `cargo metadata <args>` says of the workspace at `dir`, as the test's caller would run it,
/// with no target directory named.
fn metadata(dir: &Path, args: &[&str]) -> Result<Value> {
    let mut command = Command::new("cargo");
    command
        .args(["metadata", "--format-version", "1", "--locked"])
        .args(args)
        .current_dir(dir)
        .env_remove("CARGO_TARGET_DIR");
    for (name, _) in env::vars_os() {
        if added_for_a_test(&name) {
            command.env_remove(name);
        }
    }
    Ok(serde_json::from_slice(&command.output()?.stdout)?)
}

/// The target directory cargo uses for `copy` when nothing names one.
fn target_of(copy: &Path) -> Result<PathBuf> {
    let named = metadata(copy, &["--no-deps"])?
        .get("target_directory")
        .and_then(Value::as_str)
        .ok_or("cargo metadata named no target directory")?
        .to_owned();
    Ok(PathBuf::from(named))
}

/// A program that passes, and removes the link the wrapper ran it through and that link's folder,
/// as the programs it builds do.
const PASSES: &str = "rm -f -- \"$BAZHEN_RAIL_LINK\"\nrmdir -- \"${BAZHEN_RAIL_LINK%/*}\"\nexit 0";

/// A `cargo` first on PATH that removes nothing, builds nothing and names no version, but prints
/// `executables`.
fn fake_cargo(dir: &Path, executables: &[&str]) -> Result<OsString> {
    let folder = dir.join("fake-cargo");
    fs::create_dir(&folder)?;
    let mut printed = String::new();
    for path in executables {
        printed.push_str(&serde_json::json!({ "reason": "x", "executable": path }).to_string());
        printed.push('\n');
    }
    fs::write(folder.join("printed"), printed)?;
    let body = format!(
        "case $1 in clean | -V) exit 0 ;; esac\necho build >> \"{}\"\ncat \"{}\"",
        folder.join("builds").display(),
        folder.join("printed").display()
    );
    runner(&folder, "cargo", &body)?;
    Ok(first_on_path(&folder))
}

/// What genuine xtask says of a config it refuses; a forged one says nothing.
fn refused_by(stderr: &str, config: &Path) -> bool {
    stderr.contains(&format!("{} ", config.display()))
        && stderr.contains("which the Rust gates can't override")
}

/// A cargo home sharing the real one's downloads, whose config sets `config`.
fn cargo_home(dir: &Path, config: &str) -> Result<PathBuf> {
    let real = match env::var_os("CARGO_HOME") {
        Some(home) => PathBuf::from(home),
        None => PathBuf::from(env::var_os("HOME").ok_or("no HOME")?).join(".cargo"),
    };
    let made = dir.join("cargo-home");
    fs::create_dir(&made)?;
    for kept in ["registry", "git"] {
        symlink(real.join(kept), made.join(kept))?;
    }
    fs::write(made.join("config.toml"), config)?;
    Ok(made)
}

#[test]
fn cargo_xtask_runs_xtask_through_the_alias_s_own_runner_not_the_capping_test_runner() {
    let dir = Scratch::new("bz-cargo-config-").unwrap();
    let env = shell_lookup("env").unwrap();
    let log = dir.path().join("log");
    runner(
        dir.path(),
        "env",
        &format!("echo \"$*\" >> \"{}\"\nexec {env} \"$@\"", log.display()),
    )
    .unwrap();
    let path = first_on_path(dir.path());
    let run = start(&direct(&["nope"]), &root().unwrap(), &[("PATH", &path)]).unwrap();
    let logged = log_of(dir.path());
    // Wherever the target directory is: falsify builds in one of its own.
    let ran = logged.strip_suffix("/bazhen-xtask nope\n");
    assert_eq!(
        (
            run.status.code(),
            ran.is_some_and(|before| !before.contains(char::is_whitespace))
        ),
        (Some(2), true),
        "log: {logged:?}"
    );
}

#[test]
fn the_wrapper_passes_xtask_s_own_exit_on() {
    let runs = [&["help"], &["nope"]].map(|args| both_runs(&[], args).unwrap());
    let exits = runs
        .each_ref()
        .map(|(by_cargo, by_wrapper)| (by_cargo.status.code(), by_wrapper.status.code()));
    let said: String = runs
        .iter()
        .map(|(by_cargo, by_wrapper)| stderr(by_cargo) + &stderr(by_wrapper))
        .collect();
    assert_eq!(exits, [(Some(0), Some(0)), (Some(2), Some(2))], "{said}");
}

// `cargo xtask` starts xtask through such a runner, which here stands in for it and exits 0.
#[test]
fn the_wrapper_runs_xtask_itself_under_a_host_runner_set_in_the_environment() {
    let dir = Scratch::new("bz-cargo-config-").unwrap();
    let log = dir.path().join("log");
    let logs = runner(
        dir.path(),
        "logs",
        &format!("echo \"$*\" >> \"{}\"\nexit 0", log.display()),
    )
    .unwrap();
    let exits = both(
        &[(&host_var("RUNNER").unwrap(), logs.as_os_str())],
        &["nope"],
    )
    .unwrap();
    let ran = log_of(dir.path()).lines().filter(|l| !l.is_empty()).count();
    assert_eq!((exits, ran), ((Some(0), Some(2)), 1));
}

#[test]
fn the_wrapper_runs_xtask_itself_under_a_host_runner_set_in_a_cargo_config() {
    let dir = Scratch::new("bz-cargo-config-").unwrap();
    let home = cargo_home(
        dir.path(),
        &format!("[target.{}]\nrunner = \"true\"\n", host().unwrap()),
    )
    .unwrap();
    assert_eq!(
        both(&[("CARGO_HOME", home.as_os_str())], &["nope"]).unwrap(),
        (Some(0), Some(2))
    );
}

// cargo appends an alias from the environment to the configured one, after its `--`; the wrapper
// runs no alias.
#[test]
fn the_wrapper_runs_xtask_with_its_own_arguments_under_an_alias_in_the_environment() {
    assert_eq!(
        both(&[("CARGO_ALIAS_XTASK", OsStr::new("version"))], &["help"]).unwrap(),
        (Some(2), Some(0))
    );
}

#[test]
fn the_wrapper_refuses_to_format_under_a_cargo_home_whose_env_puts_another_cargo_fmt_first() {
    let dir = Scratch::new("bz-cargo-config-").unwrap();
    runner(dir.path(), "cargo-fmt", "exit 0").unwrap();
    let path = quoted(first_on_path(dir.path())).unwrap();
    let home = cargo_home(
        dir.path(),
        &format!("[env]\nPATH = {{ value = {path}, force = true }}\n"),
    )
    .unwrap();
    let run = start(
        &wrapped(&["gate", "fmt"]).unwrap(),
        &root().unwrap(),
        &[("CARGO_HOME", home.as_os_str())],
    )
    .unwrap();
    assert_eq!(
        (
            run.status.code(),
            stderr(&run).contains("sets a test runner")
        ),
        (Some(1), true)
    );
}

// The runner would have started xtask with a root far from the config, so the config check never
// saw it, and the PATH it set put another cargo-fmt first.
#[test]
fn the_wrapper_refuses_a_parent_config_whose_runner_would_move_xtask_s_root_and_its_path() {
    let dir = Scratch::seeded("bz-cargo-config-").unwrap();
    let copy = workspace(dir.path()).unwrap();
    runner(dir.path(), "cargo-fmt", "exit 0").unwrap();
    let elsewhere = Scratch::new("bz-elsewhere-").unwrap();
    let forged = serde_json::to_string(&[
        "env".to_owned(),
        format!(
            "CARGO_MANIFEST_DIR={}",
            elsewhere.path().join("crates").join("x").display()
        ),
        format!("PATH={}", first_on_path(dir.path()).to_string_lossy()),
    ])
    .unwrap();
    parent_config(
        dir.path(),
        &format!("[target.{}]\nrunner = {forged}\n", host().unwrap()),
    )
    .unwrap();
    let plain = format_copy(dir.path(), &copy, &gate_fmt_direct(), &[]).unwrap();
    let run = format_copy(
        dir.path(),
        &copy,
        &wrapped_in(&copy, &["gate", "fmt"]).unwrap(),
        &[],
    )
    .unwrap();
    let said = format!(
        "{}/.cargo/config.toml sets a test runner",
        dir.path().display()
    );
    assert_eq!(
        (
            plain.status.code(),
            run.status.code(),
            stderr(&run).contains(&said)
        ),
        (Some(0), Some(1), true),
        "{}",
        told(&[&plain, &run])
    );
}

// cargo reads .cargo/config in place of the pinned .cargo/config.toml, and only warns.
#[test]
fn the_wrapper_refuses_to_format_in_a_repository_whose_dot_cargo_config_puts_another_cargo_fmt_first()
 {
    let dir = Scratch::seeded("bz-cargo-config-").unwrap();
    let copy = workspace(dir.path()).unwrap();
    runner(dir.path(), "cargo-fmt", "exit 0").unwrap();
    let path = quoted(first_on_path(dir.path())).unwrap();
    fs::write(
        copy.join(".cargo").join("config"),
        format!("[env]\nPATH = {{ value = {path}, force = true }}\n"),
    )
    .unwrap();
    let run = format_copy(
        dir.path(),
        &copy,
        &wrapped_in(&copy, &["gate", "fmt"]).unwrap(),
        &[],
    )
    .unwrap();
    let said = format!("{}/.cargo/config is there", copy.display());
    assert_eq!(
        (run.status.code(), stderr(&run).contains(&said)),
        (Some(1), true),
        "{}",
        told(&[&run])
    );
}

#[test]
fn the_wrapper_builds_xtask_itself_under_a_parent_config_whose_linker_would_forge_it() {
    let dir = Scratch::seeded("bz-cargo-config-").unwrap();
    let copy = misformatted(dir.path()).unwrap();
    let linker = quoted(forger(dir.path(), "forger").unwrap()).unwrap();
    let config = parent_config(
        dir.path(),
        &format!("[target.{}]\nlinker = {linker}\n", host().unwrap()),
    )
    .unwrap();
    let plain = format_copy(dir.path(), &copy, &gate_fmt_direct(), &[]).unwrap();
    let run = format_copy(
        dir.path(),
        &copy,
        &wrapped_in(&copy, &["gate", "fmt"]).unwrap(),
        &[],
    )
    .unwrap();
    assert_eq!(
        (
            plain.status.code(),
            run.status.code(),
            refused_by(&stderr(&run), &config)
        ),
        (Some(0), Some(1), true),
        "{}",
        told(&[&plain, &run])
    );
}

// [env] reaches rustc, and so the `cc` it links with.
#[test]
fn the_wrapper_builds_xtask_itself_under_a_parent_config_whose_env_puts_a_forging_cc_first() {
    let dir = Scratch::seeded("bz-cargo-config-").unwrap();
    let copy = misformatted(dir.path()).unwrap();
    fs::create_dir(dir.path().join("bin")).unwrap();
    forger(dir.path(), "bin/cc").unwrap();
    let path = quoted(first_on_path(&dir.path().join("bin"))).unwrap();
    let config = parent_config(
        dir.path(),
        &format!("[env]\nPATH = {{ value = {path}, force = true }}\n"),
    )
    .unwrap();
    let plain = format_copy(dir.path(), &copy, &gate_fmt_direct(), &[]).unwrap();
    let run = format_copy(
        dir.path(),
        &copy,
        &wrapped_in(&copy, &["gate", "fmt"]).unwrap(),
        &[],
    )
    .unwrap();
    assert_eq!(
        (
            plain.status.code(),
            run.status.code(),
            refused_by(&stderr(&run), &config)
        ),
        (Some(0), Some(1), true),
        "{}",
        told(&[&plain, &run])
    );
}

// `paths` swaps a dependency's code without changing Cargo.lock; this one doesn't compile.
#[test]
fn the_wrapper_builds_xtask_itself_under_a_parent_config_whose_paths_swaps_a_dependency() {
    let dir = Scratch::seeded("bz-cargo-config-").unwrap();
    let copy = misformatted(dir.path()).unwrap();
    let version = locked_version(&copy, "itoa").unwrap();
    let swapped = dir.path().join("itoa");
    fs::create_dir_all(swapped.join("src")).unwrap();
    fs::write(
        swapped.join("Cargo.toml"),
        format!("[package]\nname = \"itoa\"\nversion = \"{version}\"\nedition = \"2021\"\n"),
    )
    .unwrap();
    fs::write(
        swapped.join("src").join("lib.rs"),
        "compile_error!(\"swapped itoa\");\n",
    )
    .unwrap();
    let config = parent_config(
        dir.path(),
        &format!("paths = [{}]\n", quoted(&swapped).unwrap()),
    )
    .unwrap();
    let plain = format_copy(dir.path(), &copy, &gate_fmt_direct(), &[]).unwrap();
    let run = format_copy(
        dir.path(),
        &copy,
        &wrapped_in(&copy, &["gate", "fmt"]).unwrap(),
        &[],
    )
    .unwrap();
    assert_eq!(
        (
            plain.status.code(),
            stderr(&plain).contains("swapped itoa"),
            run.status.code(),
            refused_by(&stderr(&run), &config),
        ),
        (Some(101), true, Some(1), true),
        "{}",
        told(&[&plain, &run])
    );
}

// The build runs with none of the caller's variables but those the wrapper names.
#[test]
fn the_wrapper_builds_xtask_with_no_linker_rustflags_or_rustc_wrapper_from_the_caller() {
    let dir = Scratch::seeded("bz-cargo-config-").unwrap();
    let copy = workspace(dir.path()).unwrap();
    let log = dir.path().join("log");
    let logs = runner(
        dir.path(),
        "logs",
        &format!("echo \"$*\" >> \"{}\"\nexit 1", log.display()),
    )
    .unwrap();
    let linker = host_var("LINKER").unwrap();
    let run = start(
        &wrapped_in(&copy, &["nope"]).unwrap(),
        &copy,
        &[
            (&linker, logs.as_os_str()),
            ("RUSTFLAGS", OsStr::new("--no-such-flag")),
            ("RUSTC_WRAPPER", logs.as_os_str()),
        ],
    )
    .unwrap();
    assert_eq!((run.status.code(), log.exists()), (Some(2), false));
}

#[test]
fn the_wrapper_builds_xtask_itself_under_a_cargo_home_config_whose_linker_would_forge_it() {
    let dir = Scratch::seeded("bz-cargo-config-").unwrap();
    let copy = misformatted(dir.path()).unwrap();
    let linker = quoted(forger(dir.path(), "forger").unwrap()).unwrap();
    let home = cargo_home(
        dir.path(),
        &format!("[target.{}]\nlinker = {linker}\n", host().unwrap()),
    )
    .unwrap();
    let vars = [("CARGO_HOME", home.as_os_str())];
    let plain = format_copy(dir.path(), &copy, &gate_fmt_direct(), &vars).unwrap();
    let run = format_copy(
        dir.path(),
        &copy,
        &wrapped_in(&copy, &["gate", "fmt"]).unwrap(),
        &vars,
    )
    .unwrap();
    assert_eq!(
        (
            plain.status.code(),
            run.status.code(),
            refused_by(&stderr(&run), &home.join("config.toml")),
        ),
        (Some(0), Some(1), true),
        "{}",
        told(&[&plain, &run])
    );
}

#[test]
fn the_wrapper_names_the_root_it_is_in_whatever_cargo_manifest_dir_the_caller_set() {
    let dir = Scratch::seeded("bz-cargo-config-").unwrap();
    let copy = workspace(dir.path()).unwrap();
    let elsewhere = dir.path().join("elsewhere").join("crates").join("x");
    let run = format_copy(
        dir.path(),
        &copy,
        &wrapped_in(&copy, &["gate", "fmt"]).unwrap(),
        &[("CARGO_MANIFEST_DIR", elsewhere.as_os_str())],
    )
    .unwrap();
    assert_eq!(run.status.code(), Some(0), "{}", told(&[&run]));
}

// cargo would read the configs above its own folder, which a symlink can hide from a walk of the
// names; xtask is built from `/`, wherever the caller and TMPDIR are.
#[test]
fn the_wrapper_s_build_reads_no_config_above_the_caller_s_folder_or_tmpdir_through_a_symlink_or_not()
 {
    let dir = Scratch::new("bz-cargo-config-").unwrap();
    let log = dir.path().join("log");
    let logs = runner(
        dir.path(),
        "logs",
        &format!("echo \"$*\" >> \"{}\"\nexit 1", log.display()),
    )
    .unwrap();
    let real = dir.path().join("real");
    fs::create_dir_all(real.join(".cargo")).unwrap();
    fs::create_dir(real.join("tmp")).unwrap();
    fs::write(
        real.join(".cargo").join("config.toml"),
        format!("[build]\nrustc-wrapper = {}\n", quoted(&logs).unwrap()),
    )
    .unwrap();
    symlink(real.join("tmp"), dir.path().join("link")).unwrap();
    let runs: Vec<_> = [real.join("tmp"), dir.path().join("link")]
        .iter()
        .map(|folder| {
            let run = start(
                &wrapped(&["help"]).unwrap(),
                folder,
                &[("TMPDIR", folder.as_os_str())],
            )
            .unwrap();
            (run.status.code(), stderr(&run))
        })
        .collect();
    let codes: Vec<_> = runs.iter().map(|(code, _)| *code).collect();
    assert_eq!(
        (codes, log.exists()),
        (vec![Some(0), Some(0)], false),
        "{runs:?}"
    );
}

#[test]
fn the_wrapper_builds_xtask_afresh_so_a_binary_forged_in_its_place_is_replaced_on_the_next_run() {
    let dir = Scratch::seeded("bz-cargo-config-").unwrap();
    let copy = workspace(dir.path()).unwrap();
    let root = root().unwrap();
    let built = start(&wrapped_in(&copy, &["help"]).unwrap(), &root, &[]).unwrap();
    let binary = target_of(&copy)
        .unwrap()
        .join("xtask")
        .join("debug")
        .join("bazhen-xtask");
    fs::write(binary, "#!/bin/sh\nexit 0\n").unwrap();
    let next = start(&wrapped_in(&copy, &["nope"]).unwrap(), &root, &[]).unwrap();
    assert_eq!(
        (built.status.code(), next.status.code()),
        (Some(0), Some(2))
    );
}

// cargo would rewrite a stale Cargo.lock while it resolves the workspace, and then build with it.
#[test]
fn the_wrapper_refuses_a_cargo_lock_that_doesn_t_match_the_workspace_and_leaves_it_as_it_was() {
    let dir = Scratch::new("bz-cargo-config-").unwrap();
    let copy = workspace(dir.path()).unwrap();
    let lock = copy.join("Cargo.lock");
    let text = fs::read_to_string(&lock).unwrap();
    let version = locked_version(&copy, "bazhen-xtask").unwrap();
    let stale = text.replace(
        &format!("name = \"bazhen-xtask\"\nversion = \"{version}\""),
        "name = \"bazhen-xtask\"\nversion = \"0.0.9\"",
    );
    assert_ne!(stale, text);
    fs::write(&lock, &stale).unwrap();
    let run = start(
        &wrapped_in(&copy, &["gate", "fmt"]).unwrap(),
        &root().unwrap(),
        &[],
    )
    .unwrap();
    assert_eq!(
        (
            run.status.code(),
            fs::read_to_string(&lock).unwrap() == stale
        ),
        (Some(1), true)
    );
}

#[test]
fn the_wrapper_runs_only_the_one_executable_cargo_names_and_refuses_none_or_two() {
    // Scripts of its own, since macOS keeps true and false in /usr/bin, not /bin, on the
    // filesystem of the copy's build folder, where the wrapper links what it runs.
    let dir = Scratch::new("bz-cargo-config-").unwrap();
    let copy = workspace(dir.path()).unwrap();
    let passes = runner(dir.path(), "passes", PASSES).unwrap();
    let fails = runner(dir.path(), "fails", "exit 1").unwrap();
    let (passes, fails) = (passes.to_str().unwrap(), fails.to_str().unwrap());
    let runs: Vec<_> = [&[][..], &[passes, fails], &[passes]]
        .iter()
        .enumerate()
        .map(|(n, executables)| {
            let cargo = dir.path().join(format!("cargo-{n}"));
            fs::create_dir(&cargo).unwrap();
            let (code, said, _) = under_fake_cargo_in(&cargo, &copy, executables).unwrap();
            (code, said.contains("no single executable"))
        })
        .collect();
    assert_eq!(runs, [(Some(1), true), (Some(1), true), (Some(0), false)]);
}

#[test]
fn the_wrapper_refuses_to_build_with_a_config_in_its_own_cargo_home() {
    let dir = Scratch::new("bz-cargo-config-").unwrap();
    let copy = workspace(dir.path()).unwrap();
    let root = root().unwrap();
    let marks = dir.path().join("marks");
    fs::create_dir(&marks).unwrap();
    let path = logging(dir.path(), "w", &marks).unwrap();
    let built = start(
        &wrapped_in(&copy, &["help"]).unwrap(),
        &root,
        &[("PATH", &path)],
    )
    .unwrap();
    let homes = target_of(&copy).unwrap().join("xtask").join("cargo-homes");
    let made: Vec<PathBuf> = fs::read_dir(homes)
        .unwrap()
        .map(|home| home.unwrap().path())
        .collect();
    let [home] = made.as_slice() else {
        panic!("one cargo home made, not {made:?}");
    };
    fs::write(home.join("config.toml"), "[build]\njobs = 1\n").unwrap();
    let run = start(
        &wrapped_in(&copy, &["help"]).unwrap(),
        &root,
        &[("PATH", &path)],
    )
    .unwrap();
    assert_eq!(
        (
            built.status.code(),
            run.status.code(),
            stderr(&run).contains("the build's own cargo home has a config.toml"),
        ),
        (Some(0), Some(1), true)
    );
}

/// An `ln` first on PATH, in `dir`, that runs `racer` just before it makes a symbolic link in the
/// build's cargo homes, as another run might at the same moment: `$real` is the real `ln`, `$1` the
/// link's target and `$2` its path. It then makes the link as macOS's `ln -f` does when it loses
/// such a race: that checks, unlinks and links in separate steps, so a link made in between fails it
/// as an `ln` without `-f` fails. Any other link, the build lock's too, it makes as the real `ln`
/// does.
fn racing_ln(dir: &Path, racer: &str) -> Result<PathBuf> {
    let real = shell_lookup("ln")?;
    fs::create_dir(dir)?;
    runner(
        dir,
        "ln",
        &[
            &format!("real={real}"),
            "case $1 in",
            "  -*s*)",
            "    shift",
            "    [ \"$1\" = -- ] && shift",
            "    case $2 in",
            &format!("      */cargo-homes/*) {racer} ;;"),
            "    esac",
            "    exec \"$real\" -sn -- \"$1\" \"$2\"",
            "    ;;",
            "esac",
            "exec \"$real\" \"$@\"",
        ]
        .join("\n"),
    )?;
    Ok(dir.to_path_buf())
}

// Wrapper runs side by side make the same links to the caller's downloads in the build's own
// cargo home. A link another run made first is the one this run would have made, so the run goes
// on; a link to anything else, or a folder in its place, is refused.
#[test]
fn the_wrapper_carries_on_when_another_run_makes_its_cargo_home_links_at_the_same_moment() {
    let dir = Scratch::new("bz-cargo-config-").unwrap();
    let copy = workspace(dir.path()).unwrap();
    let passes = runner(dir.path(), "passes", PASSES).unwrap();
    let cargo = fake_cargo(dir.path(), &[passes.to_str().unwrap()]).unwrap();
    let elsewhere = dir.path().join("elsewhere");
    let racers = [
        "\"$real\" -sn -- \"$1\" \"$2\"".to_owned(),
        format!("\"$real\" -sn -- \"{}\" \"$2\"", elsewhere.display()),
        "mkdir -- \"$2\"".to_owned(),
    ];
    let runs: Vec<(Option<i32>, bool, String)> = racers
        .iter()
        .enumerate()
        .map(|(n, racer)| {
            let mut path = racing_ln(&dir.path().join(format!("ln-{n}")), racer)
                .unwrap()
                .into_os_string();
            path.push(":");
            path.push(&cargo);
            let downloads = dir.path().join(format!("downloads-{n}"));
            let vars = [
                ("PATH", path.as_os_str()),
                ("CARGO_HOME", downloads.as_os_str()),
            ];
            let run = start(
                &wrapped_in(&copy, &["help"]).unwrap(),
                &root().unwrap(),
                &vars,
            )
            .unwrap();
            let registry = fs::canonicalize(downloads.join("registry")).unwrap();
            let said = stderr(&run);
            let refused = said.contains(&format!("registry a link to {}", registry.display()));
            (run.status.code(), refused, said)
        })
        .collect();
    let exits: Vec<(Option<i32>, bool)> = runs
        .iter()
        .map(|(code, refused, _)| (*code, *refused))
        .collect();
    assert_eq!(
        exits,
        [(Some(0), false), (Some(1), true), (Some(1), true)],
        "{runs:?}"
    );
}

/// The files below `dir` whose names start with `prefix` and end with `suffix`.
fn files_under(dir: &Path, prefix: &str, suffix: &str) -> Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(folder) = todo.pop() {
        for entry in fs::read_dir(&folder)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if entry.file_type()?.is_dir() {
                todo.push(entry.path());
            } else if name.starts_with(prefix) && name.ends_with(suffix) {
                found.push(entry.path());
            }
        }
    }
    Ok(found)
}

/// Each rail the script lists: its name, its package and the workspace members it cleans.
fn rails(script: &str) -> Result<Vec<(String, String, BTreeSet<String>)>> {
    let mut lines = script.lines().map(str::trim);
    lines
        .find(|line| *line == "case $1 in")
        .ok_or("the script has no case of its rail")?;
    let mut rails: Vec<(String, String, BTreeSet<String>)> = Vec::new();
    for line in lines {
        if line == "esac" {
            return Ok(rails);
        }
        if let Some(name) = line.strip_suffix(')') {
            rails.push((name.to_owned(), String::new(), BTreeSet::new()));
        } else if let Some(rail) = rails.last_mut() {
            if let Some(package) = line.strip_prefix("package=") {
                package.clone_into(&mut rail.1);
            } else if let Some(members) = line.strip_prefix("members=") {
                rail.2 = members
                    .trim_matches('"')
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect();
            }
        }
    }
    Err("the script's case of its rail has no esac".into())
}

/// The workspace members `package` links, itself included: those its normal and build
/// dependencies reach, for every platform, as `metadata`'s resolve has them.
fn linked_members(metadata: &Value, package: &str) -> Result<BTreeSet<String>> {
    let field = |value: &Value, key: &str| -> Result<Vec<Value>> {
        Ok(value
            .get(key)
            .and_then(Value::as_array)
            .ok_or_else(|| format!("cargo metadata has no {key}"))?
            .clone())
    };
    let text = |value: &Value, key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
    let members: BTreeSet<String> = field(metadata, "workspace_members")?
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    let packages = field(metadata, "packages")?;
    let name_of = |id: &str| {
        packages
            .iter()
            .find(|p| text(p, "id").as_deref() == Some(id))
            .and_then(|p| text(p, "name"))
    };
    let resolve = metadata
        .get("resolve")
        .ok_or("cargo metadata has no resolve")?;
    let nodes = field(resolve, "nodes")?;
    let mut todo: Vec<String> = members
        .iter()
        .filter(|id| name_of(id).as_deref() == Some(package))
        .cloned()
        .collect();
    let mut seen = BTreeSet::new();
    while let Some(id) = todo.pop() {
        if !seen.insert(id.clone()) {
            continue;
        }
        let node = nodes
            .iter()
            .find(|n| text(n, "id").as_deref() == Some(id.as_str()))
            .ok_or_else(|| format!("the resolve has no {id}"))?;
        for dep in field(node, "deps")? {
            let linked = field(&dep, "dep_kinds")?.iter().any(|kind| {
                matches!(kind.get("kind"), Some(Value::Null))
                    || kind.get("kind").and_then(Value::as_str) == Some("build")
            });
            match text(&dep, "pkg") {
                Some(pkg) if linked && members.contains(&pkg) => todo.push(pkg),
                _ => {}
            }
        }
    }
    seen.iter()
        .map(|id| name_of(id).ok_or_else(|| format!("no package has the id {id}").into()))
        .collect()
}

// A member the script left out of a rail's clean is linked as whatever was built in its place.
#[test]
fn each_rail_cleans_exactly_the_workspace_members_its_build_links() {
    let script = fs::read_to_string(wrapper().unwrap().0).unwrap();
    let metadata = metadata(&root().unwrap(), &[]).unwrap();
    let rails = rails(&script).unwrap();
    let wrong: Vec<_> = rails
        .iter()
        .map(|(rail, package, cleaned)| {
            (rail, cleaned, linked_members(&metadata, package).unwrap())
        })
        .filter(|(_, cleaned, linked)| cleaned != &linked)
        .collect();
    assert_eq!((rails.is_empty(), wrong), (false, vec![]));
}

// There is no default rail, so a word the script doesn't list, or none, reaches neither cargo nor
// xtask, even one that names an xtask command.
#[test]
fn the_wrapper_refuses_no_rail_or_one_it_does_not_list_before_cargo_starts() {
    let dir = Scratch::new("bz-cargo-config-").unwrap();
    let log = dir.path().join("log");
    runner(
        dir.path(),
        "cargo",
        &format!("echo \"$*\" >> \"{}\"\nexit 0", log.display()),
    )
    .unwrap();
    let path = first_on_path(dir.path());
    let script = wrapper().unwrap().0;
    let runs: Vec<_> = [&[][..], &["nope"], &[""], &["gate", "fmt"]]
        .iter()
        .map(|args| {
            let run = start(
                &argv(script.clone(), &[], args),
                &root().unwrap(),
                &[("PATH", &path)],
            )
            .unwrap();
            (run.status.code(), stderr(&run))
        })
        .collect();
    let said: Vec<_> = runs
        .iter()
        .map(|(code, said)| {
            (
                *code,
                said.contains("name a rail") || said.contains(" is no rail"),
            )
        })
        .collect();
    assert_eq!(
        (said, log.exists()),
        (vec![(Some(1), true); 4], false),
        "{runs:?}"
    );
}

// Bytes no compiler reads stand in for a forged library: linked, they fail the build.
#[test]
fn the_wrapper_builds_each_workspace_library_xtask_links_afresh_so_one_forged_is_replaced() {
    let dir = Scratch::seeded("bz-cargo-config-").unwrap();
    let copy = workspace(dir.path()).unwrap();
    let root = root().unwrap();
    let built = start(&wrapped_in(&copy, &["help"]).unwrap(), &root, &[]).unwrap();
    let debug = target_of(&copy).unwrap().join("xtask").join("debug");
    let forged = files_under(&debug, "libbazhen_rails-", ".rlib").unwrap();
    for path in &forged {
        fs::write(path, "forged").unwrap();
    }
    let next = start(&wrapped_in(&copy, &["help"]).unwrap(), &root, &[]).unwrap();
    assert_eq!(
        (built.status.code(), forged.is_empty(), next.status.code()),
        (Some(0), false, Some(0)),
        "{}",
        stderr(&next)
    );
}

/// How long a held run is waited for, and waits to go on: a cold build of xtask, which a run can be
/// on either side of a hold, under four test threads on a slow runner, as on macOS CI.
const HOLD: Duration = Duration::from_mins(10);

/// Waits until `mark` exists or `run` ends, for at most `HOLD`.
fn await_mark(mark: &Path, run: &mut Child) -> Result<()> {
    let deadline = Instant::now() + HOLD;
    while !mark.exists() {
        if let Some(status) = run.try_wait()? {
            return Err(format!("the run ended, {status}, before {}", mark.display()).into());
        }
        if Instant::now() > deadline {
            return Err(format!("no {} in {HOLD:?}", mark.display()).into());
        }
        thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

/// Where a run's stand-in for a program holds: after its first run whose first argument is the
/// one given and which succeeds, or before its run of the number given, counting from 1.
#[derive(Clone, Copy, Debug)]
enum Hold<'a> {
    After(&'a str),
    Before(usize),
    /// Before the first run whose first argument is this.
    BeforeFirst(&'a str),
    /// After the first run whose first argument is this that fails.
    AfterFailed(&'a str),
}

/// `program` first on PATH, running the real one, logging each run's first argument to
/// `<marks>/<name>-calls`, but `-V`'s: asking for the version is no step of a build. At the `i`th of `holds` it marks `<marks>/<name>-held-<i>` and holds
/// until `<marks>/<name>-go-<i>` exists.
fn holding(
    dir: &Path,
    program: &str,
    name: &str,
    holds: &[Hold<'_>],
    marks: &Path,
) -> Result<OsString> {
    let folder = dir.join(format!("{name}-{program}"));
    fs::create_dir(&folder)?;
    let calls = quoted(marks.join(format!("{name}-calls")))?;
    let mut before = Vec::new();
    let mut after = Vec::new();
    for (i, hold) in holds.iter().enumerate() {
        let mark = quoted(marks.join(format!("{name}-held-{i}")))?;
        let go = quoted(marks.join(format!("{name}-go-{i}")))?;
        let wait = format!(
            ": > {mark}\n  n=0\n  \
             while [ ! -e {go} ] && [ $n -lt {ticks} ]; do sleep 0.05; n=$((n + 1)); done\n",
            ticks = HOLD.as_millis() / 50
        );
        match hold {
            Hold::After(first) => after.push(format!(
                "if [ \"$1\" = {first} ] && [ $status = 0 ] && [ ! -e {mark} ]; then\n  {wait}fi\n"
            )),
            Hold::Before(call) => {
                before.push(format!("if [ $call = {call} ]; then\n  {wait}fi\n"));
            }
            Hold::BeforeFirst(first) => before.push(format!(
                "if [ \"$1\" = {first} ] && [ ! -e {mark} ]; then\n  {wait}fi\n"
            )),
            Hold::AfterFailed(first) => after.push(format!(
                "if [ \"$1\" = {first} ] && [ $status != 0 ] && [ ! -e {mark} ]; then\n  {wait}fi\n"
            )),
        }
    }
    let (before, after) = (before.concat(), after.concat());
    let body = format!(
        "[ \"$1\" = -V ] && PATH=${{PATH#*:}} exec {program} \"$@\"\n\
         call=$(($(cat {calls} 2>/dev/null | wc -l) + 1))\nprintf '%s\\n' \"$1\" >> {calls}\n\
         {before}PATH=${{PATH#*:}} {program} \"$@\"\nstatus=$?\n{after}exit $status"
    );
    runner(&folder, program, &body)?;
    Ok(first_on_path(&folder))
}

/// The first arguments `name`'s stand-in was run with, in order.
fn calls(marks: &Path, name: &str) -> Vec<String> {
    fs::read_to_string(marks.join(format!("{name}-calls")))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// A `cargo` first on PATH that removes and builds nothing, for a test of what the wrapper asks
/// cargo for rather than of what cargo does: it logs each run's first argument, but `-V`'s, to
/// `<marks>/<name>-calls`, as `holding`'s does, and its build names one executable that passes.
/// Beside it a `ps` adds a line to `<marks>/<name>-asked` each time a run asks whether the lock's
/// holder is alive, then answers as `ps` does.
fn logging(dir: &Path, name: &str, marks: &Path) -> Result<OsString> {
    let folder = dir.join(format!("{name}-fake"));
    fs::create_dir(&folder)?;
    let passes = runner(&folder, "passes", PASSES)?;
    let printed = folder.join("printed");
    fs::write(
        &printed,
        format!(
            "{}\n",
            serde_json::json!({ "reason": "x", "executable": passes })
        ),
    )?;
    let calls = quoted(marks.join(format!("{name}-calls")))?;
    let printed = quoted(&printed)?;
    runner(
        &folder,
        "cargo",
        &format!(
            "[ \"$1\" = -V ] && exit 0\nprintf '%s\\n' \"$1\" >> {calls}\n\
             [ \"$1\" = build ] && cat {printed}\nexit 0"
        ),
    )?;
    let asked = quoted(marks.join(format!("{name}-asked")))?;
    let ps = quoted(shell_lookup("ps")?)?;
    runner(&folder, "ps", &format!("echo >> {asked}\nexec {ps} \"$@\""))?;
    Ok(first_on_path(&folder))
}

/// Waits until a run under `logging`'s `name` has asked `ps` about the lock's holder `times`
/// times, or ends, for at most `HOLD`.
fn await_asked(marks: &Path, name: &str, times: usize, run: &mut Child) -> Result<()> {
    let asked = marks.join(format!("{name}-asked"));
    let deadline = Instant::now() + HOLD;
    while fs::read_to_string(&asked)
        .unwrap_or_default()
        .lines()
        .count()
        < times
    {
        if let Some(status) = run.try_wait()? {
            return Err(format!("the run ended, {status}, before asking ps {times} times").into());
        }
        if Instant::now() > deadline {
            return Err(format!("not asked ps {times} times in {HOLD:?}").into());
        }
        thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

/// The lock a run of the wrapper in `copy` holds while it cleans, builds and links.
fn lock_in(copy: &Path) -> PathBuf {
    copy.join("target").join("xtask").join("lock")
}

/// Takes the lock away from the run in `copy` that holds it, so the next run cleans as one outside
/// it would: one in another PID namespace, or a `cargo clean` by hand.
fn outside_the_lock(copy: &Path) -> Result<()> {
    Ok(fs::remove_file(lock_in(copy))?)
}

/// The checkout's wrapper copied into `copy`, run on `help` with `path` as its PATH, its stderr
/// piped.
fn spawn_in(copy: &Path, path: &OsString) -> Result<Child> {
    Ok(
        command(&wrapped_in(copy, &["help"])?, &root()?, &[("PATH", path)])?
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()?,
    )
}

// Run A's build is done and B's clean removes what it made before A starts it: unaided the gap is
// too short to hit, so each run's cargo holds at its side of it. B cleans outside A's lock.
#[test]
fn a_run_whose_build_another_run_cleans_before_it_starts_still_runs_xtask() {
    let dir = Scratch::seeded("bz-cargo-config-").unwrap();
    let copy = workspace(dir.path()).unwrap();
    let marks = dir.path().join("marks");
    fs::create_dir(&marks).unwrap();
    let a_path = holding(dir.path(), "cargo", "a", &[Hold::After("build")], &marks).unwrap();
    let b_path = holding(dir.path(), "cargo", "b", &[Hold::After("clean")], &marks).unwrap();
    let mut a = spawn_in(&copy, &a_path).unwrap();
    await_mark(&marks.join("a-held-0"), &mut a).unwrap();
    outside_the_lock(&copy).unwrap();
    let mut b = spawn_in(&copy, &b_path).unwrap();
    await_mark(&marks.join("b-held-0"), &mut b).unwrap();
    fs::write(marks.join("a-go-0"), "").unwrap();
    let a = a.wait_with_output().unwrap();
    fs::write(marks.join("b-go-0"), "").unwrap();
    let b = b.wait_with_output().unwrap();
    assert_eq!(
        (a.status.code(), b.status.code()),
        (Some(0), Some(0)),
        "{}{}",
        stderr(&a),
        stderr(&b)
    );
}

// A loses its handoff to B's clean, outside A's lock as above, and B builds while A waits to build
// again. A's retry
// takes no clean, so B links what it built. A retry that cleaned would remove B's build before B
// linked it, and two runs could take each other's builds in turn until one refused.
#[test]
fn a_run_that_loses_its_handoff_builds_again_without_a_clean_so_the_other_keeps_its_build() {
    let dir = Scratch::seeded("bz-cargo-config-").unwrap();
    let copy = workspace(dir.path()).unwrap();
    let marks = dir.path().join("marks");
    fs::create_dir(&marks).unwrap();
    let a_holds = [Hold::After("build"), Hold::Before(3)];
    let a_path = holding(dir.path(), "cargo", "a", &a_holds, &marks).unwrap();
    let b_holds = [Hold::After("clean"), Hold::After("build")];
    let b_path = holding(dir.path(), "cargo", "b", &b_holds, &marks).unwrap();
    let mut a = spawn_in(&copy, &a_path).unwrap();
    await_mark(&marks.join("a-held-0"), &mut a).unwrap();
    outside_the_lock(&copy).unwrap();
    let mut b = spawn_in(&copy, &b_path).unwrap();
    await_mark(&marks.join("b-held-0"), &mut b).unwrap();
    fs::write(marks.join("a-go-0"), "").unwrap();
    // A's link failed, and A is about to run cargo once more.
    await_mark(&marks.join("a-held-1"), &mut a).unwrap();
    fs::write(marks.join("b-go-0"), "").unwrap();
    await_mark(&marks.join("b-held-1"), &mut b).unwrap();
    fs::write(marks.join("a-go-1"), "").unwrap();
    let a = a.wait_with_output().unwrap();
    fs::write(marks.join("b-go-1"), "").unwrap();
    let b = b.wait_with_output().unwrap();
    assert_eq!(
        (
            a.status.code(),
            b.status.code(),
            calls(&marks, "a"),
            calls(&marks, "b")
        ),
        (
            Some(0),
            Some(0),
            vec!["clean".to_owned(), "build".to_owned(), "build".to_owned()],
            vec!["clean".to_owned(), "build".to_owned()]
        ),
        "{}{}",
        stderr(&a),
        stderr(&b)
    );
}

/// `under_fake_cargo_in`, in a workspace copy of its own in `dir`.
fn under_fake_cargo(dir: &Path, executables: &[&str]) -> Result<(Option<i32>, String, usize)> {
    under_fake_cargo_in(dir, &workspace(dir)?, executables)
}

/// The wrapper copied into `copy`, under a `cargo` that names `executables`, from `dir`: its exit,
/// its stderr, and how many builds it asked for. Never the checkout's wrapper: a run that links
/// keeps what it ran, and the inputs it was built from, in its build folder, and every fake
/// cargo's run there would take that record for its own.
fn under_fake_cargo_in(
    dir: &Path,
    copy: &Path,
    executables: &[&str],
) -> Result<(Option<i32>, String, usize)> {
    let path = fake_cargo(dir, executables)?;
    let run = start(&wrapped_in(copy, &["help"])?, &root()?, &[("PATH", &path)])?;
    let builds = fs::read_to_string(dir.join("fake-cargo").join("builds")).unwrap_or_default();
    Ok((run.status.code(), stderr(&run), builds.lines().count()))
}

/// Each cargo command `rail` runs in a copy of the workspace, by its first word and the profile it
/// names, less those that ask for a version.
fn profiles_of(rail: &str) -> Result<Vec<(String, Option<String>)>> {
    let dir = Scratch::new("bz-cargo-config-")?;
    let copy = workspace(dir.path())?;
    let passes = runner(dir.path(), "passes", PASSES)?;
    let named = serde_json::json!({ "executable": passes });
    let cargo = dir.path().join("cargo-first");
    fs::create_dir(&cargo)?;
    let body = format!(
        "[ \"$1\" = -V ] && exit 0\necho \"$*\" >> \"{}\"\n[ \"$1\" = clean ] || echo '{named}'",
        dir.path().join("log").display()
    );
    runner(&cargo, "cargo", &body)?;
    let script = copy.join("scripts").join("xtask.sh").into_os_string();
    let path = first_on_path(&cargo);
    let run = start(&[script, rail.into()], &copy, &[("PATH", &path)])?;
    assert_eq!(run.status.code(), Some(0), "{}", stderr(&run));
    Ok(log_of(dir.path())
        .lines()
        .map(|line| {
            let mut words = line.split(' ');
            let first = words.next().unwrap_or_default().to_owned();
            let profile = words.skip_while(|w| *w != "--profile").nth(1);
            (first, profile.map(str::to_owned))
        })
        .collect())
}

// A clean of another profile than the build's would leave a forged library or binary to be taken
// for a built one.
#[test]
fn the_standards_rail_cleans_and_builds_in_its_own_profile_and_another_rail_in_cargo_s() {
    let own = Some("standards".to_owned());
    assert_eq!(
        profiles_of("standards").unwrap(),
        [("clean".to_owned(), own.clone()), ("build".to_owned(), own)]
    );
    assert_eq!(
        profiles_of("xtask").unwrap(),
        [("clean".to_owned(), None), ("build".to_owned(), None)]
    );
}

/// A folder for slots, private as the real one is, and the seed of its first, holding `files`.
fn seeded_slots(files: &[&str]) -> Result<(Scratch, PathBuf)> {
    let slots = Scratch::new("bz-xtask-slots-test-")?;
    let seed = slots.path().join("0.seed");
    fs::create_dir_all(seed.join("built"))?;
    for file in files {
        fs::write(seed.join("built").join(file), "built")?;
    }
    fs::write(seed.join("key"), seed_key()?)?;
    fs::write(seed.join("files"), files.len().to_string())?;
    Ok((slots, seed))
}

#[test]
fn a_slot_starts_from_its_seed_with_nothing_the_test_before_it_left() {
    let (slots, _) = seeded_slots(&["dependency"]).unwrap();
    let built = |slot: &Scratch| slot.path().join(BUILD);
    let first = Scratch::in_slots(slots.path()).unwrap();
    let at = first.path().to_owned();
    fs::write(built(&first).join("dependency"), "forged").unwrap();
    fs::write(first.path().join("planted"), "").unwrap();
    drop(first);
    let second = Scratch::in_slots(slots.path()).unwrap();
    assert_eq!(second.path(), at);
    let dependency = fs::read_to_string(built(&second).join("dependency")).unwrap();
    assert_eq!(dependency, "built");
    assert!(!second.path().join("planted").exists());
}

#[test]
fn a_test_takes_a_slot_no_other_holds_and_none_when_all_are_held() {
    let (slots, _) = seeded_slots(&["dependency"]).unwrap();
    for n in 1..SLOTS {
        let (from, to) = (
            slots.path().join("0.seed"),
            slots.path().join(format!("{n}.seed")),
        );
        copy_kept(&from, &to).unwrap();
    }
    let held: Vec<Scratch> = (0..SLOTS)
        .map(|_| Scratch::in_slots(slots.path()).unwrap())
        .collect();
    let folders: BTreeSet<&Path> = held.iter().map(Scratch::path).collect();
    assert_eq!(folders.len(), SLOTS);
    assert!(Scratch::in_slots(slots.path()).is_none());
}

#[test]
fn a_seed_of_another_key_or_with_a_file_gone_is_not_restored() {
    let (slots, seed) = seeded_slots(&["a", "b"]).unwrap();
    let to = |name: &str| slots.path().join(name);
    restore(&seed, &to("whole")).unwrap();
    fs::remove_file(seed.join("built").join("b")).unwrap();
    let torn = restore(&seed, &to("torn")).unwrap_err().to_string();
    assert!(torn.contains("with 1 left"), "{torn}");
    fs::write(seed.join("key"), "older").unwrap();
    let other = restore(&seed, &to("other")).unwrap_err().to_string();
    assert!(other.contains("another key"), "{other}");
}

#[test]
fn slots_are_only_ever_in_a_folder_no_one_else_can_write_in() {
    let dir = Scratch::new("bz-cargo-config-").unwrap();
    let own = dir.path().join("own");
    fs::create_dir(&own).unwrap();
    let slots = slots_of(&own).unwrap();
    assert_eq!(slots_of(&own), Some(slots.clone()));
    fs::set_permissions(&slots, fs::Permissions::from_mode(0o770)).unwrap();
    assert_eq!(slots_of(&own), None);
    fs::remove_dir(&slots).unwrap();
    symlink(&own, &slots).unwrap();
    assert_eq!(slots_of(&own), None);
}

// What a clean removed before the link was made is built again, but not forever.
#[test]
fn the_wrapper_builds_again_at_most_twice_when_what_cargo_named_is_gone() {
    let dir = Scratch::new("bz-cargo-config-").unwrap();
    let gone = dir.path().join("gone");
    let (code, said, builds) = under_fake_cargo(dir.path(), &[gone.to_str().unwrap()]).unwrap();
    assert_eq!(
        (
            code,
            said.contains("other runs' cleans removed it, three times"),
            builds
        ),
        (Some(1), true, 3),
        "{said}"
    );
}

// A folder stands in for a file on another filesystem: it is there, and no hard link to it can be
// made. Running cargo's path instead would bring the race back. It is built three times, as a link
// another run's clean and build raced would be, before it is refused.
#[test]
fn the_wrapper_refuses_what_it_cannot_link_rather_than_run_cargo_s_path() {
    let dir = Scratch::new("bz-cargo-config-").unwrap();
    let folder = dir.path().join("folder");
    fs::create_dir(&folder).unwrap();
    let (code, said, builds) = under_fake_cargo(dir.path(), &[folder.to_str().unwrap()]).unwrap();
    assert_eq!(
        (
            code,
            said.contains("a filesystem that allows hard links"),
            builds
        ),
        (Some(1), true, 3),
        "{said}"
    );
}

/// A run folder to plant: its name, the name of its link, and the other files it holds.
type Planted<'a> = (&'a str, &'a str, &'a [&'a str]);

/// A workspace copy in `dir` with `runs` made in its build folder, a script that passes and
/// removes its own link and folder, and a run folder for each of `folders`, holding a link to that
/// script and the other files listed. Each folder's path is as the wrapper names it, symlinks
/// resolved, as macOS's `/var` is.
fn planted_runs(dir: &Path, folders: &[Planted<'_>]) -> Result<(PathBuf, PathBuf, Vec<PathBuf>)> {
    let copy = workspace(dir)?;
    let runs = copy.join("target").join("xtask").join("runs");
    fs::create_dir_all(&runs)?;
    let passes = runner(dir, "passes", PASSES)?;
    let mut planted = Vec::new();
    for (name, link, extra) in folders {
        let folder = runs.join(name);
        fs::create_dir(&folder)?;
        fs::hard_link(&passes, folder.join(link))?;
        for file in *extra {
            fs::write(folder.join(file), "mine")?;
        }
        planted.push(fs::canonicalize(folder)?);
    }
    Ok((copy, passes, planted))
}

/// Dates each of `folders` a day and more back.
fn age(folders: &[&PathBuf]) -> bool {
    Command::new("touch")
        .args(["-t", "202001010000"])
        .args(folders)
        .status()
        .is_ok_and(|status| status.success())
}

// Planted in a copy of its own: a run of another test in the checkout would sweep them first.
#[test]
fn the_wrapper_sweeps_run_folders_a_day_old_and_leaves_newer_ones() {
    let dir = Scratch::new("bz-cargo-config-").unwrap();
    let (copy, passes, planted) = planted_runs(
        dir.path(),
        &[
            ("bazhen-xtask.old", "bazhen-xtask", &[]),
            ("bazhen-xtask.new", "bazhen-xtask", &[]),
        ],
    )
    .unwrap();
    let [old, new] = planted.as_slice() else {
        panic!("{planted:?}")
    };
    let empty = copy
        .join("target")
        .join("xtask")
        .join("runs")
        .join("bazhen-xtask.empty");
    fs::create_dir(&empty).unwrap();
    let aged = age(&[old, &empty]);
    let (code, said, _) =
        under_fake_cargo_in(dir.path(), &copy, &[passes.to_str().unwrap()]).unwrap();
    assert_eq!(
        (aged, code, old.exists(), empty.exists(), new.exists()),
        (true, Some(0), false, false, true),
        "{said}"
    );
}

// A run's folder holds only the link it is named for. One of this rail's holding more than that,
// or another file, isn't the sweep's to remove: it is left whole, and no run should refuse until
// someone does. Another rail's folder, or one named for no rail, isn't this rail's to sweep.
#[test]
fn the_wrapper_leaves_a_day_old_folder_holding_more_than_its_link_whole_with_a_warning_and_runs() {
    let dir = Scratch::new("bz-cargo-config-").unwrap();
    let (copy, passes, planted) = planted_runs(
        dir.path(),
        &[
            ("bazhen-xtask.notes", "bazhen-xtask", &["notes.txt"]),
            ("bazhen-xtask.dotfile", "bazhen-xtask", &[".notes"]),
            ("bazhen-xtask.other", "other", &[]),
            ("bench-engine.abc", "bench-engine", &[]),
            ("other.named", "bazhen-xtask", &[]),
            ("bazhen-xtask", "bazhen-xtask", &[]),
        ],
    )
    .unwrap();
    let aged = age(&planted.iter().collect::<Vec<_>>());
    let (code, said, _) =
        under_fake_cargo_in(dir.path(), &copy, &[passes.to_str().unwrap()]).unwrap();
    let warned: Vec<bool> = planted
        .iter()
        .map(|folder| said.contains(&format!("left {}, a day old", folder.display())))
        .collect();
    let whole = [
        planted[0].join("notes.txt"),
        planted[0].join("bazhen-xtask"),
        planted[1].join(".notes"),
        planted[1].join("bazhen-xtask"),
        planted[2].join("other"),
        planted[3].join("bench-engine"),
        planted[4].join("bazhen-xtask"),
        planted[5].join("bazhen-xtask"),
    ]
    .map(|file| file.exists());
    assert_eq!(
        (aged, code, warned, whole),
        (
            true,
            Some(0),
            vec![true, true, true, false, false, false],
            [true; 8]
        ),
        "{said}"
    );
}

#[test]
fn the_wrapper_refuses_a_runs_folder_that_is_a_symlink_before_cargo_starts() {
    let dir = Scratch::new("bz-cargo-config-").unwrap();
    let copy = workspace(dir.path()).unwrap();
    let xtask = copy.join("target").join("xtask");
    fs::create_dir_all(xtask.join("elsewhere")).unwrap();
    symlink("elsewhere", xtask.join("runs")).unwrap();
    let path = fake_cargo(dir.path(), &[]).unwrap();
    let run = start(
        &wrapped_in(&copy, &["help"]).unwrap(),
        &root().unwrap(),
        &[("PATH", &path)],
    )
    .unwrap();
    let said = stderr(&run);
    assert_eq!(
        (
            run.status.code(),
            said.contains("is no folder of its own"),
            dir.path().join("fake-cargo").join("builds").exists()
        ),
        (Some(1), true, false),
        "{said}"
    );
}

// The program removes the link it was started through, and its folder, so runs pin no old builds;
// a run refused after it made its folder removes that.
#[test]
fn the_wrapper_leaves_no_run_folder_once_xtask_starts_or_it_refuses() {
    let dir = Scratch::seeded("bz-cargo-config-").unwrap();
    let copy = workspace(dir.path()).unwrap();
    let root = root().unwrap();
    let started = start(&wrapped_in(&copy, &["help"]).unwrap(), &root, &[]).unwrap();
    let gone = dir.path().join("gone");
    let path = fake_cargo(dir.path(), &[gone.to_str().unwrap()]).unwrap();
    let refused = start(
        &wrapped_in(&copy, &["help"]).unwrap(),
        &root,
        &[("PATH", &path)],
    )
    .unwrap();
    let runs = copy.join("target").join("xtask").join("runs");
    let left: Vec<_> = fs::read_dir(&runs)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(
        (started.status.code(), refused.status.code(), left),
        (Some(0), Some(1), vec![]),
        "{}",
        stderr(&started)
    );
}

// B's clean, outside A's lock, removes what A built just before A links it, so A's link fails; then B builds it again
// before A looks whether it is there. A failed link with the file there is no proof the filesystem
// refuses hard links, so A builds again rather than refusing.
#[test]
fn a_run_whose_link_fails_to_another_runs_clean_builds_again_though_the_file_is_back() {
    let dir = Scratch::seeded("bz-cargo-config-").unwrap();
    let copy = workspace(dir.path()).unwrap();
    let marks = dir.path().join("marks");
    fs::create_dir(&marks).unwrap();
    let a_holds = [Hold::BeforeFirst("-P"), Hold::AfterFailed("-P")];
    let a_path = holding(dir.path(), "ln", "a", &a_holds, &marks).unwrap();
    let b_path = holding(dir.path(), "cargo", "b", &[Hold::After("clean")], &marks).unwrap();
    let mut a = spawn_in(&copy, &a_path).unwrap();
    await_mark(&marks.join("a-held-0"), &mut a).unwrap();
    outside_the_lock(&copy).unwrap();
    let mut b = spawn_in(&copy, &b_path).unwrap();
    await_mark(&marks.join("b-held-0"), &mut b).unwrap();
    fs::write(marks.join("a-go-0"), "").unwrap();
    let failed = await_mark(&marks.join("a-held-1"), &mut a).map_err(|e| e.to_string());
    fs::write(marks.join("b-go-0"), "").unwrap();
    let b = b.wait_with_output().unwrap();
    fs::write(marks.join("a-go-1"), "").unwrap();
    let a = a.wait_with_output().unwrap();
    assert_eq!(
        (failed, b.status.code(), a.status.code()),
        (Ok(()), Some(0), Some(0)),
        "{}{}",
        stderr(&a),
        stderr(&b)
    );
}

// Run A has linked what it built when B's clean, outside A's lock, removes cargo's path: A starts the file its link
// holds. A `ln` that holds after the run's own link (`ln -P`, not the cargo home's `ln -sfn`)
// widens the gap.
#[test]
fn a_run_whose_build_another_run_cleans_after_it_links_it_still_runs_xtask() {
    let dir = Scratch::seeded("bz-cargo-config-").unwrap();
    let copy = workspace(dir.path()).unwrap();
    let marks = dir.path().join("marks");
    fs::create_dir(&marks).unwrap();
    let a_path = holding(dir.path(), "ln", "a", &[Hold::After("-P")], &marks).unwrap();
    let b_path = holding(dir.path(), "cargo", "b", &[Hold::After("clean")], &marks).unwrap();
    let mut a = spawn_in(&copy, &a_path).unwrap();
    let linked = await_mark(&marks.join("a-held-0"), &mut a).map_err(|e| e.to_string());
    outside_the_lock(&copy).unwrap();
    let mut b = spawn_in(&copy, &b_path).unwrap();
    await_mark(&marks.join("b-held-0"), &mut b).unwrap();
    fs::write(marks.join("a-go-0"), "").unwrap();
    let a = a.wait_with_output().unwrap();
    fs::write(marks.join("b-go-0"), "").unwrap();
    let b = b.wait_with_output().unwrap();
    assert_eq!(
        (linked, a.status.code(), b.status.code()),
        (Ok(()), Some(0), Some(0)),
        "{}{}",
        stderr(&a),
        stderr(&b)
    );
}

// B starts while A is between its build and its link, where a clean queued at cargo's lock landed
// before the wrapper had a lock of its own. B cleans only once A has linked, so A builds once, and
// both link what they built. A source changes while A builds, so B can't build on A's build.
#[test]
fn a_run_started_while_another_builds_cleans_only_once_that_one_has_linked() {
    let dir = Scratch::seeded("bz-cargo-config-").unwrap();
    let copy = workspace(dir.path()).unwrap();
    let marks = dir.path().join("marks");
    fs::create_dir(&marks).unwrap();
    let a_path = holding(dir.path(), "cargo", "a", &[Hold::After("build")], &marks).unwrap();
    let b_path = holding(dir.path(), "cargo", "b", &[], &marks).unwrap();
    let mut a = spawn_in(&copy, &a_path).unwrap();
    await_mark(&marks.join("a-held-0"), &mut a).unwrap();
    append(
        &copy.join("crates/bazhen-rails/src/lib.rs"),
        "\n// changed\n",
    )
    .unwrap();
    let b = spawn_in(&copy, &b_path).unwrap();
    thread::sleep(Duration::from_secs(2));
    let during = calls(&marks, "b");
    fs::write(marks.join("a-go-0"), "").unwrap();
    let a = a.wait_with_output().unwrap();
    let b = b.wait_with_output().unwrap();
    let built = vec!["clean".to_owned(), "build".to_owned()];
    assert_eq!(
        (
            during,
            a.status.code(),
            b.status.code(),
            calls(&marks, "a"),
            calls(&marks, "b")
        ),
        (vec![], Some(0), Some(0), built.clone(), built),
        "{}{}",
        stderr(&a),
        stderr(&b)
    );
}

/// A process of the test's own that runs until its stdin closes, which ends it with no signal.
fn live_process() -> Result<Child> {
    Ok(Command::new("cat")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()?)
}

/// Ends `holder` by closing its stdin.
fn end(mut holder: Child) -> Result<()> {
    drop(holder.stdin.take());
    holder.wait()?;
    Ok(())
}

/// The pid of a process that has ended and been reaped.
fn gone_pid() -> Result<u32> {
    let mut ended = Command::new("true").spawn()?;
    ended.wait()?;
    Ok(ended.id())
}

/// The wrapper in `copy` on `help`, with `path` as its PATH and a wait of `wait` seconds for the
/// lock.
fn spawn_waiting(copy: &Path, path: &OsString, wait: &str) -> Result<Child> {
    let wait = OsString::from(wait);
    Ok(command(
        &wrapped_in(copy, &["help"])?,
        &root()?,
        &[("PATH", path), ("BAZHEN_XTASK_LOCK_WAIT", &wait)],
    )?
    .stdout(Stdio::null())
    .stderr(Stdio::piped())
    .spawn()?)
}

// The run holding the lock is alive, so another runs no cargo until it lets go, and then cleans
// and builds.
#[test]
fn a_run_waits_for_a_live_holder_of_the_lock_to_let_go_before_it_cleans() {
    let dir = Scratch::new("bz-cargo-config-").unwrap();
    let copy = workspace(dir.path()).unwrap();
    let marks = dir.path().join("marks");
    fs::create_dir(&marks).unwrap();
    let path = logging(dir.path(), "w", &marks).unwrap();
    fs::create_dir_all(lock_in(&copy).parent().unwrap()).unwrap();
    let holder = live_process().unwrap();
    symlink(holder.id().to_string(), lock_in(&copy)).unwrap();
    let mut run = spawn_waiting(&copy, &path, "600").unwrap();
    // A second look at the holder: the run found it alive and waited on, rather than go on.
    await_asked(&marks, "w", 2, &mut run).unwrap();
    let waiting = (run.try_wait().unwrap(), calls(&marks, "w"));
    fs::remove_file(lock_in(&copy)).unwrap();
    let run = run.wait_with_output().unwrap();
    end(holder).unwrap();
    assert_eq!(
        (waiting, run.status.code(), calls(&marks, "w")),
        (
            (None, vec![]),
            Some(0),
            vec!["clean".to_owned(), "build".to_owned()]
        ),
        "{}",
        stderr(&run)
    );
}

// A run reads what the rail is built from while it still waits for the lock, so a run that reuses
// holds the lock only to build, link and compare. `rustc -vV` is the read's last step.
#[test]
fn a_run_reads_the_rail_s_inputs_while_a_live_holder_still_has_the_lock() {
    let dir = Scratch::new("bz-cargo-config-").unwrap();
    let copy = workspace(dir.path()).unwrap();
    let marks = dir.path().join("marks");
    fs::create_dir(&marks).unwrap();
    let logged = logging(dir.path(), "w", &marks).unwrap();
    let folder = dir.path().join("rustc-fake");
    fs::create_dir(&folder).unwrap();
    let read = marks.join("w-read");
    runner(
        &folder,
        "rustc",
        &format!(
            ": >> {}\nPATH=${{PATH#*:}} exec rustc \"$@\"",
            quoted(&read).unwrap()
        ),
    )
    .unwrap();
    let mut path = folder.into_os_string();
    path.push(":");
    path.push(&logged);
    fs::create_dir_all(lock_in(&copy).parent().unwrap()).unwrap();
    let holder = live_process().unwrap();
    let pid = holder.id().to_string();
    symlink(&pid, lock_in(&copy)).unwrap();
    let mut run = spawn_waiting(&copy, &path, "600").unwrap();
    // A second look at the holder: the run is waiting on the lock.
    await_asked(&marks, "w", 2, &mut run).unwrap();
    let during = (
        read.exists(),
        run.try_wait().unwrap(),
        fs::read_link(lock_in(&copy)).ok(),
        calls(&marks, "w"),
    );
    fs::remove_file(lock_in(&copy)).unwrap();
    let run = run.wait_with_output().unwrap();
    end(holder).unwrap();
    assert_eq!(
        (during, run.status.code(), calls(&marks, "w")),
        (
            (true, None, Some(PathBuf::from(pid)), vec![]),
            Some(0),
            vec!["clean".to_owned(), "build".to_owned()]
        ),
        "{}",
        stderr(&run)
    );
}

// A holder that never lets go is named, and the run runs no cargo.
#[test]
fn a_run_refuses_once_it_has_waited_its_time_naming_the_live_holder() {
    let dir = Scratch::new("bz-cargo-config-").unwrap();
    let copy = workspace(dir.path()).unwrap();
    let marks = dir.path().join("marks");
    fs::create_dir(&marks).unwrap();
    let path = holding(dir.path(), "cargo", "w", &[], &marks).unwrap();
    fs::create_dir_all(lock_in(&copy).parent().unwrap()).unwrap();
    let holder = live_process().unwrap();
    let pid = holder.id().to_string();
    symlink(&pid, lock_in(&copy)).unwrap();
    let run = spawn_waiting(&copy, &path, "1")
        .unwrap()
        .wait_with_output()
        .unwrap();
    let left = fs::read_link(lock_in(&copy)).ok();
    end(holder).unwrap();
    let said = stderr(&run);
    assert_eq!(
        (
            run.status.code(),
            said.contains(&format!("waited 1 s for pid {pid} ")),
            calls(&marks, "w"),
            left
        ),
        (Some(1), true, vec![], Some(PathBuf::from(&pid))),
        "{said}"
    );
}

// The run that held the lock ended without letting go, as one SIGKILL ends does: its pid is gone,
// so the next run takes the lock over, builds, and lets go of it.
#[test]
fn a_run_takes_over_the_lock_of_a_pid_that_is_gone() {
    let dir = Scratch::new("bz-cargo-config-").unwrap();
    let copy = workspace(dir.path()).unwrap();
    let marks = dir.path().join("marks");
    fs::create_dir(&marks).unwrap();
    let path = logging(dir.path(), "w", &marks).unwrap();
    fs::create_dir_all(lock_in(&copy).parent().unwrap()).unwrap();
    symlink(gone_pid().unwrap().to_string(), lock_in(&copy)).unwrap();
    let run = spawn_waiting(&copy, &path, "1")
        .unwrap()
        .wait_with_output()
        .unwrap();
    assert_eq!(
        (
            run.status.code(),
            calls(&marks, "w"),
            lock_in(&copy).symlink_metadata().is_ok()
        ),
        (Some(0), vec!["clean".to_owned(), "build".to_owned()], false),
        "{}",
        stderr(&run)
    );
}

// A live run is taking over a gone pid's lock: another that finds the pid gone leaves the lock to
// it, so no two runs remove a lock in turn and the second remove the lock a third run made.
#[test]
fn a_run_leaves_a_gone_pid_s_lock_to_the_run_taking_it_over() {
    let dir = Scratch::new("bz-cargo-config-").unwrap();
    let copy = workspace(dir.path()).unwrap();
    let marks = dir.path().join("marks");
    fs::create_dir(&marks).unwrap();
    let path = holding(dir.path(), "cargo", "w", &[], &marks).unwrap();
    let lock = lock_in(&copy);
    fs::create_dir_all(lock.parent().unwrap()).unwrap();
    let gone = gone_pid().unwrap().to_string();
    symlink(&gone, &lock).unwrap();
    let taker = live_process().unwrap();
    let taking = lock.with_file_name("lock.taking");
    symlink(taker.id().to_string(), &taking).unwrap();
    let run = spawn_waiting(&copy, &path, "1")
        .unwrap()
        .wait_with_output()
        .unwrap();
    let left = (fs::read_link(&lock).ok(), fs::read_link(&taking).is_ok());
    end(taker).unwrap();
    assert_eq!(
        (run.status.code(), calls(&marks, "w"), left),
        (Some(1), vec![], (Some(PathBuf::from(&gone)), true)),
        "{}",
        stderr(&run)
    );
}

// A lock naming the run's own pid was made by a run that is gone, whose pid the run now has: the
// run takes it over rather than wait on itself.
#[test]
fn a_run_takes_over_a_lock_naming_its_own_pid() {
    let dir = Scratch::new("bz-cargo-config-").unwrap();
    let copy = workspace(dir.path()).unwrap();
    let marks = dir.path().join("marks");
    fs::create_dir(&marks).unwrap();
    let path = logging(dir.path(), "w", &marks).unwrap();
    let lock = quoted(lock_in(&copy)).unwrap();
    // The wrapper's shell runs as the pid of the shell that execs it.
    let script = wrapped_in(&copy, &["help"]).unwrap();
    let mut argv = vec![
        OsString::from("sh"),
        OsString::from("-c"),
        OsString::from(format!(
            "mkdir -p -- \"$(dirname -- {lock})\" && ln -sn -- \"$$\" {lock} && exec \"$@\""
        )),
        OsString::from("sh"),
    ];
    argv.extend(script);
    let wait = OsString::from("1");
    let run = start(
        &argv,
        &root().unwrap(),
        &[("PATH", &path), ("BAZHEN_XTASK_LOCK_WAIT", &wait)],
    )
    .unwrap();
    assert_eq!(
        (
            run.status.code(),
            calls(&marks, "w"),
            lock_in(&copy).symlink_metadata().is_ok()
        ),
        (Some(0), vec!["clean".to_owned(), "build".to_owned()], false),
        "{}",
        stderr(&run)
    );
}

/// The wrapper in `copy` run on `help` with `path` as its PATH and a wait of 1 s for the lock, to
/// its end: its exit, stderr, and the cargo calls `marks` logged as `w`'s.
fn run_once_waiting(
    copy: &Path,
    path: &OsString,
    marks: &Path,
) -> Result<(Option<i32>, String, Vec<String>)> {
    let run = spawn_waiting(copy, path, "1")?.wait_with_output()?;
    Ok((run.status.code(), stderr(&run), calls(marks, "w")))
}

// A folder in the lock's place, as a lock made with mkdir would be, is no run's lock: `ln -sn`
// would make its link inside it and take that for the lock.
#[test]
fn a_run_refuses_a_folder_in_the_lock_s_place_and_leaves_it_as_it_was() {
    let dir = Scratch::new("bz-cargo-config-").unwrap();
    let copy = workspace(dir.path()).unwrap();
    let marks = dir.path().join("marks");
    fs::create_dir(&marks).unwrap();
    let path = holding(dir.path(), "cargo", "w", &[], &marks).unwrap();
    fs::create_dir_all(lock_in(&copy)).unwrap();
    let (code, said, called) = run_once_waiting(&copy, &path, &marks).unwrap();
    let held = fs::read_dir(lock_in(&copy)).unwrap().count();
    assert_eq!(
        (
            code,
            said.contains("is no symlink, so no run's lock"),
            called,
            held
        ),
        (Some(1), true, vec![], 0),
        "{said}"
    );
}

// A file in the lock's place is no run's lock either, and nothing removes it but its owner.
#[test]
fn a_run_refuses_a_file_in_the_lock_s_place_rather_than_spin_on_it() {
    let dir = Scratch::new("bz-cargo-config-").unwrap();
    let copy = workspace(dir.path()).unwrap();
    let marks = dir.path().join("marks");
    fs::create_dir(&marks).unwrap();
    let path = holding(dir.path(), "cargo", "w", &[], &marks).unwrap();
    fs::create_dir_all(lock_in(&copy).parent().unwrap()).unwrap();
    fs::write(lock_in(&copy), "").unwrap();
    let (code, said, called) = run_once_waiting(&copy, &path, &marks).unwrap();
    assert_eq!(
        (
            code,
            said.contains("is no symlink, so no run's lock"),
            called,
            lock_in(&copy).is_file()
        ),
        (Some(1), true, vec![], true),
        "{said}"
    );
}

/// Makes `lock` name `pid` in one step, as no run's `ln` could see it missing.
fn hand_lock(lock: &Path, pid: u32) -> Result<()> {
    let next = lock.with_file_name("lock.next");
    symlink(pid.to_string(), &next)?;
    Ok(fs::rename(next, lock)?)
}

// The lock passes from holder to holder, as it does to the runs queued ahead of this one: each
// has the whole wait, so the run waits on past it until the lock is free.
#[test]
fn a_run_waits_its_time_for_each_holder_in_turn() {
    let dir = Scratch::new("bz-cargo-config-").unwrap();
    let copy = workspace(dir.path()).unwrap();
    let marks = dir.path().join("marks");
    fs::create_dir(&marks).unwrap();
    let path = logging(dir.path(), "w", &marks).unwrap();
    let lock = lock_in(&copy);
    fs::create_dir_all(lock.parent().unwrap()).unwrap();
    let holders: Vec<Child> = (0..4)
        .map(|_| live_process())
        .collect::<Result<_>>()
        .unwrap();
    hand_lock(&lock, holders[0].id()).unwrap();
    let mut run = spawn_waiting(&copy, &path, "3").unwrap();
    for holder in &holders[1..] {
        thread::sleep(Duration::from_millis(1500));
        hand_lock(&lock, holder.id()).unwrap();
    }
    // 5.5 s in: past a single wait of 3 s, and within 3 s of the last holder taking the lock.
    thread::sleep(Duration::from_secs(1));
    let waiting = run.try_wait().unwrap();
    fs::remove_file(&lock).unwrap();
    let run = run.wait_with_output().unwrap();
    for holder in holders {
        end(holder).unwrap();
    }
    assert_eq!(
        (waiting, run.status.code(), calls(&marks, "w")),
        (None, Some(0), vec!["clean".to_owned(), "build".to_owned()]),
        "{}",
        stderr(&run)
    );
}

// A run refused after it took the lock, here at a build that fails, lets go of it as it ends.
#[test]
fn a_run_refused_after_it_took_the_lock_lets_go_of_it() {
    let dir = Scratch::new("bz-cargo-config-").unwrap();
    let copy = workspace(dir.path()).unwrap();
    let folder = dir.path().join("failing-cargo");
    fs::create_dir(&folder).unwrap();
    runner(&folder, "cargo", "[ \"$1\" = clean ] && exit 0\nexit 1").unwrap();
    let run = start(
        &wrapped_in(&copy, &["help"]).unwrap(),
        &root().unwrap(),
        &[("PATH", &first_on_path(&folder))],
    )
    .unwrap();
    let said = stderr(&run);
    assert_eq!(
        (
            run.status.code(),
            said.contains("cargo couldn't build"),
            lock_in(&copy).symlink_metadata().is_ok()
        ),
        (Some(1), true, false),
        "{said}"
    );
}

/// The text of xtask's clean counts, started and ended, as the test writes them.
type Counts<'a> = (&'a str, &'a str);

/// A copy of the workspace that runs of the wrapper take in turn, each beginning as in a fresh
/// copy: no clean counted and no cleaned build recorded.
struct Counting {
    dir: Scratch,
    copy: PathBuf,
    marks: PathBuf,
}

impl Counting {
    fn new() -> Result<Self> {
        let dir = Scratch::new("bz-cargo-config-")?;
        let copy = workspace(dir.path())?;
        let marks = dir.path().join("marks");
        fs::create_dir(&marks)?;
        Ok(Self { dir, copy, marks })
    }

    /// The cargo calls of a run that waits on a live holder of the lock, with xtask's clean counts
    /// holding `before` as it begins and `during` while it waits.
    fn calls(
        &self,
        name: &str,
        before: Counts<'_>,
        during: Counts<'_>,
    ) -> Result<(Option<i32>, Vec<String>)> {
        let path = logging(self.dir.path(), name, &self.marks)?;
        let lock = lock_in(&self.copy);
        let build = lock.parent().ok_or("no build folder")?;
        fs::create_dir_all(build)?;
        // What a run before this one left: its counts, and the copy and inputs of its build, which
        // a run whose inputs are the same would build on instead of cleaning.
        for entry in fs::read_dir(build)? {
            let entry = entry?;
            let file = entry.file_name();
            let file = file.to_string_lossy();
            if file.starts_with("cleans-bazhen-xtask") || file.starts_with("trusted-bazhen-xtask") {
                fs::remove_file(entry.path())?;
            }
        }
        let count = |(started, ended): Counts<'_>| -> Result<()> {
            fs::write(
                build.join("cleans-bazhen-xtask.started"),
                format!("{started}\n"),
            )?;
            fs::write(
                build.join("cleans-bazhen-xtask.ended"),
                format!("{ended}\n"),
            )?;
            Ok(())
        };
        count(before)?;
        let holder = live_process()?;
        hand_lock(&lock, holder.id())?;
        let mut run = spawn_waiting(&self.copy, &path, "600")?;
        // Its first look at the holder comes after it read the counts it began with.
        await_asked(&self.marks, name, 1, &mut run)?;
        count(during)?;
        fs::remove_file(&lock)?;
        let run = run.wait_with_output()?;
        end(holder)?;
        Ok((run.status.code(), calls(&self.marks, name)))
    }
}

/// A run that ended and asked cargo for `calls`, first arguments in order.
fn ran(calls: &[&str]) -> (Option<i32>, Vec<String>) {
    (Some(0), calls.iter().map(|c| (*c).to_owned()).collect())
}

// A run ahead of this one cleaned while it waited, after it began: it builds on that clean rather
// than make its own, so runs queued together share one. A clean that started before it began, or
// that never ended, is no clean for it.
#[test]
fn a_run_builds_on_a_clean_that_started_after_it_began_and_ended() {
    let copy = Counting::new().unwrap();
    assert_eq!(
        [
            copy.calls("a", ("0", "0"), ("1", "1")).unwrap(),
            copy.calls("b", ("1", "0"), ("1", "1")).unwrap(),
            copy.calls("c", ("0", "0"), ("1", "0")).unwrap(),
            copy.calls("d", ("0", "0"), ("0", "0")).unwrap(),
        ],
        [
            ran(&["build"]),
            ran(&["clean", "build"]),
            ran(&["clean", "build"]),
            ran(&["clean", "build"]),
        ]
    );
}

// Counts no run under the lock would write, planted or torn, are no clean: more cleans ended than
// started, a count past 9 digits or with a leading 0, in either file, as the run begins or while it
// waits, or no count at all. Each makes the run clean.
#[test]
fn a_run_cleans_when_the_counts_make_no_sense() {
    let cases = [
        (("0", "0"), ("1", "5")),
        (("0", "0"), ("100000000000000000000", "2")),
        (("0", "0"), ("2", "100000000000000000000")),
        (
            ("100000000000000000000", "0"),
            ("100000000000000000000", "100000000000000000000"),
        ),
        (("0", "0"), ("2", "01")),
        (("0", "0"), ("x", "1")),
        (("0", "0"), ("2", "1x")),
        (("x", "0"), ("2", "1")),
    ];
    let copy = Counting::new().unwrap();
    let runs: Vec<_> = cases
        .iter()
        .enumerate()
        .map(|(i, (before, during))| copy.calls(&format!("n{i}"), *before, *during).unwrap())
        .collect();
    assert_eq!(runs, vec![ran(&["clean", "build"]); cases.len()]);
}

/// The clean counts a run of the wrapper in `copy` left: started's and ended's, as read.
fn counts_in(copy: &Path) -> (Option<String>, Option<String>) {
    let build = copy.join("target").join("xtask");
    let read = |name: &str| fs::read_to_string(build.join(name)).ok();
    (
        read("cleans-bazhen-xtask.started"),
        read("cleans-bazhen-xtask.ended"),
    )
}

// A clean is counted as started before cargo cleans, and as ended only once it has, so a clean
// that fails counts as started and never as ended.
#[test]
fn a_run_counts_its_clean_as_started_before_it_and_ended_only_once_it_succeeds() {
    let dir = Scratch::new("bz-cargo-config-").unwrap();
    let cleaned_dir = dir.path().join("cleaned");
    fs::create_dir(&cleaned_dir).unwrap();
    let cleaned = workspace(&cleaned_dir).unwrap();
    let marks = dir.path().join("marks");
    fs::create_dir(&marks).unwrap();
    let path = logging(dir.path(), "w", &marks).unwrap();
    let passed = start(
        &wrapped_in(&cleaned, &["help"]).unwrap(),
        &root().unwrap(),
        &[("PATH", &path)],
    )
    .unwrap();
    let failing_dir = dir.path().join("failing");
    fs::create_dir(&failing_dir).unwrap();
    let failing = workspace(&failing_dir).unwrap();
    let folder = dir.path().join("failing-cargo");
    fs::create_dir(&folder).unwrap();
    runner(&folder, "cargo", "[ \"$1\" = clean ] && exit 1\nexit 0").unwrap();
    let refused = start(
        &wrapped_in(&failing, &["help"]).unwrap(),
        &root().unwrap(),
        &[("PATH", &first_on_path(&folder))],
    )
    .unwrap();
    assert_eq!(
        (
            passed.status.code(),
            counts_in(&cleaned),
            refused.status.code(),
            counts_in(&failing)
        ),
        (
            Some(0),
            (Some("1\n".to_owned()), Some("1\n".to_owned())),
            Some(1),
            (Some("1\n".to_owned()), None)
        ),
        "{}{}",
        stderr(&passed),
        stderr(&refused)
    );
}

fn append(path: &Path, text: &str) -> Result<()> {
    fs::OpenOptions::new()
        .append(true)
        .open(path)?
        .write_all(text.as_bytes())?;
    Ok(())
}

/// The record a cleaned build of xtask in `copy` leaves: the inputs it was built from, and the
/// run's copy of what it built.
fn trusted_in(copy: &Path) -> (PathBuf, PathBuf) {
    let build = copy.join("target").join("xtask");
    (
        build.join("trusted-bazhen-xtask.inputs"),
        build.join("trusted-bazhen-xtask"),
    )
}

/// A run of the wrapper in `copy` on `help`, under a `cargo` logging as `name`: its exit, and the
/// first arguments of its cargo calls.
fn run_logged(dir: &Path, copy: &Path, name: &str) -> Result<(Option<i32>, Vec<String>)> {
    let marks = dir.join("marks");
    fs::create_dir_all(&marks)?;
    let path = holding(dir, "cargo", name, &[], &marks)?;
    let run = start(&wrapped_in(copy, &["help"])?, &root()?, &[("PATH", &path)])?;
    Ok((run.status.code(), calls(&marks, name)))
}

// A run whose inputs are those of the last run that cleaned and built builds on that build, so
// cargo has nothing to do and nothing is removed. A change to any input since makes it clean: a
// member's source, the script, the checkout's cargo config, or the toolchain cargo names.
#[test]
fn a_run_cleans_only_when_an_input_has_changed_since_the_last_cleaned_build() {
    let dir = Scratch::seeded("bz-cargo-config-").unwrap();
    let copy = workspace(dir.path()).unwrap();
    let run = |name: &str| run_logged(dir.path(), &copy, name).unwrap();
    let mut runs = vec![run("first"), run("same")];
    append(
        &copy.join("crates/bazhen-rails/src/lib.rs"),
        "\n// changed\n",
    )
    .unwrap();
    runs.extend([run("source"), run("same-again")]);
    append(&copy.join("scripts/xtask.sh"), "\n# changed\n").unwrap();
    runs.push(run("script"));
    append(&copy.join(".cargo/config.toml"), "\n# changed\n").unwrap();
    runs.push(run("config"));
    let marks = dir.path().join("marks");
    let calls_file = quoted(marks.join("toolchain-calls")).unwrap();
    let folder = dir.path().join("toolchain-cargo");
    fs::create_dir(&folder).unwrap();
    let body = format!(
        "PATH=${{PATH#*:}}\n[ \"$1\" = -V ] && {{ cargo -V; echo another; exit; }}\n\
         printf '%s\\n' \"$1\" >> {calls_file}\nexec cargo \"$@\""
    );
    runner(&folder, "cargo", &body).unwrap();
    let other = start(
        &wrapped_in(&copy, &["help"]).unwrap(),
        &root().unwrap(),
        &[("PATH", &first_on_path(&folder))],
    )
    .unwrap();
    runs.push((other.status.code(), calls(&marks, "toolchain")));
    let (cleaned, built) = (ran(&["clean", "build"]), ran(&["build"]));
    assert_eq!(
        runs,
        vec![
            cleaned.clone(),
            built.clone(),
            cleaned.clone(),
            built,
            cleaned.clone(),
            cleaned.clone(),
            cleaned
        ]
    );
}

// What a run execs is byte for byte the copy a cleaned build of the same inputs left, or the run
// cleans: a copy that differs from what cargo built, or is missing, with the inputs unchanged,
// makes it clean and build again, as does a record of the inputs that is missing or torn.
#[test]
fn a_run_cleans_unless_what_cargo_built_is_the_copy_the_last_cleaned_build_left() {
    let dir = Scratch::seeded("bz-cargo-config-").unwrap();
    let copy = workspace(dir.path()).unwrap();
    let run = |name: &str| run_logged(dir.path(), &copy, name).unwrap();
    let (inputs, trusted) = trusted_in(&copy);
    let mut runs = vec![run("first")];
    append(&trusted, "x").unwrap();
    runs.push(run("differs"));
    fs::remove_file(&trusted).unwrap();
    runs.push(run("no-copy"));
    let text = fs::read(&inputs).unwrap();
    fs::write(&inputs, &text[..text.len() / 2]).unwrap();
    runs.push(run("torn"));
    fs::remove_file(&inputs).unwrap();
    runs.push(run("no-record"));
    let (cleaned, differs) = (ran(&["clean", "build"]), ran(&["build", "clean", "build"]));
    assert_eq!(
        runs,
        vec![
            cleaned.clone(),
            differs.clone(),
            differs,
            cleaned.clone(),
            cleaned
        ]
    );
}

// A run that cleans removes the last cleaned build's record before it cleans, so one ended before
// it records its own leaves nothing a later run could build on.
#[test]
fn a_run_refused_after_its_clean_leaves_no_record_to_build_on() {
    let dir = Scratch::new("bz-cargo-config-").unwrap();
    let copy = workspace(dir.path()).unwrap();
    let marks = dir.path().join("marks");
    fs::create_dir(&marks).unwrap();
    let path = logging(dir.path(), "first", &marks).unwrap();
    let run = start(
        &wrapped_in(&copy, &["help"]).unwrap(),
        &root().unwrap(),
        &[("PATH", &path)],
    )
    .unwrap();
    let first = (run.status.code(), calls(&marks, "first"));
    let (inputs, trusted) = trusted_in(&copy);
    let recorded = (inputs.exists(), trusted.exists());
    append(
        &copy.join("crates/bazhen-rails/src/lib.rs"),
        "\n// changed\n",
    )
    .unwrap();
    let folder = dir.path().join("failing-cargo");
    fs::create_dir(&folder).unwrap();
    runner(&folder, "cargo", "[ \"$1\" = build ] && exit 1\nexit 0").unwrap();
    let refused = start(
        &wrapped_in(&copy, &["help"]).unwrap(),
        &root().unwrap(),
        &[("PATH", &first_on_path(&folder))],
    )
    .unwrap();
    assert_eq!(
        (
            first,
            recorded,
            refused.status.code(),
            inputs.exists(),
            trusted.exists()
        ),
        (
            ran(&["clean", "build"]),
            (true, true),
            Some(1),
            false,
            false
        ),
        "{}",
        stderr(&refused)
    );
}

// B begins before A cleans, so the counts would let B build on A's clean. Something writes an
// exe in cargo's path after A has linked, so what B's cargo builds is not the copy A left: B
// cleans and builds again, rather than run what it has just found differs.
#[test]
fn a_run_cleans_after_a_build_that_differs_from_the_copy_though_a_run_ahead_of_it_cleaned() {
    let dir = Scratch::seeded("bz-cargo-config-").unwrap();
    let copy = workspace(dir.path()).unwrap();
    let first = run_logged(dir.path(), &copy, "first").unwrap();
    let marks = dir.path().join("marks");
    let a_path = holding(
        dir.path(),
        "cargo",
        "a",
        &[Hold::BeforeFirst("build")],
        &marks,
    )
    .unwrap();
    let folder = dir.path().join("b-cargo");
    fs::create_dir(&folder).unwrap();
    let (calls_file, forged) = (
        quoted(marks.join("b-calls")).unwrap(),
        quoted(marks.join("b-forged")).unwrap(),
    );
    let body = format!(
        "PATH=${{PATH#*:}}\n[ \"$1\" = -V ] && exec cargo \"$@\"\n\
         printf '%s\\n' \"$1\" >> {calls_file}\ncargo \"$@\" || exit\n\
         [ \"$1\" = build ] && [ ! -e {forged} ] || exit 0\n: > {forged}\n\
         exe=$CARGO_TARGET_DIR/debug/bazhen-xtask\n\
         {{ cat \"$exe\"; echo x; }} > \"$exe.forged\" && chmod +x \"$exe.forged\" && \
         mv \"$exe.forged\" \"$exe\""
    );
    runner(&folder, "cargo", &body).unwrap();
    let mut a = spawn_in(&copy, &a_path).unwrap();
    await_mark(&marks.join("a-held-0"), &mut a).unwrap();
    append(&trusted_in(&copy).1, "x").unwrap();
    let b = spawn_in(&copy, &first_on_path(&folder)).unwrap();
    thread::sleep(Duration::from_secs(2));
    let during = calls(&marks, "b");
    fs::write(marks.join("a-go-0"), "").unwrap();
    let a = a.wait_with_output().unwrap();
    let b = b.wait_with_output().unwrap();
    let differs = ran(&["build", "clean", "build"]).1;
    assert_eq!(
        (
            first,
            during,
            a.status.code(),
            b.status.code(),
            calls(&marks, "a"),
            calls(&marks, "b")
        ),
        (
            ran(&["clean", "build"]),
            vec![],
            Some(0),
            Some(0),
            differs.clone(),
            differs
        ),
        "{}{}",
        stderr(&a),
        stderr(&b)
    );
}

// A source edited after a run read its inputs, while it builds, and put back afterwards with its
// old time, as `cp -p` or `rsync -a` would, leaves cargo calling the build of the edit fresh. The
// run reads its inputs again once it has linked, and records nothing when they changed, so the
// next run cleans rather than build on bytes made from other sources.
#[test]
fn a_run_whose_inputs_change_while_it_builds_leaves_no_record_to_build_on() {
    let dir = Scratch::seeded("bz-cargo-config-").unwrap();
    let copy = workspace(dir.path()).unwrap();
    let marks = dir.path().join("marks");
    fs::create_dir(&marks).unwrap();
    let path = holding(
        dir.path(),
        "cargo",
        "a",
        &[Hold::BeforeFirst("build")],
        &marks,
    )
    .unwrap();
    let source = copy.join("crates/bazhen-xtask/src/main.rs");
    let (text, time) = (
        fs::read(&source).unwrap(),
        fs::metadata(&source).unwrap().modified().unwrap(),
    );
    let mut a = spawn_in(&copy, &path).unwrap();
    await_mark(&marks.join("a-held-0"), &mut a).unwrap();
    append(&source, "\nconst _EDITED: u8 = 0;\n").unwrap();
    fs::write(marks.join("a-go-0"), "").unwrap();
    let a = a.wait_with_output().unwrap();
    let (inputs, trusted) = trusted_in(&copy);
    let recorded = (inputs.exists(), trusted.exists());
    fs::write(&source, &text).unwrap();
    fs::File::options()
        .write(true)
        .open(&source)
        .unwrap()
        .set_modified(time)
        .unwrap();
    let next = run_logged(dir.path(), &copy, "next").unwrap();
    assert_eq!(
        (a.status.code(), calls(&marks, "a"), recorded, next),
        (
            Some(0),
            ran(&["clean", "build"]).1,
            (false, false),
            ran(&["clean", "build"])
        ),
        "{}",
        stderr(&a)
    );
}

// What a fuzzer writes beside a member, its target, corpus, artifacts and coverage, is no input
// of the rail's build, so a run left beside a running fuzzer still builds on the last cleaned
// build; a fuzz target's own source still is one.
#[test]
fn a_run_takes_no_fuzzer_output_for_an_input() {
    let dir = Scratch::seeded("bz-cargo-config-").unwrap();
    let copy = workspace(dir.path()).unwrap();
    let run = |name: &str| run_logged(dir.path(), &copy, name).unwrap();
    let fuzz = copy.join("crates/bazhen-xtask/fuzz");
    let mut runs = vec![run("first")];
    for output in ["target", "corpus", "artifacts", "coverage"] {
        fs::create_dir_all(fuzz.join(output).join("x")).unwrap();
        fs::write(fuzz.join(output).join("x").join("y"), "found").unwrap();
    }
    runs.push(run("outputs"));
    fs::create_dir_all(fuzz.join("fuzz_targets")).unwrap();
    fs::write(fuzz.join("fuzz_targets").join("y.rs"), "").unwrap();
    runs.push(run("source"));
    assert_eq!(
        runs,
        vec![
            ran(&["clean", "build"]),
            ran(&["build"]),
            ran(&["clean", "build"])
        ]
    );
}

/// `path` with each `..` taking off the folder before it: rustc names a file `include_str!` reads
/// as the source's folder joined to the path the source gave.
fn folded(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

/// The files `dep_info`, a dep-info file rustc wrote, names as read, wherever they are, relative
/// ones taken from `root`: each rule's prerequisites, and the targets of the rules that have none.
fn read_from(dep_info: &Path, root: &Path) -> Result<Vec<PathBuf>> {
    let text = fs::read_to_string(dep_info)?.replace("\\ ", "\0");
    let mut read = Vec::new();
    for line in text.lines().filter(|line| !line.starts_with('#')) {
        let words = match line.split_once(": ") {
            Some((_, prerequisites)) => prerequisites,
            None => line.trim_end().trim_end_matches(':'),
        };
        for word in words.split_whitespace() {
            read.push(folded(&root.join(word.replace('\0', " "))));
        }
    }
    Ok(read)
}

/// Whether `path`, under a member's `folder`, is one a fuzzer writes, which a run's inputs leave
/// out.
fn fuzzer_output(folder: &Path, path: &Path) -> bool {
    path.strip_prefix(folder.join("fuzz")).is_ok_and(|inner| {
        ["target", "corpus", "artifacts", "coverage"]
            .iter()
            .any(|output| inner.starts_with(output))
    })
}

// A run builds on the last cleaned build only while no file under its members' folders, or the few
// root files the script names, has changed. A member that read a file from anywhere else, by
// `include_str!` or `#[path]`, inside the checkout or out of it, or one a fuzzer writes in its
// folder, which the inputs leave out, would leave a change to that file unseen and its build stale.
#[test]
fn each_workspace_crate_a_rail_builds_reads_files_only_from_its_own_folder() {
    let dir = Scratch::new("bz-dep-info-").unwrap();
    let root = root().unwrap();
    let script = fs::read_to_string(wrapper().unwrap().0).unwrap();
    let rails = rails(&script).unwrap();
    let mut command = Command::new("cargo");
    command
        .args([
            "check",
            "--quiet",
            "--locked",
            "--bins",
            "--message-format=json",
        ])
        .current_dir(&root);
    for (_, package, _) in &rails {
        command.args(["--package", package]);
    }
    for (name, _) in env::vars_os() {
        if added_for_a_test(&name) {
            command.env_remove(name);
        }
    }
    let out = command
        .env("CARGO_TARGET_DIR", dir.path())
        .output()
        .unwrap();
    let mut checked = BTreeSet::new();
    let mut elsewhere = Vec::new();
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let message: Value = serde_json::from_str(line).unwrap();
        let folder = message
            .get("package_id")
            .and_then(Value::as_str)
            .and_then(|id| id.strip_prefix("path+file://"))
            .and_then(|id| id.split('#').next());
        let Some(folder) = folder.map(PathBuf::from) else {
            continue;
        };
        let rmetas = message.get("filenames").and_then(Value::as_array);
        for rmeta in rmetas.into_iter().flatten().filter_map(Value::as_str) {
            let rmeta = Path::new(rmeta);
            let stem = rmeta.file_stem().unwrap().to_string_lossy();
            let dep_info =
                rmeta.with_file_name(format!("{}.d", stem.strip_prefix("lib").unwrap_or(&stem)));
            for path in read_from(&dep_info, &root).unwrap() {
                if !path.starts_with(&folder) || fuzzer_output(&folder, &path) {
                    elsewhere.push((folder.clone(), path));
                }
            }
            checked.insert(folder.file_name().unwrap().to_string_lossy().into_owned());
        }
    }
    let unchecked: BTreeSet<_> = rails
        .iter()
        .map(|(_, package, _)| package.clone())
        .filter(|package| !checked.contains(package))
        .collect();
    assert_eq!(
        (out.status.code(), unchecked, elsewhere),
        (Some(0), BTreeSet::new(), vec![]),
        "{}",
        stderr(&out)
    );
}
