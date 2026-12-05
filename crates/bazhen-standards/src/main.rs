//! `scripts/xtask.sh standards`, which `make check` runs: checks the repository's files against
//! its standards, and lists each rule broken.

use std::io::{self, Write as _};
use std::process::ExitCode;

use bazhen_rails::{Env, remove_own_link, root_of};
use bazhen_standards::check;
use bazhen_standards::tree::RepoTree;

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
    let found = check(&tree);
    if found.is_empty() {
        return ExitCode::SUCCESS;
    }
    writeln!(stderr, "Standards check failed:").ok();
    for finding in &found {
        writeln!(stderr, "  - {finding}").ok();
    }
    ExitCode::FAILURE
}
