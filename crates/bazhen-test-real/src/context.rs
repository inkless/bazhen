//! The image's build context: a fresh repository holding HEAD and falsify's base, overlaid with
//! the worktree's uncommitted files, so falsify judges commits and the other suites test what is
//! on disk. Nothing outside the repository goes into it, and no new file that looks like a secret.

use std::ffi::{OsStr, OsString};
use std::fs::{self, DirBuilder};
use std::io::{self, ErrorKind};
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::fs::DirBuilderExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use bazhen_rails::Env;
use serde_json::Value;

use crate::args::BASE_REF;

mod pin_file;

/// Why a build context couldn't be made, or its pins read.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("git {args} failed: {stderr}")]
    Git { args: String, stderr: String },
    #[error("{0} lies outside the repository, through a symlink")]
    Outside(String),
    #[error("{0}")]
    Pins(String),
    #[error("{what}: {source}")]
    Io {
        what: String,
        #[source]
        source: io::Error,
    },
}

fn io_error(what: impl Into<String>) -> impl FnOnce(io::Error) -> Error {
    let what = what.into();
    move |source| Error::Io { what, source }
}

/// Runs git with an environment of the caller's choosing, so a test's repositories read neither
/// the user's git config nor a hook's git variables.
#[derive(Debug, Clone)]
pub struct Git {
    env: Env,
}

impl Git {
    #[must_use]
    pub fn new(env: Env) -> Self {
        Self { env }
    }

    /// git's stdout, in `cwd`.
    ///
    /// # Errors
    ///
    /// When git can't start or fails.
    pub fn output(&self, cwd: &Path, args: &[&OsStr]) -> Result<Vec<u8>, Error> {
        let shown = || {
            args.iter()
                .map(|arg| arg.to_string_lossy())
                .collect::<Vec<_>>()
                .join(" ")
        };
        let out = Command::new("git")
            .args(args)
            .current_dir(cwd)
            .env_clear()
            .envs(&self.env)
            .output()
            .map_err(io_error(format!("git {}", shown())))?;
        if !out.status.success() {
            return Err(Error::Git {
                args: shown(),
                stderr: String::from_utf8_lossy(&out.stderr).trim().to_owned(),
            });
        }
        Ok(out.stdout)
    }

    fn text(&self, cwd: &Path, args: &[&str]) -> Result<String, Error> {
        let args: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
        let out = self.output(cwd, &args)?;
        Ok(String::from_utf8_lossy(&out).trim().to_owned())
    }

    fn list(&self, cwd: &Path, args: &[&str]) -> Result<Vec<OsString>, Error> {
        let args: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
        Ok(self
            .output(cwd, &args)?
            .split(|byte| *byte == 0)
            .filter(|name| !name.is_empty())
            .map(|name| OsStr::from_bytes(name).to_owned())
            .collect())
    }

    /// The top of the worktree `cwd` is in.
    ///
    /// # Errors
    ///
    /// When `cwd` is in no git worktree.
    pub fn top(&self, cwd: &Path) -> Result<PathBuf, Error> {
        Ok(PathBuf::from(
            self.text(cwd, &["rev-parse", "--show-toplevel"])?,
        ))
    }
}

/// Whether a file HEAD doesn't have looks like a secret, which never goes into an image: by its
/// name alone, whatever the case.
#[must_use]
pub fn looks_secret(path: &Path) -> bool {
    let Some(name) = path.file_name() else {
        return false;
    };
    let name = name.to_string_lossy().to_lowercase();
    let suffixed = |suffixes: &[&str]| suffixes.iter().any(|suffix| name.ends_with(suffix));
    let prefixed = |prefixes: &[&str]| prefixes.iter().any(|prefix| name.starts_with(prefix));
    name == ".env"
        || name.starts_with(".env.")
        || suffixed(&[".pem", ".key", ".p12", ".pfx"])
        || prefixed(&["id_rsa", "id_dsa", "id_ecdsa", "id_ed25519"])
        || name == ".npmrc"
        || name == ".netrc"
        || name.contains("credential")
        || name.contains("secret")
}

/// Whether `file`'s directory, its symlinks resolved, lies within `top`.
///
/// # Errors
///
/// When either can't be resolved.
pub fn is_inside(top: &Path, file: &Path) -> Result<bool, Error> {
    let top = fs::canonicalize(top).map_err(io_error(top.display().to_string()))?;
    let joined = top.join(file);
    let dir = joined.parent().unwrap_or(&top);
    let dir = fs::canonicalize(dir).map_err(io_error(dir.display().to_string()))?;
    Ok(dir.starts_with(&top))
}

/// How the worktree differs from HEAD, as files to copy over HEAD and files to remove.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Overlay {
    pub copy: Vec<PathBuf>,
    pub remove: Vec<PathBuf>,
    /// New files that look like secrets, left out.
    pub skipped: Vec<PathBuf>,
}

impl Overlay {
    fn add(&mut self, top: &Path, file: PathBuf, is_new: bool) -> Result<(), Error> {
        if is_new && looks_secret(&file) {
            self.skipped.push(file);
        } else if !is_inside(top, &file)? {
            return Err(Error::Outside(file.display().to_string()));
        } else if !self.copy.contains(&file) {
            self.copy.push(file);
        }
        Ok(())
    }
}

/// The worktree's difference from HEAD, staged or not: what `git diff HEAD` names, a rename as a
/// removal and an addition, plus the untracked files. A file HEAD lacks is left out when it looks
/// like a secret.
///
/// # Errors
///
/// When git fails, or a file's directory resolves outside `top`: nothing outside the repository
/// goes into an image.
pub fn overlay(git: &Git, top: &Path) -> Result<Overlay, Error> {
    let mut overlay = Overlay::default();
    let changes = git.list(
        top,
        &["diff", "-z", "--name-status", "--no-renames", "HEAD", "--"],
    )?;
    for [status, file] in changes.as_chunks::<2>().0 {
        let file = PathBuf::from(file);
        if status == "D" {
            overlay.remove.push(file);
        } else {
            overlay.add(top, file, status == "A")?;
        }
    }
    // A file whose deletion is staged and which was then recreated is listed here too, so is
    // copied after its removal.
    for file in git.list(top, &["ls-files", "-z", "--others", "--exclude-standard"])? {
        overlay.add(top, PathBuf::from(file), true)?;
    }
    Ok(overlay)
}

/// A new directory in `parent` named by `prefix` and six characters of its own, for this process
/// alone.
fn unique_dir(parent: &Path, prefix: &str) -> Result<PathBuf, Error> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.subsec_nanos());
    let mut seed = u64::from(nanos) ^ u64::from(std::process::id()).rotate_left(32);
    loop {
        let dir = parent.join(format!("{prefix}{:06x}", seed & 0x00ff_ffff));
        match DirBuilder::new().mode(0o700).create(&dir) {
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            }
            made => {
                return made
                    .map(|()| dir)
                    .map_err(io_error(parent.display().to_string()));
            }
        }
    }
}

/// A directory in `parent` named by `prefix`, holding HEAD and `base` with the worktree at `top`
/// checked out on it, and the files it left out as looking like secrets. Removed again when it
/// can't be filled.
///
/// # Errors
///
/// When git fails, a file can't be copied, or a file lies outside the repository.
pub fn build_context(
    git: &Git,
    top: &Path,
    base: &str,
    parent: &Path,
    prefix: &str,
) -> Result<(PathBuf, Vec<PathBuf>), Error> {
    let dir = unique_dir(parent, prefix)?;
    match fill(git, &dir, top, base) {
        Ok(skipped) => Ok((dir, skipped)),
        Err(error) => {
            // The error says what went wrong; a context half removed is the next sweep's.
            let _ = fs::remove_dir_all(&dir);
            Err(error)
        }
    }
}

fn fill(git: &Git, dir: &Path, top: &Path, base: &str) -> Result<Vec<PathBuf>, Error> {
    git.text(dir, &["init", "--quiet"])?;
    let base_commit = git.text(top, &["rev-parse", base])?;
    let fetch_base = format!("+{base_commit}:{BASE_REF}");
    let top_arg = top.as_os_str();
    let fetch: [&OsStr; 5] = [
        OsStr::new("fetch"),
        OsStr::new("--quiet"),
        top_arg,
        OsStr::new("+HEAD:refs/heads/work"),
        OsStr::new(&fetch_base),
    ];
    git.output(dir, &fetch)?;
    git.text(dir, &["checkout", "--quiet", "work"])?;
    let Overlay {
        copy,
        remove,
        skipped,
    } = overlay(git, top)?;
    for file in remove {
        match fs::remove_file(dir.join(&file)) {
            Err(error) if error.kind() != ErrorKind::NotFound => {
                return Err(io_error(file.display().to_string())(error));
            }
            _ => {}
        }
    }
    for file in copy {
        copy_entry(&top.join(&file), dir, &file)?;
    }
    Ok(skipped)
}

/// Copies a file, or a symlink as the same link, never what it points at.
fn copy_entry(from: &Path, root: &Path, file: &Path) -> Result<(), Error> {
    let what = || from.display().to_string();
    let to = root.join(file);
    // Every write lands in the context: what HEAD had there, a link to anywhere among it, is
    // replaced, never followed. An ancestor that isn't a directory becomes one, and whatever is
    // at the destination is removed before the worktree's entry takes its place.
    let mut at = root.to_path_buf();
    for part in file.parent().into_iter().flat_map(Path::components) {
        at.push(part);
        match fs::symlink_metadata(&at) {
            Ok(meta) if meta.is_dir() => continue,
            Ok(_) => fs::remove_file(&at).map_err(io_error(what()))?,
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(io_error(what())(error)),
        }
        fs::create_dir(&at).map_err(io_error(what()))?;
    }
    let removed = match fs::symlink_metadata(&to) {
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(&to),
        Ok(_) => fs::remove_file(&to),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    };
    removed.map_err(io_error(what()))?;
    let is_link = fs::symlink_metadata(from)
        .map_err(io_error(what()))?
        .file_type()
        .is_symlink();
    if is_link {
        let target = fs::read_link(from).map_err(io_error(what()))?;
        std::os::unix::fs::symlink(target, &to).map_err(io_error(what()))
    } else {
        fs::copy(from, &to).map(drop).map_err(io_error(what()))
    }
}

/// Where the cargo tools' pins live, which CI, the container and xtask's gates read.
pub const RUST_TOOLS: &str = "crates/bazhen-xtask/rust-tools.json";

/// The image's build arguments, in the order they're passed: the repository's own pins of node,
/// pnpm and Playwright, and the Rust tools falsify runs, read with `read` from the tree the image
/// is built from.
///
/// # Errors
///
/// When a file can't be read or parsed, or a pin is missing.
pub fn pins(read: impl Fn(&str) -> Result<String, Error>) -> Result<Vec<(String, String)>, Error> {
    let json = |path: &str| -> Result<Value, Error> {
        serde_json::from_str(&read(path)?)
            .map_err(|error| Error::Pins(format!("{path} is no JSON: {error}")))
    };
    let pnpm = json("package.json")?
        .get("packageManager")
        .and_then(Value::as_str)
        .and_then(|manager| manager.strip_prefix("pnpm@"))
        .map(str::to_owned);
    let playwright = json("tests/e2e/package.json")?
        .get("devDependencies")
        .and_then(|deps| deps.get("@playwright/test"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let (Some(pnpm), Some(playwright)) = (pnpm, playwright) else {
        return Err(Error::Pins(
            "package.json's packageManager or tests/e2e's @playwright/test is not pinned"
                .to_owned(),
        ));
    };
    let tools = json(RUST_TOOLS)?;
    let tool = |name: &str| {
        tools
            .get(name)
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| Error::Pins(format!("{RUST_TOOLS} doesn't pin {name}")))
    };
    Ok(vec![
        ("NODE_VERSION".to_owned(), read(".nvmrc")?.trim().to_owned()),
        ("PNPM_VERSION".to_owned(), pnpm),
        ("PLAYWRIGHT_VERSION".to_owned(), playwright),
        ("NEXTEST_VERSION".to_owned(), tool("cargo-nextest")?),
        ("CARGO_MUTANTS_VERSION".to_owned(), tool("cargo-mutants")?),
    ])
}

/// Reads a regular file beneath `root` as text, without following symlinks.
///
/// # Errors
///
/// When the path is invalid, a component is a symlink, or the file can't be read.
pub fn read_in(root: &Path, path: &str) -> Result<String, Error> {
    let file = pin_file::open(root, Path::new(path)).map_err(io_error(path))?;
    if !file.metadata().map_err(io_error(path))?.is_file() {
        return Err(Error::Pins(format!("{path} is not a regular file")));
    }
    io::read_to_string(file).map_err(io_error(path))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::os::unix::fs::symlink;

    use super::*;

    #[test]
    fn reads_regular_pins_but_refuses_links_at_every_component() {
        let scratch = unique_dir(&std::env::temp_dir(), "bz-read-pin-").unwrap();
        let root = scratch.join("tree");
        fs::create_dir_all(root.join("real")).unwrap();
        fs::write(root.join("real/pin"), "version\n").unwrap();
        symlink("real/pin", root.join("pin-link")).unwrap();
        symlink("real", root.join("dir-link")).unwrap();

        let regular = read_in(&root, "real/pin");
        let linked_pin = read_in(&root, "pin-link");
        let linked_dir = read_in(&root, "dir-link/pin");
        fs::remove_dir_all(&scratch).unwrap();

        assert_eq!(regular.unwrap(), "version\n");
        assert!(linked_pin.is_err(), "read through a linked pin");
        assert!(linked_dir.is_err(), "read through a linked directory");
    }

    #[test]
    fn writes_through_no_link_the_context_has_where_the_worktree_has_a_directory() {
        let scratch = std::env::temp_dir().join(format!("bz-copy-entry-{}", std::process::id()));
        let _ = fs::remove_dir_all(&scratch);
        let (outside, root, top) = (
            scratch.join("outside"),
            scratch.join("ctx"),
            scratch.join("top"),
        );
        for dir in [&outside, &root, &top.join("d")] {
            fs::create_dir_all(dir).unwrap();
        }
        std::os::unix::fs::symlink(&outside, root.join("d")).unwrap();
        fs::write(top.join("d/x.ts"), "the worktree's\n").unwrap();
        let copied = copy_entry(&top.join("d/x.ts"), &root, Path::new("d/x.ts"));
        let leaked = fs::read_dir(&outside).unwrap().count();
        let written = fs::read_to_string(root.join("d/x.ts")).ok();
        let linked = fs::symlink_metadata(root.join("d")).unwrap().is_symlink();
        fs::remove_dir_all(&scratch).unwrap();
        copied.unwrap();
        assert_eq!(leaked, 0);
        assert_eq!(written.as_deref(), Some("the worktree's\n"));
        assert!(!linked);
    }

    #[test]
    fn keeps_a_file_that_looks_like_a_secret_out_of_the_image_and_every_other_file_in() {
        let secret = [
            ".env",
            ".env.local",
            "deep/dir/.ENV.prod",
            "server.pem",
            "tls.KEY",
            "cert.p12",
            "cert.pfx",
            "id_rsa",
            "id_ed25519.pub",
            "id_ecdsa",
            ".npmrc",
            ".netrc",
            "aws-credentials.json",
            "my_Secret.txt",
        ];
        let plain = [
            "env.ts",
            ".envrc",
            "src/keys.ts",
            "pem.ts",
            "notes/id.md",
            "README.md",
            "a.keystore",
        ];
        let judged = |files: &[&str]| -> Vec<bool> {
            files.iter().map(|f| looks_secret(Path::new(f))).collect()
        };
        assert_eq!(judged(&secret), [true; 14]);
        assert_eq!(judged(&plain), [false; 7]);
    }

    fn repo(files: &[(&str, &str)]) -> impl Fn(&str) -> Result<String, Error> {
        let files: BTreeMap<String, String> = files
            .iter()
            .map(|(path, text)| ((*path).to_owned(), (*text).to_owned()))
            .collect();
        move |path| {
            files.get(path).cloned().ok_or_else(|| Error::Io {
                what: path.to_owned(),
                source: io::Error::from(ErrorKind::NotFound),
            })
        }
    }

    const TOOLS: (&str, &str) = (
        RUST_TOOLS,
        r#"{"cargo-deny": "0.1.0", "cargo-mutants": "27.0.0", "cargo-nextest": "0.9.100"}"#,
    );
    const NVMRC: (&str, &str) = (".nvmrc", "26.13.0\n");
    const PACKAGE: (&str, &str) = ("package.json", r#"{"packageManager": "pnpm@12.16.1"}"#);
    const E2E: (&str, &str) = (
        "tests/e2e/package.json",
        r#"{"devDependencies": {"@playwright/test": "1.64.1"}}"#,
    );

    #[test]
    fn builds_the_image_on_the_repositorys_own_node_pnpm_playwright_and_rust_tool_pins() {
        let pinned = pins(repo(&[NVMRC, PACKAGE, E2E, TOOLS])).unwrap();
        let expected = [
            ("NODE_VERSION", "26.13.0"),
            ("PNPM_VERSION", "12.16.1"),
            ("PLAYWRIGHT_VERSION", "1.64.1"),
            ("NEXTEST_VERSION", "0.9.100"),
            ("CARGO_MUTANTS_VERSION", "27.0.0"),
        ];
        let expected: Vec<(String, String)> = expected
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        assert_eq!(pinned, expected);
    }

    #[test]
    fn refuses_to_build_when_a_pin_is_missing() {
        let unpinned = [
            vec![
                NVMRC,
                ("package.json", r#"{"packageManager": "npm@10"}"#),
                E2E,
                TOOLS,
            ],
            vec![NVMRC, ("package.json", "{}"), E2E, TOOLS],
            vec![NVMRC, PACKAGE, ("tests/e2e/package.json", "{}"), TOOLS],
            vec![
                NVMRC,
                PACKAGE,
                E2E,
                (RUST_TOOLS, r#"{"cargo-nextest": "1"}"#),
            ],
            vec![NVMRC, PACKAGE, E2E],
            vec![PACKAGE, E2E, TOOLS],
            vec![NVMRC, ("package.json", "{"), E2E, TOOLS],
        ];
        for files in unpinned {
            assert!(pins(repo(&files)).is_err(), "{files:?}");
        }
    }
}
