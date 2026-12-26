//! What changed in a checkout since its branch began, committed or not, new files too.
//!
//! Git reads it in a git folder made for the one look: it has settings of its own, the
//! repository's objects and a copy of its index. So git runs with the repository's own programs
//! off, and nothing of the repository is written.

use std::fmt::Write as _;
use std::fs::File;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use bazhen_fs_trust::open_beneath;

use super::{ASK, Error, Git, KEEP, SET, called, failed};

/// How long git may take to look through all the files of a large repository.
const LOOK: Duration = Duration::from_secs(30);

/// The most text shown of one file, in bytes.
const ONE: usize = 256 << 10;

/// The most text shown of all of them.
const ALL: usize = 1 << 20;

/// A file with more changed lines than this is left out where git's answer is too long.
const LINES: u64 = 5000;

/// The settings that say what a file's bytes are to git, and which files it passes over.
const TAKEN: &str =
    r"^core\.(autocrlf|eol|excludesfile|filemode|ignorecase|precomposeunicode|symlinks)$";

/// What git reads no settings from beside its folder's.
const ALONE: [&str; 3] = [
    "GIT_CONFIG_GLOBAL=/dev/null",
    "GIT_CONFIG_NOSYSTEM=1",
    "GIT_ATTR_NOSYSTEM=1",
];

/// Counts the looks, as each has a folder of its own.
static LOOKS: AtomicU64 = AtomicU64::new(0);

/// A checkout of a repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checkout {
    /// Its topmost folder.
    pub folder: String,
    /// What its repository is called.
    pub name: String,
    own: PathBuf,
    shared: PathBuf,
    format: String,
}

/// A file that changed.
#[derive(Clone, PartialEq, Eq)]
pub struct Changed {
    pub path: String,
    pub how: How,
    /// The lines added and removed, or none for one that isn't text.
    pub lines: Option<(u64, u64)>,
    /// Its part of git's diff, or none where it is too large to show, or isn't text.
    pub text: Option<String>,
}

/// Shows how long the text is, never what it says.
impl std::fmt::Debug for Changed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Changed")
            .field("path", &self.path)
            .field("how", &self.how)
            .field("lines", &self.lines)
            .field("text", &self.text.as_ref().map(String::len))
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum How {
    Added,
    Deleted,
    Modified,
    /// With the path it had.
    Renamed(String),
}

/// The git folder of one look, which goes with it.
struct Own(PathBuf);

impl Drop for Own {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Git {
    /// The checkout the folder `at` is in, or none for a folder in none.
    ///
    /// # Errors
    ///
    /// [`Error::Git`].
    pub async fn checkout(&self, at: &str) -> Result<Option<Checkout>, Error> {
        let Some(main) = self.main_of(at).await? else {
            return Ok(None);
        };
        let args = [
            "rev-parse",
            "--path-format=absolute",
            "--show-toplevel",
            "--absolute-git-dir",
            "--git-common-dir",
            "--show-object-format",
        ];
        let said = self.git(at, &args, ASK).await?;
        let mut said = said.lines();
        let (Some(folder), Some(own), Some(shared), Some(format)) =
            (said.next(), said.next(), said.next(), said.next())
        else {
            return Err(unread());
        };
        let url = ["config", "--get", "remote.origin.url"];
        let url = self.output(at, &url, "", ASK).await?.stdout;
        Ok(Some(Checkout {
            folder: folder.to_owned(),
            name: called(&url, &main),
            own: own.into(),
            shared: shared.into(),
            format: format.to_owned(),
        }))
    }

    /// What changed in `checkout` since its branch began, by path. `scratch` is a folder of the
    /// caller's alone, which the look's own folder is made in.
    ///
    /// # Errors
    ///
    /// [`Error::Git`], and [`Error::Folder`] for one that can't be made.
    pub async fn diff(&self, checkout: &Checkout, scratch: &Path) -> Result<Vec<Changed>, Error> {
        let since = self.since(&checkout.folder).await?;
        let taken = self.taken(&checkout.folder).await?;
        let own = self.own(checkout, scratch).await?;
        let git = own.words(checkout, &taken);
        self.with_new(&git, checkout, &since).await?;
        let args = [
            "diff",
            "--raw",
            "--numstat",
            "-z",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--find-renames",
            "--ignore-submodules=dirty",
            "--diff-filter=u",
        ];
        let whole = [&args[..], &["--patch", &since, "--"]].concat();
        if let Ok(said) = self.own_git(&git, &whole, "").await {
            return shown(&said);
        }
        // Too much, most likely: once more without the text of the largest files.
        let counted = [&args[..], &[&since, "--"]].concat();
        let mut files = shown(&self.own_git(&git, &counted, "").await?)?;
        own.leave_out(&checkout.folder, &files)?;
        if let Ok(said) = self.own_git(&git, &whole, "").await {
            let texts = shown(&said)?;
            for file in &mut files {
                let its = texts.iter().find(|its| its.path == file.path);
                file.text = its
                    .filter(|its| its.lines.is_some())
                    .and_then(|its| its.text.clone());
            }
        }
        Ok(files)
    }

    /// The commit the work in `at` began from: the newer of where it left `origin`'s main branch, as
    /// last fetched, and where its own branch was made. With neither, the one checked out.
    async fn since(&self, at: &str) -> Result<String, Error> {
        let head = ["rev-parse", "--verify", "--quiet", "HEAD^{commit}"];
        let head = self.output(at, &head, "", ASK).await?;
        let head = head.stdout.trim().to_owned();
        if head.is_empty() {
            // No commit yet, so all there is is new.
            let nothing = ["hash-object", "-t", "tree", "--stdin"];
            return self.git(at, &nothing, ASK).await;
        }
        let mut began = vec!["refs/remotes/origin/HEAD".to_owned()];
        let on = self.git(at, &["branch", "--show-current"], ASK).await?;
        if !on.is_empty() {
            began.extend(self.made_at(at, &on).await);
        }
        let mut nearest: Option<(u64, String)> = None;
        for from in began {
            let Ok(fork) = self.git(at, &["merge-base", "HEAD", &from], ASK).await else {
                continue;
            };
            let after = ["rev-list", "--count", &format!("{fork}..HEAD"), "--"];
            let after = self.git(at, &after, ASK).await?;
            let after = after.parse().map_err(|_| unread())?;
            if nearest.as_ref().is_none_or(|(least, _)| after < *least) {
                nearest = Some((after, fork));
            }
        }
        Ok(nearest.map_or(head, |(_, fork)| fork))
    }

    /// The commit `branch` was made at, or none where git doesn't know, or where it began with the
    /// repository.
    async fn made_at(&self, at: &str, branch: &str) -> Option<String> {
        let branch = format!("refs/heads/{branch}");
        let args = [
            "log",
            "--walk-reflogs",
            "--no-show-signature",
            "--format=%gs%x09%H",
            &branch,
            "--",
        ];
        let said = self.git(at, &args, ASK).await.ok()?;
        // No reason is given for one that Bazhen made.
        let (why, commit) = said.lines().last()?.rsplit_once('\t')?;
        let first = why.starts_with("commit (initial)") || why.starts_with("clone:");
        (!first).then(|| commit.to_owned())
    }

    /// The settings of `at` in [`TAKEN`], each as git's `-c` takes it.
    async fn taken(&self, at: &str) -> Result<Vec<String>, Error> {
        let args = ["config", "--null", "--get-regexp", TAKEN];
        let said = self.output(at, &args, "", ASK).await?.stdout;
        let settings = said.split_terminator('\0');
        Ok(settings
            .map(|setting| setting.replacen('\n', "=", 1))
            .collect())
    }

    async fn own(&self, checkout: &Checkout, scratch: &Path) -> Result<Own, Error> {
        let look = LOOKS.fetch_add(1, Ordering::Relaxed);
        let folder = scratch.join(format!("{}-{look}", std::process::id()));
        let made = Arc::new(Mutex::new(None));
        let (into, of) = (Arc::clone(&made), checkout.clone());
        let at = folder.clone();
        (self.aside)(Box::new(move || {
            let own = Own(at);
            let filled = own.fill(&of).map(|()| own);
            *into.lock().unwrap_or_else(PoisonError::into_inner) = Some(filled);
        }))
        .await;
        let made = made.lock().unwrap_or_else(PoisonError::into_inner).take();
        made.unwrap_or_else(|| Err(std::io::Error::other("it was cut off")))
            .map_err(|source| Error::Folder {
                folder: folder.to_string_lossy().into_owned(),
                source,
            })
    }

    /// Puts the new files that aren't ignored into the look's index, so one diff has them too.
    async fn with_new(&self, git: &[String], checkout: &Checkout, any: &str) -> Result<(), Error> {
        let ignored = checkout.shared.join("info/exclude");
        let ignored = format!("--exclude-from={}", ignored.to_string_lossy());
        let mut list = vec!["ls-files", "-z", "--others", "--exclude-standard"];
        if Path::new(ignored.trim_start_matches("--exclude-from=")).is_file() {
            list.push(&ignored);
        }
        let new = self.own_git(git, &list, "").await?;
        let mut entries = String::new();
        // A name that ends in a slash is another repository's folder. One that isn't UTF-8 can't be
        // given back to git.
        let named = |name: &&str| !name.ends_with('/') && !name.contains('\u{fffd}');
        for name in new.split_terminator('\0').filter(named) {
            // Git looks at the file itself, never at the object said here, as nothing is known of
            // the file's times.
            let _ = write!(entries, "100644 {any}\t{name}\0");
        }
        if !entries.is_empty() {
            let put = ["update-index", "-z", "--index-info"];
            self.own_git(git, &put, &entries).await?;
        }
        Ok(())
    }

    async fn own_git(&self, git: &[String], args: &[&str], input: &str) -> Result<String, Error> {
        let words = git.iter().cloned();
        let words: Vec<_> = words
            .chain(args.iter().map(|&arg| arg.to_owned()))
            .collect();
        let ran = self.run.run_fed(&words, input, KEEP, LOOK).await;
        let out = ran.map_err(|err| failed(args, err.message))?;
        if out.code == Some(0) {
            Ok(out.stdout)
        } else {
            Err(failed(args, out.stderr.trim_end().to_owned()))
        }
    }
}

impl Own {
    fn fill(&self, checkout: &Checkout) -> std::io::Result<()> {
        use std::os::unix::fs::DirBuilderExt as _;
        let mut folder = std::fs::DirBuilder::new();
        folder.recursive(true).mode(0o700);
        for below in ["refs", "info", "objects/info"] {
            folder.create(self.0.join(below))?;
        }
        let objects = checkout.shared.join("objects");
        let objects = format!("{}\n", objects.to_string_lossy());
        std::fs::write(self.0.join("objects/info/alternates"), objects)?;
        std::fs::write(self.0.join("HEAD"), "ref: refs/heads/none\n")?;
        let settings = format!(
            "[core]\nrepositoryformatversion = 1\nbare = false\n[extensions]\nobjectformat = {}\n",
            checkout.format
        );
        std::fs::write(self.0.join("config"), settings)?;
        match open_beneath(&checkout.own, Path::new("index")) {
            Ok(index) => {
                let known = index.metadata()?;
                if !known.is_file() {
                    return Err(std::io::Error::other("the repository's index is no file"));
                }
                let mut copy = File::create(self.0.join("index"))?;
                std::io::copy(&mut &index, &mut copy)?;
                // Git reads a file again that is as new as the index, as one edited in the second it
                // was added can look the same. By a newer copy's time it would pass over that edit.
                copy.set_modified(known.modified()?)
            }
            // As in a repository where nothing was ever added.
            Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
            Err(err) => Err(err),
        }
    }

    /// The words that begin each run of git in this folder, on the files of `checkout`.
    fn words(&self, checkout: &Checkout, taken: &[String]) -> Vec<String> {
        let mut words = vec!["env".to_owned()];
        words.extend(SET.map(|(name, value)| format!("{name}={value}")));
        words.extend(ALONE.map(str::to_owned));
        words.extend(["git", "-C", &checkout.folder].map(str::to_owned));
        words.push(format!("--git-dir={}", self.0.to_string_lossy()));
        words.push(format!("--work-tree={}", checkout.folder));
        for setting in taken {
            words.extend(["-c".to_owned(), setting.clone()]);
        }
        words.extend(
            [
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "core.fsmonitor=false",
            ]
            .map(str::to_owned),
        );
        words
    }

    /// Has git say nothing of the text of those of `files` that are large.
    fn leave_out(&self, folder: &str, files: &[Changed]) -> Result<(), Error> {
        let mut said = String::new();
        for file in files {
            let size = Path::new(folder).join(&file.path).symlink_metadata();
            let large = size.is_ok_and(|size| size.len() > ONE as u64);
            let many = file.lines.is_some_and(|(more, less)| more + less > LINES);
            if large || many {
                let _ = writeln!(said, "\"/{}\" -diff", pattern(&file.path));
            }
        }
        let at = self.0.join("info/attributes");
        std::fs::write(&at, said).map_err(|source| Error::Folder {
            folder: at.to_string_lossy().into_owned(),
            source,
        })
    }
}

/// `path` as a quoted pattern of git's attributes that only it matches.
fn pattern(path: &str) -> String {
    let mut pattern = String::new();
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"/._-".contains(&byte) {
            pattern.push(char::from(byte));
            continue;
        }
        if b"*?[\\".contains(&byte) {
            pattern.push_str(r"\\");
        }
        let _ = write!(pattern, "\\{byte:03o}");
    }
    pattern
}

fn unread() -> Error {
    failed(&["diff"], "its answer couldn't be read".to_owned())
}

/// The files in git's answer `said`: each file's state, then each one's lines, then the text of all.
pub(crate) fn shown(said: &str) -> Result<Vec<Changed>, Error> {
    let mut rest = said;
    let mut next = || {
        let (word, after) = rest.split_once('\0')?;
        rest = after;
        Some(word)
    };
    let mut files = Vec::new();
    let mut sections = Vec::new();
    let mut word = next();
    while let Some(state) = word.filter(|word| word.starts_with(':')) {
        let state = state.rsplit(' ').next().unwrap_or_default();
        let path = next().ok_or_else(unread)?.to_owned();
        let (path, how) = match state.as_bytes().first() {
            Some(b'A') => (path, How::Added),
            Some(b'D') => (path, How::Deleted),
            Some(b'R' | b'C') => (next().ok_or_else(unread)?.to_owned(), How::Renamed(path)),
            _ => (path, How::Modified),
        };
        files.push(Changed {
            path,
            how,
            lines: None,
            text: None,
        });
        // One that is no longer the same kind of file is told as gone and new.
        sections.push(if state == "T" { 2 } else { 1 });
        word = next();
    }
    for file in &mut files {
        let mut counted = word.ok_or_else(unread)?.splitn(3, '\t');
        let (more, less) = (counted.next(), counted.next());
        file.lines = more
            .and_then(|more| more.parse().ok())
            .zip(less.and_then(|less| less.parse().ok()));
        if counted.next().ok_or_else(unread)?.is_empty() {
            // A renamed one's two paths follow.
            next().and_then(|_| next()).ok_or_else(unread)?;
        }
        word = next();
    }
    let texts = split(rest);
    // Counted alone, there is no text. Else a part too few or too many would put one file's text
    // under another's name.
    let whole = rest.is_empty() || texts.len() == sections.iter().sum::<usize>();
    if !whole || (files.is_empty() && !said.is_empty()) {
        return Err(unread());
    }
    let mut texts = texts.into_iter();
    let mut left = ALL;
    for (file, sections) in files.iter_mut().zip(sections) {
        let text: String = texts.by_ref().take(sections).collect();
        if file.lines.is_some() && !text.is_empty() && text.len() <= ONE.min(left) {
            left -= text.len();
            file.text = Some(text);
        }
    }
    Ok(files)
}

/// Each file's part of the diff `text`.
fn split(text: &str) -> Vec<&str> {
    const BEGINS: &str = "diff --git ";
    let mut parts = Vec::new();
    let mut rest = text;
    while let Some(after) = rest.strip_prefix(BEGINS) {
        // A line of a file has a sign before it, so only the next file's begins so.
        let end = after
            .find("\ndiff --git ")
            .map_or(rest.len(), |at| BEGINS.len() + at + 1);
        let Some((part, others)) = rest.split_at_checked(end) else {
            break;
        };
        parts.push(part);
        rest = others;
    }
    parts
}
