//! The image's build context: a fresh repository holding HEAD and falsify's base, overlaid with
//! the worktree's uncommitted files, so falsify judges commits and the other suites test what is
//! on disk. Nothing outside the repository goes into it, and no new file that looks like a secret.

use std::ffi::{OsStr, OsString};
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, ErrorKind};
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use bazhen_rails::Env;
use rustix::fs::OFlags;
use serde_json::Value;

use crate::args::BASE_REF;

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

/// Where the node image the test image and the gallery's renderer are built on is pinned, by its
/// index digest.
pub const NODE_IMAGE: &str = "tests/real/node-image";

/// The image's build arguments, in the order they're passed: the repository's own pins of the
/// node image, pnpm and Playwright, and the Rust tools falsify runs, read with `read` from the
/// tree the image is built from.
///
/// # Errors
///
/// When a file can't be read or parsed, a pin is missing, `.nvmrc` holds no Node version, or the
/// node image isn't `.nvmrc`'s version by its digest.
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
    let version = node_version(&read(".nvmrc")?)?;
    Ok(vec![
        (
            "NODE_IMAGE".to_owned(),
            node_image(&read(NODE_IMAGE)?, &version)?,
        ),
        ("PNPM_VERSION".to_owned(), pnpm),
        ("PLAYWRIGHT_VERSION".to_owned(), playwright),
        ("NEXTEST_VERSION".to_owned(), tool("cargo-nextest")?),
        ("CARGO_MUTANTS_VERSION".to_owned(), tool("cargo-mutants")?),
    ])
}

/// The version `.nvmrc` pins, digits and dots, without the `v` it may be written with: the image
/// is built on `node:<version>-trixie`, and no such tag starts with one.
fn node_version(nvmrc: &str) -> Result<String, Error> {
    let version = nvmrc.trim();
    let version = version.strip_prefix('v').unwrap_or(version);
    let is_version = version
        .split('.')
        .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()));
    if is_version {
        Ok(version.to_owned())
    } else {
        Err(Error::Pins(
            ".nvmrc pins no Node version: it may hold only digits and dots, after an optional v"
                .to_owned(),
        ))
    }
}

/// The node image [`NODE_IMAGE`] pins, `node:<version>-trixie@sha256:<digest>`: the tag of
/// `.nvmrc`'s `version`, by the digest of its index, so a tag moved to another build changes no
/// image.
fn node_image(pin: &str, version: &str) -> Result<String, Error> {
    let pin = pin.trim();
    let tag = format!("node:{version}-trixie");
    let fix = format!("pin {tag} by its index digest");
    let (named, digest) = pin
        .split_once('@')
        .map_or((pin, None), |(named, digest)| (named, Some(digest)));
    if named != tag {
        return Err(Error::Pins(format!(
            "{NODE_IMAGE} pins {named}, but .nvmrc pins {version}: {fix}"
        )));
    }
    let Some(digest) = digest else {
        return Err(Error::Pins(format!(
            "{NODE_IMAGE} pins {tag} by no digest: {fix}, as {tag}@sha256:<digest>"
        )));
    };
    let is_digest = digest.strip_prefix("sha256:").is_some_and(|hex| {
        hex.len() == 64
            && hex
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    });
    if !is_digest {
        return Err(Error::Pins(format!(
            "{NODE_IMAGE} pins {tag} by {digest:?}, which is no sha256 digest of 64 lowercase \
             hex digits: {fix}"
        )));
    }
    Ok(pin.to_owned())
}

/// Reads a regular file beneath `root` as text, for [`pins`]. No symlink beneath `root` is
/// followed, since a pin reached through one could pass a file from outside the tree into the
/// image's build arguments; `root` itself may be reached through one.
///
/// # Errors
///
/// When `path` names no file beneath `root`, a link or anything but a regular file lies on it, or
/// it can't be read.
pub fn read_in(root: &Path, path: &str) -> Result<String, Error> {
    let file = open_pin(root, path)?;
    if !file.metadata().map_err(io_error(path))?.is_file() {
        return Err(Error::Pins(format!("{path} is not a regular file")));
    }
    io::read_to_string(file).map_err(io_error(path))
}

/// Opens `path` beneath `root`, each of its components by its path from `root` with `O_NOFOLLOW`,
/// so a tree that carries a link anywhere on it is refused. A process of the same user that swaps
/// a directory already opened for a link before the next open isn't defended against: it could
/// write the pin itself.
fn open_pin(root: &Path, path: &str) -> Result<File, Error> {
    let mut parts = Vec::new();
    for part in Path::new(path).components() {
        let Component::Normal(name) = part else {
            return Err(Error::Pins(format!(
                "{path:?} names no file beneath the tree"
            )));
        };
        parts.push(name);
    }
    let Some((name, dirs)) = parts.split_last() else {
        return Err(Error::Pins(format!(
            "{path:?} names no file beneath the tree"
        )));
    };
    let mut at = root.to_path_buf();
    for dir in dirs {
        at.push(dir);
        open_no_link(&at, OFlags::DIRECTORY, path)?;
    }
    at.push(name);
    // A FIFO would block the open until a writer came, before its type could be checked.
    open_no_link(&at, OFlags::NONBLOCK, path)
}

fn open_no_link(at: &Path, flags: OFlags, pin: &str) -> Result<File, Error> {
    OpenOptions::new()
        .read(true)
        .custom_flags((flags | OFlags::NOFOLLOW).bits().cast_signed())
        .open(at)
        .map_err(|error| {
            if fs::symlink_metadata(at).is_ok_and(|meta| meta.is_symlink()) {
                Error::Pins(format!(
                    "{pin} is reached through a symlink, which a pin may not be"
                ))
            } else {
                io_error(pin)(error)
            }
        })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::os::unix::fs::symlink;
    #[cfg(target_os = "linux")]
    use std::sync::mpsc;
    #[cfg(target_os = "linux")]
    use std::time::Duration;

    use super::*;

    /// A tree holding `files`, in a scratch directory of its own that the caller removes.
    fn pin_tree(files: &[(&str, &str)]) -> (PathBuf, PathBuf) {
        let scratch = unique_dir(&std::env::temp_dir(), "bz-read-pin-").unwrap();
        let tree = scratch.join("tree");
        fs::create_dir(&tree).unwrap();
        for (path, text) in files {
            let file = tree.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }
        (scratch, tree)
    }

    fn refused_as(read: &Result<String, Error>, why: &str) -> bool {
        matches!(read, Err(Error::Pins(message)) if message.contains(why))
    }

    #[test]
    fn reads_a_nested_pin_through_a_root_reached_by_a_symlink() {
        let (scratch, tree) = pin_tree(&[E2E]);
        let root = scratch.join("root");
        symlink(&tree, &root).unwrap();
        let read = read_in(&root, E2E.0);
        fs::remove_dir_all(&scratch).unwrap();
        assert_eq!(read.as_deref().ok(), Some(E2E.1), "{read:?}");
    }

    #[test]
    fn refuses_a_pin_that_is_a_symlink() {
        let (scratch, tree) = pin_tree(&[("versions/node", "26.13.0\n")]);
        symlink("versions/node", tree.join(".nvmrc")).unwrap();
        let read = read_in(&tree, ".nvmrc");
        fs::remove_dir_all(&scratch).unwrap();
        assert!(refused_as(&read, "symlink"), "{read:?}");
    }

    #[test]
    fn refuses_a_pin_under_a_directory_that_is_a_symlink() {
        let (scratch, tree) = pin_tree(&[("real/e2e/package.json", E2E.1)]);
        symlink("real", tree.join("tests")).unwrap();
        let read = read_in(&tree, E2E.0);
        fs::remove_dir_all(&scratch).unwrap();
        assert!(refused_as(&read, "symlink"), "{read:?}");
    }

    #[test]
    fn refuses_a_pin_path_that_names_no_file_beneath_the_tree() {
        let (scratch, tree) = pin_tree(&[NVMRC]);
        let outside = scratch.join("outside");
        fs::write(&outside, "26.13.0\n").unwrap();
        let paths = ["", "../outside", outside.to_str().unwrap()];
        let reads: Vec<_> = paths.iter().map(|path| read_in(&tree, path)).collect();
        fs::remove_dir_all(&scratch).unwrap();
        for (path, read) in paths.iter().zip(&reads) {
            assert!(refused_as(read, "beneath the tree"), "{path:?}: {read:?}");
        }
    }

    #[test]
    fn refuses_a_pin_that_is_a_directory() {
        let (scratch, tree) = pin_tree(&[("tests/e2e/package.json", E2E.1)]);
        let read = read_in(&tree, "tests/e2e");
        fs::remove_dir_all(&scratch).unwrap();
        assert!(refused_as(&read, "not a regular file"), "{read:?}");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn refuses_a_pin_that_is_a_fifo_without_waiting_for_a_writer() {
        let (scratch, tree) = pin_tree(&[]);
        let fifo = tree.join(".nvmrc");
        rustix::fs::mkfifoat(rustix::fs::CWD, &fifo, rustix::fs::Mode::RUSR).unwrap();
        let (send, receive) = mpsc::channel();
        let root = tree.clone();
        std::thread::spawn(move || send.send(read_in(&root, ".nvmrc")));
        // Seconds, so a loaded runner can't fail a read that doesn't block, and under the 10 s
        // falsify ends a quick test at under a break, so a blocking open fails here, on this
        // assertion, rather than being cut off with no result.
        let read = receive.recv_timeout(Duration::from_secs(5));
        fs::remove_dir_all(&scratch).unwrap();
        assert!(
            read.as_ref()
                .is_ok_and(|read| refused_as(read, "not a regular file")),
            "{read:?}"
        );
    }

    #[test]
    fn refuses_to_build_on_an_nvmrc_that_pins_no_node_version() {
        let nvmrcs = [
            "",
            "v",
            "latest",
            "26.",
            ".26",
            "26..1",
            "26.13.0-alpine",
            "26.13.0\nRUN true",
            "/etc/hostname",
        ];
        for nvmrc in nvmrcs {
            let pinned = pins(repo(&[(".nvmrc", nvmrc), NODE, PACKAGE, E2E, TOOLS]));
            assert!(
                matches!(&pinned, Err(Error::Pins(message)) if message.starts_with(".nvmrc ")),
                "{nvmrc:?}: {pinned:?}"
            );
        }
    }

    /// A node image pin of `tag`, by a digest of the right shape.
    fn node_pin(tag: &str) -> String {
        format!("{tag}@sha256:{DIGEST}")
    }

    /// The node image `files` pin, or why they pin none.
    fn node_image_of(files: &[(&str, &str)]) -> Result<String, String> {
        match pins(repo(files)) {
            Ok(pinned) => Ok(pinned[0].1.clone()),
            Err(Error::Pins(message)) => Err(message),
            Err(error) => panic!("{error}"),
        }
    }

    #[test]
    fn builds_the_image_on_the_node_image_of_nvmrcs_version_without_the_v_it_may_be_written_with() {
        let nvmrcs = [
            ("v26.13.0\n", "node:26.13.0-trixie"),
            ("26.13.0\n", "node:26.13.0-trixie"),
            ("26\n", "node:26-trixie"),
        ];
        for (nvmrc, tag) in nvmrcs {
            let pin = node_pin(tag);
            let written = format!("{pin}\n");
            let pinned = pins(repo(&[
                (".nvmrc", nvmrc),
                (NODE_IMAGE, &written),
                PACKAGE,
                E2E,
                TOOLS,
            ]))
            .unwrap();
            let node = &pinned[0];
            assert_eq!(
                (node.0.as_str(), node.1.as_str()),
                ("NODE_IMAGE", pin.as_str()),
                "{nvmrc:?}"
            );
        }
    }

    #[test]
    fn refuses_a_node_image_of_another_version_than_nvmrcs_and_names_the_tag_to_pin() {
        let pin = node_pin("node:26.13.0-trixie");
        let refused = node_image_of(&[
            (".nvmrc", "26.14.0\n"),
            (NODE_IMAGE, &pin),
            PACKAGE,
            E2E,
            TOOLS,
        ]);
        assert_eq!(
            refused,
            Err(
                "tests/real/node-image pins node:26.13.0-trixie, but .nvmrc pins 26.14.0: pin \
                 node:26.14.0-trixie by its index digest"
                    .to_owned()
            )
        );
        for named in [
            "node:26.13.0",
            "node:26.13.0-bookworm",
            "node:26.13-trixie",
            "26.13.0",
        ] {
            let pin = node_pin(named);
            let refused = node_image_of(&[NVMRC, (NODE_IMAGE, &pin), PACKAGE, E2E, TOOLS]);
            assert!(
                refused
                    .as_ref()
                    .is_err_and(|why| why.contains(", but .nvmrc pins 26.13.0: ")),
                "{named}: {refused:?}"
            );
        }
    }

    #[test]
    fn refuses_a_node_image_pinned_by_its_tag_alone() {
        for pin in ["node:26.13.0-trixie", "node:26.13.0-trixie\n"] {
            let refused = node_image_of(&[NVMRC, (NODE_IMAGE, pin), PACKAGE, E2E, TOOLS]);
            assert_eq!(
                refused,
                Err(
                    "tests/real/node-image pins node:26.13.0-trixie by no digest: pin \
                     node:26.13.0-trixie by its index digest, as \
                     node:26.13.0-trixie@sha256:<digest>"
                        .to_owned()
                ),
                "{pin:?}"
            );
        }
    }

    #[test]
    fn refuses_a_node_image_whose_digest_is_no_sha256_of_64_lowercase_hex_digits() {
        let digests = [
            String::new(),
            "sha256:".to_owned(),
            DIGEST.to_owned(),
            format!("sha512:{DIGEST}"),
            format!("sha256:{}", DIGEST.get(1..).unwrap()),
            format!("sha256:{DIGEST}0"),
            format!("sha256:{}", DIGEST.to_uppercase()),
            format!("sha256:g{}", DIGEST.get(1..).unwrap()),
            format!("sha256:{DIGEST}\nRUN true"),
            format!("sha256:{DIGEST}@sha256:{DIGEST}"),
        ];
        for digest in digests {
            let pin = format!("node:26.13.0-trixie@{digest}");
            let refused = node_image_of(&[NVMRC, (NODE_IMAGE, &pin), PACKAGE, E2E, TOOLS]);
            assert_eq!(
                refused,
                Err(format!(
                    "tests/real/node-image pins node:26.13.0-trixie by {digest:?}, which is no \
                     sha256 digest of 64 lowercase hex digits: pin node:26.13.0-trixie by its \
                     index digest"
                )),
                "{digest:?}"
            );
        }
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
    const DIGEST: &str = "7cac8c49096be811e6fd4b965ace0998580f863837b09ad882cc236c461ac48a";
    const NODE: (&str, &str) = (
        NODE_IMAGE,
        "node:26.13.0-trixie@sha256:7cac8c49096be811e6fd4b965ace0998580f863837b09ad882cc236c461ac48a\n",
    );
    const PACKAGE: (&str, &str) = ("package.json", r#"{"packageManager": "pnpm@12.16.1"}"#);
    const E2E: (&str, &str) = (
        "tests/e2e/package.json",
        r#"{"devDependencies": {"@playwright/test": "1.64.1"}}"#,
    );

    #[test]
    fn builds_the_image_on_the_repositorys_own_node_pnpm_playwright_and_rust_tool_pins() {
        let pinned = pins(repo(&[NVMRC, NODE, PACKAGE, E2E, TOOLS])).unwrap();
        let expected = [
            ("NODE_IMAGE", NODE.1.trim()),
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
                NODE,
                ("package.json", r#"{"packageManager": "npm@10"}"#),
                E2E,
                TOOLS,
            ],
            vec![NVMRC, NODE, ("package.json", "{}"), E2E, TOOLS],
            vec![
                NVMRC,
                NODE,
                PACKAGE,
                ("tests/e2e/package.json", "{}"),
                TOOLS,
            ],
            vec![
                NVMRC,
                NODE,
                PACKAGE,
                E2E,
                (RUST_TOOLS, r#"{"cargo-nextest": "1"}"#),
            ],
            vec![NVMRC, NODE, PACKAGE, E2E],
            vec![NODE, PACKAGE, E2E, TOOLS],
            vec![NVMRC, PACKAGE, E2E, TOOLS],
            vec![NVMRC, NODE, ("package.json", "{"), E2E, TOOLS],
        ];
        for files in unpinned {
            assert!(pins(repo(&files)).is_err(), "{files:?}");
        }
    }
}
