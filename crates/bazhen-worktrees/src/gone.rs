//! Whether a worktree can go without losing anything, and taking it away.

use std::ffi::OsString;
use std::io::{ErrorKind, Read as _};
use std::path::Path;
use std::pin::pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::task::{Context, Poll, Waker};

use bazhen_fs_trust::open_beneath;

use super::base::{commits, reason};
use super::claim::{Claim, going};
use super::included::{NAMES, list};
use super::{ASK, Error, Git, HALF_MADE, Owner, Plain, entry, failed, word};

/// How many commits of the main branch are looked at for one that took in all of a branch.
const LOOKED_AT: usize = 1000;

/// Counts the looks at an origin, as two at once don't share a ref.
static LOOKS: AtomicU64 = AtomicU64::new(0);

/// A worktree that was made for a task, by where it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// The folder all of them are in, by its real path.
    pub root: String,
    /// What it was made for, its branch's name too.
    pub name: String,
    /// Its folder below that one.
    pub folder: String,
}

/// The main branch of a repository, as far as it is known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Main {
    /// Its commits: `origin`'s, and the local branch's.
    commits: Vec<String>,
    /// What it is called.
    named: String,
    /// Why `origin` couldn't be asked, where it couldn't.
    unasked: Option<String>,
}

/// What git says of a worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Standing {
    /// Its repository's main worktree.
    pub main: String,
    /// The branch checked out there, or none.
    pub branch: Option<String>,
    /// Why it can't go, each a sentence without its full stop; empty where it can.
    pub keeps: Vec<String>,
}

impl Place {
    #[must_use]
    pub fn checkout(&self) -> String {
        format!("{}/{}/{}", self.root, self.name, self.folder)
    }

    /// The place whose checkout is `checkout`.
    fn of(checkout: &str) -> Option<Self> {
        let (above, folder) = checkout.rsplit_once('/')?;
        let (root, name) = above.rsplit_once('/')?;
        Some(Self {
            root: root.to_owned(),
            name: name.to_owned(),
            folder: folder.to_owned(),
        })
    }

    /// Every place there is in `root`, by name.
    #[must_use]
    pub fn all(root: &str) -> Vec<Self> {
        let folders = |at: &Path| {
            let held = std::fs::read_dir(at).into_iter().flatten().flatten();
            let folders = held.filter(|held| held.file_type().is_ok_and(|kind| kind.is_dir()));
            let mut names: Vec<_> = folders
                .filter_map(|held| held.file_name().into_string().ok())
                .collect();
            names.sort();
            names
        };
        let of = |name: String| {
            let held = folders(&Path::new(root).join(&name));
            held.into_iter().map(move |folder| Self {
                root: root.to_owned(),
                name: name.clone(),
                folder,
            })
        };
        folders(Path::new(root)).into_iter().flat_map(of).collect()
    }
}

impl Git {
    /// The main branch of the repository `owner`, asked of its origin.
    ///
    /// # Errors
    ///
    /// [`Error::Git`].
    pub async fn main_branch(&self, owner: &Owner) -> Result<Main, Error> {
        let shared = owner.shared.as_str();
        let remotes = self.git(shared, &["remote"], ASK).await?;
        if !remotes.lines().any(|remote| remote == "origin") {
            let listed = self.listed(shared).await?;
            let head = listed.lines().find_map(|line| line.strip_prefix("HEAD "));
            return Ok(Main {
                commits: head.into_iter().map(str::to_owned).collect(),
                named: "the repository's main folder".to_owned(),
                unasked: None,
            });
        }
        let named = self.origins_name(shared).await?;
        let look = LOOKS.fetch_add(1, Ordering::Relaxed);
        let into = format!("refs/bazhen/look/{}-{look}", std::process::id());
        let (origins, unasked) = match self.origins_now(shared, &into).await {
            Ok(commit) => (Some(commit), None),
            Err(failed) => {
                let known = format!("refs/remotes/origin/{named}");
                let known = self.tip(shared, &known).await?;
                (known, Some(reason(&failed.to_string())))
            }
        };
        let local = self.tip(shared, &format!("refs/heads/{named}")).await?;
        Ok(Main {
            commits: origins.into_iter().chain(local).collect(),
            named: match named.as_str() {
                "" => "origin's main branch".to_owned(),
                named => named.to_owned(),
            },
            unasked,
        })
    }

    /// What git says of the worktree at `place`, in the repository `owner` with the main branch
    /// `main`.
    ///
    /// # Errors
    ///
    /// [`Error::Git`], and [`Error::NotAWorktree`] for a folder git doesn't list.
    pub async fn standing(
        &self,
        place: &Place,
        owner: &Owner,
        main: &Main,
    ) -> Result<Standing, Error> {
        let checkout = place.checkout();
        let listed = self.listed(&owner.shared).await?;
        let folder = listed
            .lines()
            .find_map(|line| line.strip_prefix("worktree "));
        let folder = folder.unwrap_or_default().to_owned();
        let Some(entry) = entry(&listed, &checkout) else {
            return Err(Error::NotAWorktree(checkout, folder));
        };
        let after = |word: &str| entry.lines().find_map(|line| line.strip_prefix(word));
        let mut standing = Standing {
            main: folder,
            branch: after("branch refs/heads/").map(str::to_owned),
            keeps: Vec::new(),
        };
        let keeps = &mut standing.keeps;
        if entry.lines().any(|line| line == HALF_MADE) {
            keeps.push("it was never made to the end".to_owned());
            return Ok(standing);
        }
        if entry.lines().any(|line| line.starts_with("locked")) {
            keeps.push("git has it locked".to_owned());
        }
        if self.has_submodule(&checkout).await? {
            keeps.push("a submodule is checked out in it".to_owned());
        }
        keeps.extend(self.changed(&checkout).await?);
        keeps.extend(self.differs(&standing.main, &checkout).await?);
        let own = self.tip(&owner.shared, &branch(place)).await?;
        let head = after("HEAD ").map(str::to_owned);
        let mut looked = Vec::new();
        let at = [(own, place.name.as_str()), (head, "what is checked out")];
        for (commit, what) in at {
            let Some(commit) = commit.filter(|commit| !looked.contains(commit)) else {
                continue;
            };
            keeps.extend(self.not_in(&owner.shared, main, &commit, what).await?);
            looked.push(commit);
        }
        Ok(standing)
    }

    /// Takes the worktree at `place` away, with its branch, if nothing of it would be lost, or,
    /// `forced`, whatever is in it. `free` says whether anybody is in there, once no start can go
    /// there any more. It answers what is gone and what isn't.
    ///
    /// # Errors
    ///
    /// [`Error::Kept`] with why it stays, and [`Error`].
    pub async fn remove(
        &self,
        place: &Place,
        owner: &Owner,
        forced: bool,
        free: impl Future<Output = Result<(), String>> + Send,
    ) -> Result<String, Error> {
        let checkout = place.checkout();
        let folder = format!("{}/{}", place.root, place.name);
        // The claim keeps others from making it anew, and its own folder those who would join it.
        let claimed = Claim::of(Path::new(&folder)).and_then(|claim| {
            let going = going(Path::new(&checkout))?;
            Ok(claim.zip(going))
        });
        let (_claim, going) = match claimed {
            Ok(Some(claimed)) => claimed,
            Ok(None) => return Err(Error::Busy(checkout)),
            Err(source) => return Err(Error::Folder { folder, source }),
        };
        let kept = |why| Error::Kept(checkout.clone(), why);
        free.await.map_err(kept)?;
        let main = self.main_branch(owner).await?;
        if !forced {
            let standing = self.standing(place, owner, &main).await?;
            if !standing.keeps.is_empty() {
                return Err(kept(standing.keeps.join("; ")));
            }
        }
        // Without its force git refuses one with changes, which may be newer than the look.
        let force: &[&str] = if forced { &["--force"] } else { &[] };
        let args = [&["worktree", "remove"], force, &["--", &checkout]].concat();
        self.changes(&owner.shared, &args, &going).await?;
        let (name, own) = (&place.name, branch(place));
        let Some(tip) = self.tip(&owner.shared, &own).await? else {
            return Ok(format!("Removed {checkout}."));
        };
        if let Some(why) = self.not_in(&owner.shared, &main, &tip, name).await? {
            return Ok(format!(
                "Removed {checkout}. Its branch {name} stays: {why}. To delete that too, run: git \
                 -C {} branch -D {}",
                word(&owner.shared),
                word(name)
            ));
        }
        let args = ["update-ref", "-d", &own, &tip];
        self.git(&owner.shared, &args, ASK).await?;
        Ok(format!("Removed {checkout} and its branch {name}."))
    }

    /// Whether a repository of its own is checked out in `checkout` in a submodule's place.
    async fn has_submodule(&self, checkout: &str) -> Result<bool, Error> {
        let args = ["ls-files", "--stage", "-z"];
        let out = self.output(checkout, &args, "", ASK).await?;
        if out.code != Some(0) {
            return Err(failed(&args, out.stderr.trim_end().to_owned()));
        }
        Ok(out.stdout.split_terminator('\0').any(|file| {
            file.starts_with("160000 ")
                && file.split_once('\t').is_some_and(|(_, path)| {
                    let inside = Path::new(checkout).join(path).join(".git");
                    inside.symlink_metadata().is_ok()
                })
        }))
    }

    /// What is changed in `checkout` and in no commit.
    async fn changed(&self, checkout: &str) -> Result<Option<String>, Error> {
        // A submodule's own state is asked of it by a git that runs in it, with its settings.
        let args = [
            "status",
            "--porcelain",
            "--no-renames",
            "--untracked-files=normal",
            "--ignore-submodules=all",
            "-z",
        ];
        let changed = self.git(checkout, &args, ASK).await?;
        Ok(match changed.split_terminator('\0').count() {
            0 => None,
            1 => Some("1 change in it isn't committed".to_owned()),
            files => Some(format!("{files} changes in it aren't committed")),
        })
    }

    /// The files `.worktreeinclude` names that aren't in `main` as they are in `checkout`.
    async fn differs(&self, main: &str, checkout: &str) -> Result<Option<String>, Error> {
        let names = Path::new(main).join(NAMES);
        if !names.is_file() {
            return Ok(None);
        }
        let files = self.named(&names.to_string_lossy(), checkout).await?;
        if files.is_empty() {
            return Ok(None);
        }
        let (from, to) = (main.to_owned(), checkout.to_owned());
        let (tell, told) = mpsc::channel();
        (self.aside)(Box::new(move || {
            let (from, to) = (Path::new(&from), Path::new(&to));
            for file in files {
                if !same(from, to, Path::new(&file)).unwrap_or(false) {
                    let _ = tell.send(file);
                }
            }
        }))
        .await;
        let other: Vec<_> = told.try_iter().collect();
        Ok((!other.is_empty()).then(|| {
            format!(
                "not the same as in {main}, and ignored by git: {}",
                list(&other)
            )
        }))
    }

    /// What `main` doesn't have of `commit`, called `what`.
    async fn not_in(
        &self,
        shared: &str,
        main: &Main,
        commit: &str,
        what: &str,
    ) -> Result<Option<String>, Error> {
        for all in &main.commits {
            if self.holds(shared, all, commit).await? || self.took_in(shared, all, commit).await? {
                return Ok(None);
            }
        }
        let mut args = vec!["rev-list", "--count", commit, "--not"];
        args.extend(main.commits.iter().map(String::as_str));
        args.push("--");
        let more = self.git(shared, &args, ASK).await?;
        let mut said = format!("{} doesn't have {} of {what}", main.named, commits(&more));
        if let Some(why) = &main.unasked {
            said = format!("{said}, as far as is known: origin couldn't be asked: {why}");
        }
        Ok(Some(said))
    }

    /// Whether a commit of `all` that `part` doesn't have holds every change `part` makes, as one
    /// does that a pull request was squashed into. A later one may change the same lines again, so
    /// each is asked.
    async fn took_in(&self, shared: &str, all: &str, part: &str) -> Result<bool, Error> {
        let args = ["merge-base", all, part];
        let base = self.output(shared, &args, "", ASK).await?;
        // They have nothing in common.
        if base.code != Some(0) {
            return Ok(false);
        }
        let base = base.stdout.trim_end();
        let args = ["diff-tree", "-r", "--name-only", "--no-renames", "-z"];
        let files = [&args[..], &[base, part]].concat();
        let files = self.git(shared, &files, ASK).await?;
        // The list of files for `rev-list` has one a line.
        if files.is_empty() || files.contains('\n') {
            return Ok(false);
        }
        let files = files.trim_end_matches('\0').replace('\0', "\n");
        let asked = format!("{all}\n^{base}\n--\n{files}\n");
        let most = format!("--max-count={LOOKED_AT}");
        let args = ["--literal-pathspecs", "rev-list", &most, "--stdin"];
        let found = self.output(shared, &args, &asked, ASK).await?;
        if found.code != Some(0) {
            return Err(failed(&args[1..], found.stderr.trim_end().to_owned()));
        }
        for commit in found.stdout.lines() {
            let args = ["merge-tree", "--write-tree", commit, part];
            let merged = self.output(shared, &args, "", ASK).await?;
            if merged.code != Some(0) {
                continue;
            }
            let tree = ["rev-parse", "--verify", &format!("{commit}^{{tree}}")];
            if self.git(shared, &tree, ASK).await? == merged.stdout.trim_end() {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// Takes the worktree `checkout` away, as [`Git::remove`] does, by this process's own git with the
/// environment `env`, holding the caller's thread.
///
/// # Errors
///
/// [`Error::Kept`] with why it stays, and [`Error`].
pub fn remove_here(
    env: impl IntoIterator<Item = (OsString, OsString)>,
    checkout: &str,
    forced: bool,
    free: impl FnOnce() -> Result<(), String> + Send,
) -> Result<String, Error> {
    let nowhere = |source| Error::Folder {
        folder: checkout.to_owned(),
        source,
    };
    let place = Place::of(checkout).ok_or_else(|| nowhere(ErrorKind::InvalidInput.into()))?;
    let owner = Owner::of(Path::new(checkout)).map_err(nowhere)?;
    let git = Git::new(Arc::new(Plain::new(env)), |work| {
        work();
        Box::pin(std::future::ready(()))
    });
    let removed = git.remove(&place, &owner, forced, async { free() });
    match pin!(removed).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(removed) => removed,
        // Nothing above waits.
        Poll::Pending => Err(nowhere(ErrorKind::WouldBlock.into())),
    }
}

/// The whole name of the branch made for the worktree at `place`.
fn branch(place: &Place) -> String {
    format!("refs/heads/{}", place.name)
}

/// Whether the regular file `below` is there in both folders with the same bytes. A link in the
/// way of either makes them differ.
fn same(one: &Path, other: &Path, below: &Path) -> std::io::Result<bool> {
    let mut files = [open_beneath(one, below)?, open_beneath(other, below)?];
    let [here, there] = [files[0].metadata()?, files[1].metadata()?];
    if !here.is_file() || !there.is_file() || here.len() != there.len() {
        return Ok(false);
    }
    let [here, there] = &mut files;
    let (mut left, mut right) = (vec![0; 64 << 10], vec![0; 64 << 10]);
    loop {
        let read = match here.read(&mut left) {
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            read => read?,
        };
        if read == 0 {
            return Ok(there.read(&mut right)? == 0);
        }
        let (Some(left), Some(right)) = (left.get(..read), right.get_mut(..read)) else {
            return Ok(false);
        };
        there.read_exact(right)?;
        if left != right {
            return Ok(false);
        }
    }
}
