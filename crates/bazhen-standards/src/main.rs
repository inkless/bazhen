//! `scripts/xtask.sh standards`, which `make check` runs: checks the repository's files against
//! its standards, and lists each rule broken.

use std::io::{self, Write as _};
use std::path::Path;
use std::process::{Command, ExitCode};

use bazhen_rails::gate_env::gate_env;
use bazhen_rails::{Env, remove_own_link, root_of};
use bazhen_standards::check;
use bazhen_standards::history::{BaseTree, merge_base};
use bazhen_standards::metadata::{Features, Metadata};
use bazhen_standards::tree::{RepoTree, Tree};

/// The workspace as Cargo reads it, through the Rust gates' clean environment, with the features
/// its resolve builds each package with.
fn cargo_metadata(env: &Env, root: &Path) -> Result<Metadata, String> {
    let mut meta = Metadata::parse(&cargo(env, root, &["--no-deps"])?)?;
    meta.features = resolve(env, root).map_or_else(Features::Unreadable, |r| Features::parse(&r));
    Ok(meta)
}

/// `cargo metadata`'s report with its resolve, for this machine's platform alone: the resolve of
/// every platform needs the manifest of each package any of them builds, which a machine has only
/// once it has fetched them. Offline first, so a machine that has built the workspace needs no
/// network.
fn resolve(env: &Env, root: &Path) -> Result<Vec<u8>, String> {
    let host = host(env, root)?;
    let platform = ["--filter-platform", host.as_str()];
    cargo(env, root, &[&platform[..], &["--offline"]].concat()).or_else(|offline| {
        cargo(env, root, &platform)
            .map_err(|online| format!("offline:\n{offline}\nonline:\n{online}"))
    })
}

/// The platform rustc builds for here, as `rustc -vV` names it.
fn host(env: &Env, root: &Path) -> Result<String, String> {
    let run = Command::new("rustc")
        .arg("-vV")
        .current_dir(root)
        .env_clear()
        .envs(gate_env(env.clone()))
        .output()
        .map_err(|error| format!("rustc didn't start: {error}"))?;
    String::from_utf8_lossy(&run.stdout)
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .map(str::to_owned)
        .ok_or_else(|| "`rustc -vV` named no host".to_owned())
}

/// `cargo metadata`'s report, with `args`.
fn cargo(env: &Env, root: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let run = Command::new("cargo")
        .args(["metadata", "--format-version", "1", "--locked"])
        .args(args)
        .arg("--manifest-path")
        .arg(root.join("Cargo.toml"))
        .current_dir(root)
        .env_clear()
        .envs(gate_env(env.clone()))
        .output()
        .map_err(|error| format!("cargo didn't start: {error}"))?;
    if !run.status.success() {
        return Err(String::from_utf8_lossy(&run.stderr).trim_end().to_owned());
    }
    Ok(run.stdout)
}

fn main() -> ExitCode {
    let env: Env = std::env::vars_os().collect();
    let mut stderr = io::stderr().lock();
    // Nowhere left to report a write to stderr that failed.
    let Some(root) = root_of(&env) else {
        writeln!(stderr, "standards: run it as scripts/xtask.sh standards.").ok();
        return ExitCode::from(2);
    };
    remove_own_link(&env, &root);
    if std::env::args_os().len() > 1 {
        writeln!(
            stderr,
            "standards: takes no arguments; it checks the whole repository."
        )
        .ok();
        return ExitCode::from(2);
    }
    let tree = match RepoTree::list(&root) {
        Ok(tree) => tree,
        Err(error) => {
            writeln!(
                stderr,
                "standards: can't list the repository's files: {error}"
            )
            .ok();
            return ExitCode::from(2);
        }
    };
    let metadata = cargo_metadata(&env, &root);
    let base = merge_base(&root).and_then(|commit| BaseTree::at(&root, &commit));
    let found = check(
        &tree,
        metadata.as_ref().map_err(String::as_str),
        base.as_ref()
            .map(|base| base as &dyn Tree)
            .map_err(String::as_str),
    );
    if let Ok(base) = &base {
        let added = bazhen_standards::free_added(&tree, base);
        if !added.is_empty() {
            writeln!(
                stderr,
                "WORKFLOW_FREE gains, against main, for review (standards/crates.toml):"
            )
            .ok();
            for entry in &added {
                writeln!(stderr, "  - {entry}").ok();
            }
        }
        let landed = bazhen_standards::renames_landed(&tree, base);
        if !landed.is_empty() {
            writeln!(
                stderr,
                "WORKFLOW_RENAMED entries that have landed on main, to drop (standards/crates.toml):"
            )
            .ok();
            for entry in &landed {
                writeln!(stderr, "  - {entry}").ok();
            }
        }
    }
    if found.is_empty() {
        return ExitCode::SUCCESS;
    }
    writeln!(stderr, "Standards check failed:").ok();
    for finding in &found {
        writeln!(stderr, "  - {finding}").ok();
    }
    ExitCode::FAILURE
}
