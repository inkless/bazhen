//! The `bazhen` agents run, beside the one built with this daemon: a different one is another
//! build, which the agents' commands can't be sure to speak the daemon's protocol with.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use bazhen_client::layout::Layout;
use bazhen_protocol::daemon::AgentCli;
use rustix::fs::{Access, access};

use crate::env::Env;
use crate::kept_program;

/// Where a command the agents run is looked for: the captured environment's `PATH` and `HOME`.
#[derive(Debug, Clone)]
pub(crate) struct Search {
    path: Option<OsString>,
    home: Option<OsString>,
}

impl Search {
    pub(crate) fn of(env: &Env) -> Self {
        let var = |name: &str| env.get(OsStr::new(name)).cloned();
        Self {
            path: var("PATH"),
            home: var("HOME"),
        }
    }

    /// Whether there is a `PATH` to look on.
    pub(crate) fn has_path(&self) -> bool {
        self.path.is_some()
    }

    /// The first `program` on the `PATH`, as a shell finds it, resolved through links; one named
    /// by its whole path is looked for there alone. A relative `PATH` entry means the agent's own
    /// directory, which isn't known here, so it is skipped.
    pub(crate) fn find(&self, program: &str) -> Option<String> {
        if program.starts_with('/') {
            return runnable(Path::new(program));
        }
        let home = self.home.as_deref();
        std::env::split_paths(self.path.as_deref().unwrap_or_default())
            .map(|entry| expanded(entry.as_os_str(), home))
            .filter(|dir| dir.is_absolute())
            .find_map(|dir| runnable(&dir.join(program)))
    }
}

/// What doctor reads the agents' `bazhen` from: where a command is looked for, the CLI built beside
/// the daemon, and the copy of that one this start kept, if there was one.
#[derive(Debug, Clone)]
pub(crate) struct Lookup {
    search: Search,
    built: PathBuf,
    kept: Option<PathBuf>,
}

const CLI: &str = "bazhen";

/// The `bazhen` that agents are given to run by its path, and doctor compares with.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Given {
    /// What agents are given; none in a checkout where none is built.
    pub(crate) path: Option<String>,
    /// The copy this start kept.
    pub(crate) kept: Option<PathBuf>,
}

/// Keeps the `bazhen` beside the daemon in `dir`, for agents that outlive this daemon or the folder
/// it runs from. An install without one gives agents that missing path, which refuses each one that
/// needs it by name: a copy an earlier start kept there may not fit this daemon.
pub(crate) fn keep(layout: &Layout, dir: &Path, uid: u32) -> Given {
    let built = layout.beside(CLI);
    let text = |path: &Path| path.to_string_lossy().into_owned();
    if runnable(&built).is_some() {
        let kept = kept_program::keep(CLI, &built, dir, uid).path;
        return Given {
            path: Some(text(&kept)),
            kept: Some(kept),
        };
    }
    Given {
        path: layout.is_install().then(|| text(&built)),
        kept: None,
    }
}

impl Lookup {
    /// The agents' `bazhen` as `env`, the environment captured for them, finds it, beside the CLI
    /// built beside `exe`, the daemon, and its copy `kept`.
    pub(crate) fn of(env: &Env, exe: &Path, kept: Option<&Path>) -> Self {
        Self {
            search: Search::of(env),
            built: exe.parent().unwrap_or_else(|| Path::new("/")).join(CLI),
            kept: kept.map(Path::to_owned),
        }
    }

    /// The first `bazhen` on the `PATH`, and the build, each resolved through links. A file of the
    /// same bytes is the same build, wherever it is, and the folder may hold another by now, as after
    /// an update: that is told by the copy this start kept. With none kept, only the paths are
    /// compared. It reads both files whole.
    pub(crate) fn read(&self) -> AgentCli {
        let beside = runnable(&self.built);
        let on_path = self.search.find(CLI);
        let Some(kept) = &self.kept else {
            return AgentCli {
                expected: beside,
                on_path,
                restart: false,
            };
        };
        let ours = |file: &Option<String>| {
            file.as_ref()
                .is_some_and(|file| same_bytes(Path::new(file), kept))
        };
        let found_ours = ours(&on_path);
        AgentCli {
            restart: on_path.is_some() && !found_ours && !ours(&beside),
            expected: beside.map(|beside| on_path.clone().filter(|_| found_ours).unwrap_or(beside)),
            on_path,
        }
    }
}

/// Whether two files hold the same bytes; no for one that can't be read.
fn same_bytes(one: &Path, other: &Path) -> bool {
    let len = |path: &Path| std::fs::metadata(path).ok().map(|meta| meta.len());
    len(one).is_some()
        && len(one) == len(other)
        && matches!((std::fs::read(one), std::fs::read(other)), (Ok(one), Ok(other)) if one == other)
}

/// `file` as a shell would run it, resolved through links; none for anything it would skip.
fn runnable(file: &Path) -> Option<String> {
    let found = std::fs::metadata(file).ok()?;
    if !found.is_file() || access(file, Access::EXEC_OK).is_err() {
        return None;
    }
    let real = std::fs::canonicalize(file).ok()?;
    Some(real.to_string_lossy().into_owned())
}

/// `entry` as bash reads a `PATH` entry: a leading `~` is the home directory, when that is
/// absolute.
fn expanded(entry: &OsStr, home: Option<&OsStr>) -> PathBuf {
    let entry = Path::new(entry);
    let Some(home) = home.map(Path::new).filter(|home| home.is_absolute()) else {
        return entry.to_owned();
    };
    // Only a whole first component of `~` is one: `~user` is left as it is.
    entry
        .strip_prefix("~")
        .map_or_else(|_| entry.to_owned(), |rest| home.join(rest))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempDir;
    use std::os::unix::fs::{PermissionsExt as _, symlink};

    struct Root {
        _dir: TempDir,
        path: PathBuf,
        built: PathBuf,
    }

    fn root() -> Root {
        let dir = TempDir::new("agent-cli");
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let release = root.join("target/release");
        std::fs::create_dir_all(&release).unwrap();
        let built = release.join("bazhen");
        std::fs::write(&built, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&built, std::fs::Permissions::from_mode(0o755)).unwrap();
        Root {
            _dir: dir,
            path: root,
            built,
        }
    }

    impl Root {
        fn dir(&self, name: &str) -> PathBuf {
            let path = self.path.join(name);
            std::fs::create_dir(&path).unwrap();
            path
        }

        fn read(&self, vars: &[(&str, &str)]) -> AgentCli {
            read_beside(vars, &self.built)
        }
    }

    /// What doctor reads for `vars` from a daemon beside `built`.
    fn read_beside(vars: &[(&str, &str)], built: &Path) -> AgentCli {
        let env: Env = vars
            .iter()
            .map(|(name, value)| (OsString::from(name), OsString::from(value)))
            .collect();
        Lookup::of(&env, &built.with_file_name("bazhen-daemon"), None).read()
    }

    fn text(path: &Path) -> String {
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn is_the_daemons_build_when_a_link_on_the_path_points_at_it() {
        let root = root();
        let bin = root.dir("bin");
        symlink(&root.built, bin.join("bazhen")).unwrap();
        let path = format!("/usr/nonexistent:{}", bin.display());
        assert_eq!(
            root.read(&[("PATH", &path)]),
            AgentCli {
                expected: Some(text(&root.built)),
                on_path: Some(text(&root.built)),
                restart: false,
            }
        );
    }

    #[test]
    fn reads_a_leading_tilde_in_a_path_entry_as_the_captured_home_as_bash_does() {
        let root = root();
        let bin = root.dir("bin");
        symlink(&root.built, bin.join("bazhen")).unwrap();
        let home = root.path.to_string_lossy().into_owned();
        assert_eq!(
            [
                root.read(&[("PATH", "~/bin"), ("HOME", &home)]).on_path,
                root.read(&[("PATH", "~/bin")]).on_path,
                root.read(&[("PATH", "~/bin"), ("HOME", "home")]).on_path,
            ],
            [Some(text(&root.built)), None, None]
        );
    }

    #[test]
    fn is_another_build_when_the_path_holds_a_copy() {
        let root = root();
        let bin = root.dir("bin");
        std::fs::copy(&root.built, bin.join("bazhen")).unwrap();
        assert_eq!(
            root.read(&[("PATH", &bin.to_string_lossy())]),
            AgentCli {
                expected: Some(text(&root.built)),
                on_path: Some(text(&bin.join("bazhen"))),
                restart: false,
            }
        );
    }

    #[test]
    fn is_the_first_of_two_on_the_path_as_a_shell_finds_it() {
        let root = root();
        let first = root.dir("first");
        let second = root.dir("second");
        std::fs::copy(&root.built, first.join("bazhen")).unwrap();
        symlink(&root.built, second.join("bazhen")).unwrap();
        let path = format!("{}:{}", first.display(), second.display());
        assert_eq!(
            root.read(&[("PATH", &path)]).on_path,
            Some(text(&first.join("bazhen")))
        );
    }

    #[test]
    fn skips_what_a_shell_would_a_file_that_cant_run_a_dangling_link_a_directory() {
        let root = root();
        let plain = root.dir("plain");
        std::fs::write(plain.join("bazhen"), "").unwrap();
        std::fs::set_permissions(plain.join("bazhen"), std::fs::Permissions::from_mode(0o644))
            .unwrap();
        let dangling = root.dir("dangling");
        symlink(root.path.join("missing"), dangling.join("bazhen")).unwrap();
        let folder = root.dir("folder");
        std::fs::create_dir(folder.join("bazhen")).unwrap();
        let good = root.dir("good");
        symlink(&root.built, good.join("bazhen")).unwrap();
        let path = [plain, dangling, folder, good]
            .map(|dir| dir.to_string_lossy().into_owned())
            .join(":");
        assert_eq!(
            root.read(&[("PATH", &path)]).on_path,
            Some(text(&root.built))
        );
    }

    #[test]
    fn is_none_when_the_path_is_unset_empty_relative_or_holds_no_bazhen() {
        let root = root();
        let bin = root.dir("bin");
        symlink(&root.built, bin.join("bazhen")).unwrap();
        let empty = root.dir("empty").to_string_lossy().into_owned();
        // Relative to the test's own directory, where a lookup that took it would find the link.
        let cwd = std::env::current_dir().unwrap();
        let up = "../".repeat(cwd.components().count() - 1);
        let relative = format!("{up}{}", bin.strip_prefix("/").unwrap().display());
        assert!(Path::new(&relative).join("bazhen").is_file());
        let found: Vec<_> = [
            vec![],
            vec![("PATH", "")],
            vec![("PATH", relative.as_str())],
            vec![("PATH", empty.as_str())],
        ]
        .iter()
        .map(|vars| root.read(vars).on_path)
        .collect();
        assert_eq!(found, [None, None, None, None]);
    }

    #[test]
    fn says_no_build_is_beside_the_daemon_when_none_was_built() {
        let root = root();
        let missing = root.path.join("missing/bazhen");
        assert_eq!(
            read_beside(&[("PATH", "")], &missing),
            AgentCli {
                expected: None,
                on_path: None,
                restart: false,
            }
        );
    }

    fn uid() -> u32 {
        rustix::process::getuid().as_raw()
    }

    impl Root {
        /// A folder with a runnable `bazhen` holding `bytes`, and that file.
        fn with_cli(&self, name: &str, bytes: &str) -> PathBuf {
            let file = self.dir(name).join("bazhen");
            std::fs::write(&file, bytes).unwrap();
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
            file
        }
    }

    #[test]
    fn gives_agents_a_copy_that_runs_once_the_folder_it_came_from_is_gone() {
        let root = root();
        let built = root.with_cli("tools", "#!/bin/sh\necho kept\n");
        let layout = Layout::of(&built.with_file_name("bazhen-daemon"));
        let given = keep(&layout, &root.path.join("state/cli"), uid());
        std::fs::remove_dir_all(built.parent().unwrap()).unwrap();
        let path = given.path.unwrap();
        let out = std::process::Command::new(&path).output().unwrap();
        assert_eq!(
            (path, String::from_utf8_lossy(&out.stdout).into_owned()),
            (
                text(&root.path.join("state/cli/bazhen")),
                "kept\n".to_owned()
            )
        );
    }

    #[test]
    fn gives_agents_the_installs_missing_path_never_an_older_starts_copy() {
        let root = root();
        let built = root.with_cli("tools", "older");
        let layout = Layout::of(&built.with_file_name("bazhen-daemon"));
        let dir = root.path.join("state/cli");
        keep(&layout, &dir, uid());
        std::fs::remove_file(&built).unwrap();
        let given = keep(&layout, &dir, uid());
        assert!(dir.join("bazhen").is_file());
        assert_eq!(
            given,
            Given {
                path: Some(text(&built)),
                kept: None
            }
        );
    }

    #[test]
    fn tells_builds_apart_by_their_bytes_once_a_copy_is_kept() {
        let root = root();
        let kept = root.with_cli("kept", "ours");
        let beside = root.with_cli("tools", "ours");
        let copy = root.with_cli("copy", "ours");
        // As long as the build, so only its bytes tell it apart.
        let other = root.with_cli("other", "news");
        let read = |on_path: &Path, beside: &Path| {
            let dir = on_path.parent().unwrap().to_owned();
            let env = Env::from([(OsString::from("PATH"), dir.into_os_string())]);
            Lookup::of(&env, &beside.with_file_name("bazhen-daemon"), Some(&kept)).read()
        };
        let says = |expected: Option<&Path>, on_path: &Path, restart| AgentCli {
            expected: expected.map(text),
            on_path: Some(text(on_path)),
            restart,
        };
        let gone = root.path.join("gone/bazhen");
        assert_eq!(
            [
                read(&beside, &beside),
                read(&copy, &beside),
                read(&other, &beside),
                // The folder holds another build by now, or none.
                read(&other, &other),
                read(&other, &gone),
            ],
            [
                says(Some(&beside), &beside, false),
                says(Some(&copy), &copy, false),
                says(Some(&beside), &other, false),
                says(Some(&other), &other, true),
                says(None, &other, true),
            ]
        );
    }
}
