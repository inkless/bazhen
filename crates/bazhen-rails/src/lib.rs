//! What every program `scripts/xtask.sh` builds and runs shares: where the repository is, the
//! link the script started it through, and whether the host is a sandbox.

use std::collections::BTreeMap;
use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Component, Path, PathBuf};

pub mod cargo_config;
pub mod gate_env;
pub mod stops;

/// A program's environment, by name.
pub type Env = BTreeMap<OsString, OsString>;

/// The variable `scripts/xtask.sh` names the repository's root in, taken from where the script is.
pub const ROOT_VAR: &str = "BAZHEN_RAIL_ROOT";

/// The repository root: two levels above the crate's directory, which `cargo run` names in
/// `CARGO_MANIFEST_DIR` when the program runs through cargo, so a [`ROOT_VAR`] the caller left set
/// can't move it; or else the full path `scripts/xtask.sh` names in [`ROOT_VAR`], having removed
/// `CARGO_MANIFEST_DIR`. Read when the program runs, not when it was built: cargo reuses a binary
/// that another checkout built in a shared target directory, and a copy cargo-mutants made builds
/// its own.
#[must_use]
pub fn root_of(env: &Env) -> Option<PathBuf> {
    if let Some(manifest) = env.get(OsStr::new("CARGO_MANIFEST_DIR")) {
        return Path::new(manifest)
            .ancestors()
            .nth(2)
            .map(Path::to_path_buf);
    }
    Some(PathBuf::from(env.get(OsStr::new(ROOT_VAR))?)).filter(|root| root.is_absolute())
}

/// The variable `scripts/xtask.sh` names the run's own hard link to the program in.
pub const LINK_VAR: &str = "BAZHEN_RAIL_LINK";

/// Removes the link named in [`LINK_VAR`], and the run's folder that holds it, so the files the
/// runs hold don't pile up: only a file in a folder of `<root>/target/xtask/runs`, none of them a
/// symlink, that is the very file this process runs. Anything else it leaves, for the script's
/// sweep. Whether it removed both.
pub fn remove_own_link(env: &Env, root: &Path) -> bool {
    own_link(env, root).is_some_and(|(folder, link)| {
        fs::remove_file(link).is_ok() && fs::remove_dir(folder).is_ok()
    })
}

fn own_link(env: &Env, root: &Path) -> Option<(PathBuf, PathBuf)> {
    let runs = root.join("target").join("xtask").join("runs");
    let named = Path::new(env.get(OsStr::new(LINK_VAR))?);
    let mut below = named.strip_prefix(&runs).ok()?.components();
    let (Some(Component::Normal(folder)), Some(Component::Normal(name)), None) =
        (below.next(), below.next(), below.next())
    else {
        return None;
    };
    let folder = runs.join(folder);
    let link = folder.join(name);
    let is_dir = |path: &Path| fs::symlink_metadata(path).is_ok_and(|m| m.is_dir());
    let held = fs::symlink_metadata(&link).ok()?;
    let running = fs::metadata(env::current_exe().ok()?).ok()?;
    let same = (held.dev(), held.ino()) == (running.dev(), running.ino());
    (is_dir(&runs) && is_dir(&folder) && same).then_some((folder, link))
}

/// The test gate's build options but its `--workspace`, which `cargo xtask gate test` passes
/// nextest after it, and falsify passes when it lists and runs tests, so the tests falsify lists
/// are the ones the gate runs. Each wrapper and compiler a config could set is overridden.
pub const TEST_BUILD: [&str; 8] = [
    "--all-features",
    "--locked",
    "--config",
    "build.rustc-wrapper=\"\"",
    "--config",
    "build.rustc-workspace-wrapper=\"\"",
    "--config",
    "build.rustc=\"rustc\"",
];

/// capped's flag that keeps a memory kill from failing a run whose command counts its tests' kills.
/// The standards check allows it only on, and requires it on, the targets in
/// `COUNTED_KILLS_TARGETS` in standards/tests.toml.
pub const COUNTED_KILLS_FLAG: &str = "--memory-kills-counted";

/// capped's flag that gives a run a scope of its own even inside a capped scope, which falsify
/// passes each of its test runs.
pub const OWN_SCOPE_FLAG: &str = "--own-scope";

/// capped's flag, alone, by which it hands over the binary it runs: it closes its stdout once it
/// runs, so the caller can copy `/proc/<pid>/exe`, and it ends once its stdin closes.
pub const EMIT_SELF_FLAG: &str = "--emit-self";

/// The variable naming the file a capped run with a memory kill appends its command to, for
/// falsify to read.
pub const CAPPED_KILLS_ENV: &str = "BZ_CAPPED_KILLS";

/// How capped's report ends the count of what a command left running, as in "capped: stopped 2
/// process(es) its command left running", which falsify reads.
pub const LEFT_RUNNING: &str = " process(es) its command left running";

/// The systemd slice, under the user's `bazhen.slice`, that holds every capped run and the test
/// containers `make test-real` starts, so one memory cap holds them all together.
pub const SLICE: &str = "bazhen-tests.slice";

/// Marks a host that exists to be thrown away: the test container, or a CI runner. The same path
/// `bazhen_test_signal` reads, which a test in capped holds it to.
pub const DISPOSABLE_HOST_MARKER: &str = "/etc/bazhen-disposable-host";

/// Whether this host may run what signals processes it didn't start: it carries root's marker, a
/// file, not a link, that root owns. A PID namespace alone doesn't count: Flatpak terminals,
/// devcontainers and WSL2 are workstations in one.
#[must_use]
pub fn sandboxed() -> bool {
    let marker = fs::symlink_metadata(Path::new(DISPOSABLE_HOST_MARKER)).ok();
    marks_sandbox(marker.map(|m| (m.is_file(), m.uid())))
}

/// Whether a marker, as whether it is a plain file and who owns it, marks a sandbox.
fn marks_sandbox(marker: Option<(bool, u32)>) -> bool {
    marker == Some((true, 0))
}

/// Whether `name` is a test's name or a part of one a test gate hands nextest as a filter:
/// `name::path::to_test`, words of letters, digits and `_` joined by `::`. Nothing else is, so no
/// word a shell or nextest reads as an option or a filterset reaches nextest.
#[must_use]
pub fn is_test_name(name: &str) -> bool {
    name.split("::")
        .all(|w| !w.is_empty() && w.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_as_a_test_name_only_words_of_letters_digits_and_underscores_joined_by_colons() {
        for name in ["a_test", "tests::properties::round_trips", "T1"] {
            assert!(is_test_name(name), "{name:?}");
        }
        for name in [
            "",
            "-x",
            "--ignored",
            "a b",
            "a;b",
            "a::",
            "::a",
            "a:::b",
            "a:b",
            "a-b",
            "a,b",
            "é",
            "a*",
            "test(a)",
        ] {
            assert!(!is_test_name(name), "{name:?}");
        }
    }

    #[test]
    fn only_a_plain_file_root_owns_marks_a_sandbox() {
        let marks =
            [None, Some((true, 1000)), Some((false, 0)), Some((true, 0))].map(marks_sandbox);
        assert_eq!(marks, [false, false, false, true]);
    }

    fn env(pairs: &[(&str, &str)]) -> Env {
        pairs
            .iter()
            .map(|(k, v)| ((*k).into(), (*v).into()))
            .collect()
    }

    #[test]
    fn takes_the_root_above_the_crate_cargo_names_or_else_the_one_the_wrapper_names() {
        let at = |vars: &[(&str, &str)]| root_of(&env(vars));
        let manifest = ("CARGO_MANIFEST_DIR", "/w/repo/crates/bazhen-xtask");
        let named = (ROOT_VAR, "/x/repo");
        assert_eq!(at(&[manifest]), Some(PathBuf::from("/w/repo")));
        assert_eq!(at(&[named, manifest]), Some(PathBuf::from("/w/repo")));
        assert_eq!(at(&[named]), Some(PathBuf::from("/x/repo")));
        assert_eq!(at(&[(ROOT_VAR, "repo")]), None);
        assert_eq!(at(&[("CARGO_MANIFEST_DIR", "")]), None);
        assert_eq!(at(&[]), None);
    }

    /// A root of its own beside the test binary, so a hard link to that binary is on its
    /// filesystem, with `target/xtask/runs` made.
    fn scratch_root(name: &str) -> PathBuf {
        let exe = env::current_exe().unwrap();
        let root = exe
            .parent()
            .unwrap()
            .join(format!("rails-{name}-{}", std::process::id()));
        fs::create_dir_all(root.join("target").join("xtask").join("runs")).unwrap();
        root
    }

    #[test]
    fn removes_only_a_link_to_its_own_binary_in_a_run_folder_and_that_folder() {
        let exe = env::current_exe().unwrap();
        let root = scratch_root("link");
        let runs = root.join("target").join("xtask").join("runs");
        let place = |folder: &Path, name: &str, linked: bool| {
            fs::create_dir_all(folder).unwrap();
            let path = folder.join(name);
            if linked {
                fs::hard_link(&exe, &path).unwrap();
            } else {
                fs::copy(&exe, &path).unwrap();
            }
            path
        };
        let named = |path: &Path| env(&[(LINK_VAR, path.to_str().unwrap())]);
        let own = place(&runs.join("a"), "x", true);
        let copied = place(&runs.join("b"), "x", false);
        let outside = place(&root.join("target").join("xtask").join("c"), "x", true);
        let deeper = place(&runs.join("d").join("e"), "x", true);
        let climbing = runs.join("..").join("c").join("x");
        let elsewhere = place(&root.join("target").join("xtask").join("f"), "x", true);
        std::os::unix::fs::symlink("../f", runs.join("f")).unwrap();
        let through = runs.join("f").join("x");
        let removed = [
            remove_own_link(&named(&through), &root),
            remove_own_link(&named(&copied), &root),
            remove_own_link(&named(&outside), &root),
            remove_own_link(&named(&deeper), &root),
            remove_own_link(&named(&climbing), &root),
            remove_own_link(&env(&[]), &root),
            remove_own_link(&named(&own), &root),
        ];
        let left = [&elsewhere, &copied, &outside, &deeper, &own].map(|path| path.exists());
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(
            (removed, left, runs.join("a").exists()),
            (
                [false, false, false, false, false, false, true],
                [true, true, true, true, false],
                false
            )
        );
    }

    #[test]
    fn leaves_a_link_whose_runs_folder_is_a_symlink() {
        let exe = env::current_exe().unwrap();
        let root = scratch_root("symlink");
        let xtask = root.join("target").join("xtask");
        fs::rename(xtask.join("runs"), xtask.join("real")).unwrap();
        std::os::unix::fs::symlink("real", xtask.join("runs")).unwrap();
        fs::create_dir(xtask.join("real").join("a")).unwrap();
        let link = xtask.join("runs").join("a").join("x");
        fs::hard_link(&exe, &link).unwrap();
        let removed = remove_own_link(&env(&[(LINK_VAR, link.to_str().unwrap())]), &root);
        let left = link.exists();
        fs::remove_dir_all(&root).unwrap();
        assert_eq!((removed, left), (false, true));
    }
}
