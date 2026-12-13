//! `scripts/xtask.sh standards`, which `make check` runs: checks the repository's files against
//! its standards, and lists each rule broken.

use std::io::{self, Write as _};
use std::path::Path;
use std::process::{Command, ExitCode};

use bazhen_rails::gate_env::gate_env;
use bazhen_rails::{Env, remove_own_link, root_of};
use bazhen_standards::check;
use bazhen_standards::history::{BaseTree, merge_base};
use bazhen_standards::metadata::Metadata;
use bazhen_standards::tree::{RepoTree, Tree};

/// The workspace as Cargo reads it, through the Rust gates' clean environment.
fn cargo_metadata(env: &Env, root: &Path) -> Result<Metadata, String> {
    let run = Command::new("cargo")
        .args(["metadata", "--no-deps", "--format-version", "1", "--locked"])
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
    Metadata::parse(&run.stdout)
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
