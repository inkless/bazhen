//! The programs of its own that a daemon has others run while it runs: a copy of each under its
//! content's hash, which no rebuild, update or removal of the folder it came from touches, reached
//! through a hard link each start points at its own build.

use std::collections::BTreeSet;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use bazhen_client::layout::Reader;
use bazhen_runtime_holder::{InstallOptions, install_holder, prune_holder_builds};

use crate::private_dir::ensure_private_dir;

/// What is said of a program of Bazhen's own that isn't there, `fact` saying which: only a start puts it
/// back, from an install that still has it, and that isn't an agent's to do.
pub(crate) fn missing(fact: &str, reader: Reader) -> String {
    let mend = match reader {
        Reader::Person => {
            "Restart Bazhen, with `bazhen stop` and then `bazhen start`, or install it again where that \
             doesn't help. Agents and shells keep running."
        }
        Reader::Agent => {
            "Bazhen has to be restarted, or installed again where that doesn't help. Only the person \
             can do that: ask them."
        }
    };
    format!("{fact}. {mend}")
}

/// A program as a start kept it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Kept {
    /// What others are given to run.
    pub(crate) path: PathBuf,
    /// The file `path` runs.
    pub(crate) client: PathBuf,
}

/// A path in `dir` that runs `client` as `name`, for what outlives this daemon: running agents and
/// shells keep the path they were given, and each start points it at wherever the client now is.
/// It is a hard link, renamed over the old one, so whoever runs it meanwhile never finds the path
/// missing: the name is always there, and it names a file, never a link to follow. A symbolic link
/// renamed over can't promise that, since on macOS a reader following the old one as it is
/// replaced fails with EINVAL. `dir` must be private to `uid`, since whoever can write it chooses
/// what every agent runs. Where it can't be made, as across file systems, `client` itself, said.
pub(crate) fn stable_link(name: &str, dir: &Path, client: &Path, uid: u32) -> PathBuf {
    let link = dir.join(name);
    let next = dir.join(format!("{name}.tmp"));
    let made = ensure_private_dir(dir, uid)
        .map_err(|err| err.to_string())
        .and_then(|()| relink(client, &next, &link).map_err(|err| err.to_string()));
    match made {
        Ok(()) => link,
        Err(err) => {
            tracing::warn!(
                "{name} is run by its own path, {}, which a move breaks: {err}",
                client.display()
            );
            client.to_owned()
        }
    }
}

/// Points `link` at `client` through a new hard link at `next`, renamed over it.
fn relink(client: &Path, next: &Path, link: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(next) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => return Err(err),
        _ => {}
    }
    std::fs::hard_link(client, next)?;
    std::fs::rename(next, link)
}

/// The build in `dir` that `link` is a hard link to, if it is one: the one whose copy, `name`, is
/// the same file.
fn linked_build(name: &str, link: &Path, dir: &Path) -> Option<String> {
    let file = |path: &Path| {
        std::fs::symlink_metadata(path)
            .ok()
            .filter(std::fs::Metadata::is_file)
            .map(|meta| (meta.dev(), meta.ino()))
    };
    let linked = file(link)?;
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .find(|entry| file(&entry.path().join(name)) == Some(linked))
        .and_then(|entry| entry.file_name().to_str().map(str::to_owned))
}

/// Installs `source` as `name` in `dir`, a folder of that program's alone, under its content's hash,
/// and points the link at that copy. Once the link is made, a build is reached only through it, so
/// the builds it no longer names are removed: a process that still runs one keeps its file, which
/// the system frees as the last of them ends. Where no link can be made, the copy is given by its
/// own path, which a later start can't tell is in use, so nothing is removed.
pub(crate) fn keep(name: &str, source: &Path, dir: &Path, uid: u32) -> Kept {
    keep_with(name, source, dir, uid, || {})
}

/// [`keep`], calling `before_prune` once the link is made, before the builds it doesn't name are
/// removed.
pub(crate) fn keep_with(
    name: &str,
    source: &Path,
    dir: &Path,
    uid: u32,
    before_prune: impl FnOnce(),
) -> Kept {
    // Tightened first: the install refuses a directory others may write, and never repairs one.
    let installed = ensure_private_dir(dir, uid)
        .map_err(|err| err.to_string())
        .and_then(|()| {
            install_holder(&InstallOptions {
                source: source.to_owned(),
                command: name.to_owned(),
                dir: dir.to_owned(),
                uid,
            })
            .map_err(|err| err.to_string())
        });
    let installed = match installed {
        Ok(installed) => Some(installed),
        Err(reason) => {
            tracing::warn!(
                "{name} is run from {}, not from a copy: {reason}",
                source.display()
            );
            None
        }
    };
    let client = installed
        .as_ref()
        .map_or_else(|| source.to_owned(), |installed| installed.binary.clone());
    let path = stable_link(name, dir, &client, uid);
    if let Some(installed) = &installed
        && path != client
    {
        before_prune();
        // Another start on this state may have pointed the link at its own build since.
        let keep: BTreeSet<String> = [
            Some(installed.build.clone()),
            linked_build(name, &path, dir),
        ]
        .into_iter()
        .flatten()
        .collect();
        let removed = prune_holder_builds(dir, uid, &keep, SystemTime::now());
        if !removed.is_empty() {
            tracing::info!(
                "removed {name} builds nothing names: {}",
                removed.join(", ")
            );
        }
    }
    Kept { path, client }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempDir;
    use bazhen_runtime_holder::FRESH;
    use std::io::{Read as _, Write as _};
    use std::process::{Child, Command, Stdio};

    /// Set for a copy of these tests that is run as the kept program.
    const RUN_AS_KEPT: &str = "BZ_TEST_RUN_AS_KEPT";

    fn uid() -> u32 {
        rustix::process::getuid().as_raw()
    }

    /// Runs `program`, a copy of these tests, until its input closes.
    fn running(program: &Path) -> Child {
        let name = "kept_program::tests::runs_on_from_a_copy_the_next_start_removes";
        Command::new(program)
            .args(["--exact", name, "--nocapture"])
            .env(RUN_AS_KEPT, "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap()
    }

    /// On a Mac the copy has the signature of what it was copied from, without which it isn't run.
    #[test]
    fn runs_on_from_a_copy_the_next_start_removes() {
        if std::env::var_os(RUN_AS_KEPT).is_some() {
            let mut out = std::io::stdout();
            writeln!(out, "kept: up").unwrap();
            std::io::stdin().read_to_end(&mut Vec::new()).unwrap();
            writeln!(out, "kept: ran on").unwrap();
            return;
        }
        let root = TempDir::new("kept-program");
        let dir = root.path().join("cli");
        let first = keep("bazhen", &std::env::current_exe().unwrap(), &dir, uid());
        assert_eq!(first.path, dir.join("bazhen"));
        #[cfg(target_os = "macos")]
        for copy in [&first.path, &first.client] {
            let mut verify = Command::new("codesign");
            let verified = verify.arg("--verify").arg(copy).output().unwrap();
            assert!(verified.status.success(), "{verified:?}");
        }
        let mut child = running(&first.path);
        let mut out = child.stdout.take().unwrap();
        let mut said = String::new();
        let mut byte = [0];
        while !said.contains("kept: up") && out.read(&mut byte).unwrap() > 0 {
            said.push(char::from(byte[0]));
        }

        let build = first.client.parent().unwrap();
        let old = SystemTime::now() - FRESH - std::time::Duration::from_mins(1);
        std::fs::File::open(build)
            .unwrap()
            .set_modified(old)
            .unwrap();
        let newer = root.path().join("newer");
        std::fs::write(&newer, "newer").unwrap();
        let second = keep("bazhen", &newer, &dir, uid());
        assert_eq!(
            (second.path, build.exists()),
            (first.path.clone(), false),
            "the link stays, and the build it named is gone"
        );
        assert_eq!(std::fs::read(&first.path).unwrap(), b"newer");

        drop(child.stdin.take());
        out.read_to_string(&mut said).unwrap();
        assert!(child.wait().unwrap().success(), "{said}");
        assert!(said.contains("kept: ran on"), "{said}");
    }
}
