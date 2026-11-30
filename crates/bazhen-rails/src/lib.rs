//! What every program `scripts/xtask.sh` builds and runs shares: where the repository is.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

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

#[cfg(test)]
mod tests {
    use super::*;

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
}
