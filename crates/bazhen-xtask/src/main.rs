//! The repository's own commands, run as `cargo xtask <command>`.

mod affected;
mod check_pr;
mod cli;
mod fuzz;
mod gate;
mod schema;
mod tools;

use std::ffi::{OsStr, OsString};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use bazhen_rails::{ROOT_VAR, remove_own_link, root_of};

use crate::gate::{Env, Host, Places, Status};

/// This machine: its sandbox marker, its files, and the tools it runs.
struct Real {
    root: PathBuf,
}

impl Host for Real {
    fn sandboxed(&self) -> bool {
        bazhen_rails::sandboxed()
    }

    fn read(&self, path: &Path) -> Result<Option<String>, String> {
        match std::fs::read_to_string(path) {
            Ok(text) => Ok(Some(text)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.to_string()),
        }
    }

    fn run(&mut self, argv: &[&str], env: &Env, quiet: bool) -> io::Result<Status> {
        let mut command = self.command(argv, env)?;
        if quiet {
            command
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
        }
        command.status()
    }

    fn output(&mut self, argv: &[&str], env: &Env) -> io::Result<Option<String>> {
        let output = self
            .command(argv, env)?
            .stdin(Stdio::null())
            .stderr(Stdio::inherit())
            .output()?;
        if output.status.code() != Some(0) {
            return Ok(None);
        }
        String::from_utf8(output.stdout)
            .map(Some)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }

    fn output_or_stderr(&mut self, argv: &[&str], env: &Env) -> io::Result<Result<String, String>> {
        let output = self
            .command(argv, env)?
            .stdin(Stdio::null())
            .stderr(Stdio::piped())
            .output()?;
        if output.status.code() != Some(0) {
            return Ok(Err(String::from_utf8_lossy(&output.stderr).into_owned()));
        }
        String::from_utf8(output.stdout)
            .map(Ok)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }

    fn write(&mut self, path: &Path, text: &str) -> io::Result<()> {
        if std::fs::read(path).is_ok_and(|held| held == text.as_bytes()) {
            return Ok(());
        }
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        std::fs::write(path, text)
    }

    fn remove(&mut self, path: &Path) -> io::Result<()> {
        match std::fs::remove_file(path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            done => done,
        }
    }
}

impl Real {
    fn command(&self, argv: &[&str], env: &Env) -> io::Result<Command> {
        let (program, rest) = argv.split_first().ok_or(io::ErrorKind::InvalidInput)?;
        let mut command = Command::new(program);
        command
            .args(rest)
            .current_dir(&self.root)
            .env_clear()
            .envs(env);
        Ok(command)
    }
}

/// Where the cargo configs cargo would read from its home are: `CARGO_HOME`, or `.cargo` in the
/// home directory. `None` when neither gives a full path, which would name a folder relative to
/// wherever the gate runs.
fn cargo_home(env: &Env, home: Option<PathBuf>) -> Option<PathBuf> {
    let named = env
        .get(OsStr::new("CARGO_HOME"))
        .filter(|h| !h.is_empty())
        .map(PathBuf::from);
    named
        .or_else(|| home.map(|h| h.join(".cargo")))
        .filter(|h| h.is_absolute())
}

/// Runs the command `args` name, from the repository `env` places it in.
fn start(env: Env, args: &[OsString], stderr: &mut impl Write) -> cli::Exit {
    // Nowhere left to report a write to stderr that failed.
    let Some(root) = root_of(&env) else {
        writeln!(
            stderr,
            "xtask: run it as `cargo xtask`, which names its crate in CARGO_MANIFEST_DIR, \
             or as scripts/xtask.sh, which names the repository in {ROOT_VAR}."
        )
        .ok();
        return cli::Exit::Usage;
    };
    remove_own_link(&env, &root);
    let Some(cargo_home) = cargo_home(&env, std::env::home_dir()) else {
        let why = "xtask: CARGO_HOME names no full path and there is no home directory, so the Rust \
                   gates can't find the cargo configs cargo reads from its home.";
        writeln!(stderr, "{why}").ok();
        return cli::Exit::Failed;
    };
    let mut host = Real { root: root.clone() };
    let world = cli::World {
        env,
        places: Places { root, cargo_home },
        host: &mut host,
    };
    cli::run(
        args.iter().cloned(),
        world,
        &mut io::stdout().lock(),
        stderr,
    )
}

fn main() -> ExitCode {
    let env: Env = std::env::vars_os().collect();
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    ExitCode::from(start(env, &args, &mut io::stderr().lock()).code())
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

    /// A folder of the test's own, removed when the test ends.
    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).ok();
        }
    }

    // The schema's run writes the protocol's id into a crate every Rust build includes: a run
    // that rewrote it unchanged would leave each of those builds stale.
    #[test]
    fn writes_a_file_only_when_its_bytes_differ_so_one_unchanged_keeps_its_mtime()
    -> Result<(), Box<dyn std::error::Error>> {
        let scratch = Scratch(
            std::env::temp_dir().join(format!("bazhen-xtask-write-{}", std::process::id())),
        );
        let path = scratch.0.join("src/id.rs");
        let mut real = Real {
            root: scratch.0.clone(),
        };
        real.write(&path, "one")?;
        let then = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
        std::fs::File::options()
            .write(true)
            .open(&path)?
            .set_modified(then)?;
        real.write(&path, "one")?;
        assert_eq!(std::fs::metadata(&path)?.modified()?, then);
        real.write(&path, "two")?;
        assert_eq!(std::fs::read_to_string(&path)?, "two");
        assert_ne!(std::fs::metadata(&path)?.modified()?, then);
        Ok(())
    }

    #[test]
    fn runs_nothing_and_says_how_to_run_it_without_a_root() {
        let gate: Vec<OsString> = ["gate", "test"].map(OsString::from).to_vec();
        for vars in [&[][..], &[(ROOT_VAR, "rel/repo")][..]] {
            let mut err = Vec::new();
            let exit = start(env(vars), &gate, &mut err);
            let err = String::from_utf8(err).unwrap_or_default();
            assert_eq!(exit.code(), 2, "{vars:?}");
            assert!(err.contains("run it as `cargo xtask`"), "{vars:?}: {err}");
        }
    }

    #[test]
    fn finds_cargo_home_only_at_a_full_path() {
        let home = || Some(PathBuf::from("/home/u"));
        let at = |vars: &[(&str, &str)], home: Option<PathBuf>| cargo_home(&env(vars), home);
        assert_eq!(
            at(&[("CARGO_HOME", "/c")], home()),
            Some(PathBuf::from("/c"))
        );
        assert_eq!(at(&[], home()), Some(PathBuf::from("/home/u/.cargo")));
        assert_eq!(
            at(&[("CARGO_HOME", "")], home()),
            Some(PathBuf::from("/home/u/.cargo"))
        );
        assert_eq!(at(&[], None), None);
        assert_eq!(at(&[("CARGO_HOME", "rel")], home()), None);
        assert_eq!(at(&[], Some(PathBuf::from("rel"))), None);
    }
}
