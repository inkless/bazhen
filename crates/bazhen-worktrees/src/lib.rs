//! Git worktrees, each on a branch of its own in a folder made for it. Git runs through a
//! [`RunPort`], which may end one that hangs: what that left half made is taken away again.

use std::ffi::OsString;
use std::fs::File;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use bazhen_harness::{BoxFuture, Output, RunError, RunPort};

mod base;
mod claim;
mod diff;
mod gone;
mod included;
mod leftover;
mod plain;
mod record;
mod settings;
mod taken;
#[cfg(test)]
mod tests;
mod unfinished;

use claim::Claim;
pub use diff::{Changed, Checkout, How};
pub use gone::{Main, Place, Standing, by_hand};
pub use plain::{Plain, to_its_end};
use record::{Made, short, whole};
pub use settings::Owner;

/// How long git may take to say something of a repository it has at hand.
const ASK: Duration = Duration::from_secs(10);

/// The most git may print in answer to one question.
const KEEP: usize = 4 << 20;

/// What git says of a worktree whose `worktree add` never came to its end, or whose files that git
/// ignores weren't all copied after it.
const HALF_MADE: &str = "locked initializing";

/// Has `worktree add` leave a worktree with the mark [`HALF_MADE`], which it else takes off itself.
const MARKED: [&str; 3] = ["--lock", "--reason", "initializing"];

/// How long the slow steps may take.
#[derive(Debug, Clone, Copy)]
struct Limits {
    fetch: Duration,
    check_out: Duration,
}

const LIMITS: Limits = Limits {
    fetch: Duration::from_secs(30),
    check_out: Duration::from_mins(10),
};

/// What is in a worktree's place, with git's list of its repository's.
enum Found {
    /// The worktree, and what there is to say of it.
    There(String),
    HalfMade(String),
    Nothing(String),
}

/// Why there is no worktree to start in.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("git {verb} failed: {why}")]
    Git { verb: String, why: String },
    #[error("the folder {folder} couldn't be made: {source}")]
    Folder {
        folder: String,
        #[source]
        source: std::io::Error,
    },
    #[error("{0} is being made now: try again once it is there")]
    Making(String),
    #[error("{0} is being made or removed now: try again once that is done")]
    Busy(String),
    #[error("copying the files .worktreeinclude names into {0} was cut off: try again")]
    Uncopied(String),
    #[error("{0} stays: {1}")]
    Kept(String, String),
    #[error("an agent worked in {0}, and git was cut off as it checked it out again; run: {1}")]
    HalfMadeAgain(String, String),
    /// Its checkout was done, so it may hold work.
    #[error(
        "making {checkout} was cut off, so files git ignores may be missing or cut short in it, \
         and it stays: {why}; to keep it as it is, run `{keep}`, or to remove it with all that is \
         in it, `{remove}`"
    )]
    Unfinished {
        checkout: String,
        why: String,
        keep: String,
        remove: String,
    },
    #[error(
        "{0} is gone, but its repository still lists it; move it back if it was moved, or if it \
         was deleted, run: {1}"
    )]
    Missing(String, String),
    #[error("a branch {0} is there already, and it isn't known to be a worktree's: rename it")]
    BranchThere(String),
    #[error(
        "the branch {0} can't be made, as there is a branch {1}: rename that one, or change \
         [worktrees] branch in config.toml"
    )]
    InTheWay(String, String),
    #[error("{0} is there already, and no agent was started in it: move it away")]
    NotKnown(String),
    #[error("{0} is in no commit of a git repository, so there is nothing to make a worktree of")]
    NoRepository(String),
    #[error("{0} isn't a worktree of {1}: move it away")]
    NotAWorktree(String, String),
    #[error(
        "{0} is no worktree of {1}, so nothing can start from it: leave --from out if the main \
         branch has its work"
    )]
    Elsewhere(String, String),
    #[error(
        "the worktree has no folder {0}: its branch hasn't, or a sparse checkout leaves it out"
    )]
    NoSubfolder(String),
}

/// The repository a folder is in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    /// Its main worktree.
    pub main: String,
    /// What it is called: the last part of its origin's URL, else its main worktree's folder.
    name: String,
    /// The folder below its worktree's root, empty for the root.
    within: String,
    /// The commit checked out there.
    head: String,
    /// The folder itself.
    asked: String,
}

/// A worktree as it is asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wanted {
    pub source: Source,
    /// The folder all of them are in, by its real path.
    pub root: String,
    /// What it is made for.
    pub name: String,
    /// What its branch is called if one is made: one that has a branch already keeps that.
    pub branch: String,
    /// The name of the one whose commit a new one starts from.
    pub from: Option<String>,
    /// Whether an agent was ever started in it, so a folder in its place is its own.
    pub known: bool,
    /// Whether one ever ran there, so what it holds may be work, and its branch its own.
    pub ran: bool,
}

impl Wanted {
    /// The folder of the worktree's checkout.
    #[must_use]
    pub fn checkout(&self) -> String {
        self.checkout_of(&self.name)
    }

    /// The folder in the checkout that was asked for.
    #[must_use]
    pub fn cwd(&self) -> String {
        match self.source.within.as_str() {
            "" => self.checkout(),
            within => format!("{}/{within}", self.checkout()),
        }
    }

    /// The checkout of the same repository made for `name`.
    #[must_use]
    pub fn checkout_of(&self, name: &str) -> String {
        format!("{}/{name}/{}", self.root, self.source.name)
    }
}

/// What the agent in the worktree `cwd`, just made of the repository at `main` on the new branch
/// `branch`, is told of it, with what it `starts` from, which ends the sentence.
#[must_use]
pub fn told_of_new(cwd: &str, main: &str, branch: &str, starts: &str) -> String {
    format!(
        "The folder {cwd} is a git worktree of {main}, on the new branch {branch}, from {starts}"
    )
}

/// `root` by the path git lists what is in it under, though it needn't be there yet.
#[must_use]
pub fn real(root: &str) -> String {
    let root = Path::new(root);
    root.ancestors()
        .find_map(|above| {
            let below = root.strip_prefix(above).ok()?;
            let above = std::fs::canonicalize(above).ok()?;
            Some(if below.as_os_str().is_empty() {
                above
            } else {
                above.join(below)
            })
        })
        .unwrap_or_else(|| root.to_owned())
        .to_string_lossy()
        .into_owned()
}

/// What git's environment has beside its caller's: words this crate reads, and no question to
/// anybody.
pub const SET: [(&str, &str); 3] = [
    ("LC_ALL", "C"),
    ("GIT_TERMINAL_PROMPT", "0"),
    ("GIT_OPTIONAL_LOCKS", "0"),
];

/// What it has not, as each names another repository than the one git is told, or something of
/// one's: git sets them for what it runs. Of its own list, `git rev-parse --local-env-vars`, this
/// leaves out only those that are settings, as `GIT_CONFIG_COUNT`, which the user may mean.
pub const UNSET: [&str; 12] = [
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
    "GIT_DIR",
    "GIT_GRAFT_FILE",
    "GIT_IMPLICIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_NAMESPACE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_PREFIX",
    "GIT_REPLACE_REF_BASE",
    "GIT_SHALLOW_FILE",
    "GIT_WORK_TREE",
];

/// Runs work that may take long on the disk where it holds nothing up.
pub type Aside = fn(Box<dyn FnOnce() + Send>) -> BoxFuture<'static, ()>;

/// What runs git for the worktrees.
#[derive(Clone)]
pub struct Git {
    run: Arc<dyn RunPort>,
    aside: Aside,
    limits: Limits,
}

impl std::fmt::Debug for Git {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Git").finish_non_exhaustive()
    }
}

impl Git {
    /// Git run by `run`, in an environment with [`SET`] and without [`UNSET`].
    pub fn new(run: Arc<dyn RunPort>, aside: Aside) -> Self {
        Self {
            run,
            aside,
            limits: LIMITS,
        }
    }

    /// The same, with `limit` for a fetch and a checkout.
    #[must_use]
    pub fn within(self, limit: Duration) -> Self {
        Self {
            limits: Limits {
                fetch: limit,
                check_out: limit,
            },
            ..self
        }
    }

    async fn output(
        &self,
        at: &str,
        args: &[&str],
        input: &str,
        limit: Duration,
    ) -> Result<Output, Error> {
        self.run
            .run_fed(&words(at, args), input, KEEP, limit)
            .await
            .map_err(|RunError { message }| failed(args, message))
    }

    async fn git(&self, at: &str, args: &[&str], limit: Duration) -> Result<String, Error> {
        let out = self.output(at, args, "", limit).await?;
        if out.code == Some(0) {
            Ok(out.stdout.trim_end().to_owned())
        } else {
            Err(failed(args, out.stderr.trim_end().to_owned()))
        }
    }

    /// Runs git with `args`, which change the worktrees that `held` is locked for, in `at`. It holds
    /// that too, as it may outlive the daemon.
    async fn changes(&self, at: &str, args: &[&str], held: &File) -> Result<(), Error> {
        let held = held
            .try_clone()
            .map_err(|err| failed(args, err.to_string()))?;
        let words = words(at, args);
        let ran = self.run.run_holding(&words, held, self.limits.check_out);
        let out = ran
            .await
            .map_err(|RunError { message }| failed(args, message))?;
        if out.code == Some(0) {
            Ok(())
        } else {
            Err(failed(args, out.stderr.trim_end().to_owned()))
        }
    }

    /// The main worktree of the repository `cwd` is in, or none for a folder in none.
    ///
    /// # Errors
    ///
    /// [`Error::Git`].
    pub async fn main_of(&self, cwd: &str) -> Result<Option<String>, Error> {
        match self.listed(cwd).await {
            Ok(listed) => Ok(listed
                .lines()
                .next()
                .and_then(|line| line.strip_prefix("worktree "))
                .map(str::to_owned)),
            Err(Error::Git { why, .. }) if why.contains("not a git repository") => Ok(None),
            Err(err) => Err(err),
        }
    }

    /// The repository `cwd` is in, or none where no commit of one has that folder.
    ///
    /// # Errors
    ///
    /// [`Error::Git`].
    pub async fn source(&self, cwd: &str) -> Result<Option<Source>, Error> {
        // The main worktree is listed first.
        let Some(main) = self.main_of(cwd).await? else {
            return Ok(None);
        };
        let within = self.git(cwd, &["rev-parse", "--show-prefix"], ASK).await?;
        let within = within.trim_end_matches('/').to_owned();
        let quiet = ["rev-parse", "--verify", "--quiet"];
        // `HEAD:./` would do, but not in a bare repository.
        let folder = format!("HEAD:{within}");
        match self.git(cwd, &[&quiet[..], &[&folder]].concat(), ASK).await {
            Ok(_) => {}
            // It says nothing when that is all that is wrong.
            Err(Error::Git { why, .. }) if why.is_empty() => return Ok(None),
            Err(err) => return Err(err),
        }
        let head = [&quiet[..], &["HEAD^{commit}"]].concat();
        let head = self.git(cwd, &head, ASK).await?;
        let url = ["config", "--get", "remote.origin.url"];
        let url = self.output(cwd, &url, "", ASK).await?.stdout;
        Ok(Some(Source {
            name: called(&url, &main),
            main,
            within,
            head,
            asked: cwd.to_owned(),
        }))
    }

    async fn listed(&self, at: &str) -> Result<String, Error> {
        self.git(at, &["worktree", "list", "--porcelain"], ASK)
            .await
    }

    /// What there is to say of the worktree `cwd` is in, which is there, for a start in it: by now
    /// its agent is known to be in there, so nobody begins to take it away.
    ///
    /// # Errors
    ///
    /// [`Error::Busy`] while it is taken away, [`Error::Making`] and [`Error::Unfinished`] before it is
    /// finished, and [`Error::Git`].
    pub async fn joined(&self, root: &str, cwd: &str) -> Result<String, Error> {
        // It is two folders below the root: its task's, and its own.
        let below = Path::new(cwd).strip_prefix(root).into_iter().flatten();
        let checkout = below
            .take(2)
            .fold(Path::new(root).to_owned(), |at, part| at.join(part));
        let checkout = checkout.to_string_lossy();
        stays(&checkout)?;
        unfinished::finished(&self.listed(cwd).await?, &checkout)?;
        self.there(cwd).await
    }

    async fn there(&self, cwd: &str) -> Result<String, Error> {
        let main = self.main_of(cwd).await?.unwrap_or_default();
        let on = self.git(cwd, &["branch", "--show-current"], ASK).await?;
        let on = match on.as_str() {
            "" => "on no branch".to_owned(),
            branch => format!("on the branch {branch}"),
        };
        Ok(format!(
            "The folder {cwd} is a git worktree of {main} that was there before, {on}."
        ))
    }

    /// Has a worktree for `name` of the repository the folder `at` is in there, below `root`, beside
    /// those `name` has of others, made if it isn't, on a new branch called `branch`, answering its
    /// folder and what there is to say of it.
    ///
    /// # Errors
    ///
    /// As [`Git::ready`], and [`Error::NoRepository`].
    pub async fn beside(
        &self,
        root: &str,
        name: &str,
        branch: &str,
        at: &str,
    ) -> Result<(String, String), Error> {
        let Some(mut source) = self.source(at).await? else {
            return Err(Error::NoRepository(at.to_owned()));
        };
        let listed = self.listed(&source.main).await?;
        let all = format!("{root}/{name}/");
        let there = listed.lines().find_map(|line| {
            let folder = line.strip_prefix("worktree ")?.strip_prefix(&all)?;
            (!folder.contains('/')).then(|| folder.to_owned())
        });
        source.name = there.unwrap_or_else(|| free(&all, &source.name));
        let wanted = Wanted {
            source,
            root: root.to_owned(),
            name: name.to_owned(),
            branch: branch.to_owned(),
            from: None,
            known: true,
            ran: false,
        };
        let said = self.ready(&wanted).await?;
        Ok((wanted.cwd(), said))
    }

    /// Has the worktree `wanted` there, made if it isn't, answering what there is to say of it.
    ///
    /// # Errors
    ///
    /// [`Error`], with nothing left of what it began to make.
    pub async fn ready(&self, wanted: &Wanted) -> Result<String, Error> {
        if let Found::There(said) = self.look(wanted).await? {
            stays(&wanted.checkout())?;
            return Ok(said);
        }
        let (checkout, cwd) = (wanted.checkout(), wanted.cwd());
        let folder = format!("{}/{}", wanted.root, wanted.name);
        let claim = match Claim::of(Path::new(&folder)) {
            Ok(Some(claim)) => claim,
            Ok(None) => return Err(Error::Making(checkout)),
            Err(source) => return Err(Error::Folder { folder, source }),
        };
        // Another start may have made it before this one had the claim.
        let (listed, half_made) = match self.look(wanted).await? {
            Found::There(said) => return Ok(said),
            Found::HalfMade(listed) => (listed, true),
            Found::Nothing(listed) => (listed, false),
        };
        self.clear_leftovers(&wanted.root, &wanted.name).await;
        let mut said = self.made(wanted, &listed, half_made, &claim).await?;
        if !Path::new(&cwd).is_dir() {
            return Err(Error::NoSubfolder(cwd));
        }
        said.extend(self.uncommitted(&wanted.source.asked).await);
        Ok(said.join(" "))
    }

    /// Deletes what failed checkouts left in the folder in `root` of what was made for `name`, whose
    /// claim the caller has.
    async fn clear_leftovers(&self, root: &str, name: &str) {
        let (root, name) = (root.to_owned(), name.to_owned());
        (self.aside)(Box::new(move || {
            leftover::clear(Path::new(&root), Path::new(&name));
        }))
        .await;
    }

    /// What is in the place of `wanted`, refused if a start can't go on there or make it.
    async fn look(&self, wanted: &Wanted) -> Result<Found, Error> {
        let main = &wanted.source.main;
        let (checkout, cwd) = (wanted.checkout(), wanted.cwd());
        let listed = self.listed(main).await?;
        let path = Path::new(&checkout);
        let there = path.symlink_metadata().is_ok();
        let entry = entry(&listed, &checkout);
        if entry.is_some_and(|entry| entry.lines().any(|line| line == HALF_MADE)) {
            return Ok(Found::HalfMade(listed));
        }
        if !there {
            if entry.is_none() {
                return Ok(Found::Nothing(listed));
            }
            let run = format!("git -C {} worktree remove {}", word(main), word(&checkout));
            return Err(Error::Missing(checkout, run));
        }
        // A link in its place leads to something else, and a clone has a folder `.git`.
        if entry.is_none() || path.is_symlink() || !path.join(".git").is_file() {
            if entry.is_none() && empty(path) {
                return Ok(Found::Nothing(listed));
            }
            return Err(Error::NotAWorktree(checkout, main.clone()));
        }
        if !wanted.known {
            // One on its branch was made for it, though no agent was started there.
            let made = self.made_for(main, &wanted.name).await?;
            let mut on = entry.into_iter().flat_map(str::lines);
            let on = on.find_map(|line| line.strip_prefix("branch "));
            if on.is_none() || on != made.branch() {
                return Err(Error::NotKnown(checkout));
            }
        }
        if !Path::new(&cwd).is_dir() {
            return Err(Error::NoSubfolder(cwd));
        }
        let mut said = self.there(&cwd).await?;
        if let Some(from) = &wanted.from {
            said = format!("{said} It isn't started from {from} anew.");
        }
        Ok(Found::There(said))
    }

    /// Makes `wanted` where nothing is but what a start that was cut off left, if it is `half_made`, on
    /// its own branch or a new one.
    async fn made(
        &self,
        wanted: &Wanted,
        listed: &str,
        half_made: bool,
        claim: &Claim,
    ) -> Result<Vec<String>, Error> {
        let (main, name, cwd) = (&wanted.source.main, &wanted.name, wanted.cwd());
        if half_made && wanted.ran {
            return Err(self.ran_in(main, wanted.checkout()).await);
        }
        let made = self.made_for(main, name).await?;
        let own = match made.branch() {
            Some(own) => self.tip(main, own).await?.map(|tip| (own, tip)),
            None => None,
        };
        if let Some((own, _)) = &own
            && wanted.ran
        {
            let own = short(own);
            let copied = self.check_out(wanted, own, claim).await?;
            let mut said = vec![format!(
                "The folder {cwd} is a git worktree of {main}, made again as it was gone, \
                 on the branch {own} as it is now."
            )];
            said.extend(copied);
            return Ok(said);
        }
        // Where nothing says so, a branch of the worktree's own name may be anybody's: it is refused
        // only where the new one would be called that.
        let own = own.filter(|_| half_made || matches!(made, Made::Said(_)));
        let goes = own.as_ref().map(|(own, _)| *own).filter(|_| half_made);
        self.can_make(main, &wanted.branch, goes).await?;
        let base = self.base(wanted, listed).await?;
        if half_made {
            self.clear(wanted, made.branch(), &base.commit, claim)
                .await?;
        }
        match own {
            // What the start that was cut off made, with nothing of anybody's on it.
            Some((own, tip)) if half_made && self.holds(main, &base.commit, &tip).await? => {
                self.git(main, &["update-ref", "-d", own, &tip], ASK)
                    .await?;
                self.forget_made(main, name).await?;
            }
            Some((own, _)) => return Err(Error::BranchThere(short(own).to_owned())),
            None => {}
        }
        let within = &wanted.source.within;
        if !within.is_empty() {
            let folder = ["ls-tree", "-d", &base.commit, "--", within];
            if self.git(main, &folder, ASK).await?.is_empty() {
                return Err(Error::NoSubfolder(cwd));
            }
        }
        let copied = self.branch_off(wanted, &base.commit, claim).await?;
        let mut said = vec![told_of_new(&cwd, main, &wanted.branch, &base.said)];
        said.extend(copied);
        Ok(said)
    }

    /// Whether the commit `all` has everything `part` has.
    async fn holds(&self, main: &str, all: &str, part: &str) -> Result<bool, Error> {
        let missing = ["rev-list", "--count", part, "--not", all, "--"];
        Ok(self.git(main, &missing, ASK).await? == "0")
    }

    /// The commit `branch`, a ref's whole name, is at, or none for no such branch.
    async fn tip(&self, main: &str, branch: &str) -> Result<Option<String>, Error> {
        let args = ["for-each-ref", "--format=%(refname) %(objectname)", branch];
        let found = self.git(main, &args, ASK).await?;
        // It lists the branches below that name too.
        Ok(found.lines().find_map(|line| {
            let (name, tip) = line.split_once(' ')?;
            (name == branch).then(|| tip.to_owned())
        }))
    }

    /// Makes the worktree on a new branch from `base`, a commit's id, and answers as `check_out`.
    async fn branch_off(
        &self,
        wanted: &Wanted,
        base: &str,
        claim: &Claim,
    ) -> Result<Vec<String>, Error> {
        let (main, name) = (&wanted.source.main, &wanted.name);
        let branch = whole(&wanted.branch);
        // The empty old value has git refuse a branch that is already there.
        let new = ["update-ref", &branch, base, ""];
        self.git(main, &new, ASK).await.map_err(|err| match err {
            Error::Git { why, .. } if why.contains("reference already exists") => {
                Error::BranchThere(wanted.branch.clone())
            }
            err => err,
        })?;
        // Only after the branch, so that no other's is ever taken for this one's.
        let made = match self.remember(main, name, &wanted.branch).await {
            Ok(()) => self.check_out(wanted, &wanted.branch, claim).await,
            Err(err) => Err(err),
        };
        if made.is_err() {
            let _ = self.forget_made(main, name).await;
            // One that can't be taken away is refused by name at the next start.
            let _ = self
                .git(main, &["update-ref", "-d", &branch, base], ASK)
                .await;
        }
        made
    }

    /// Checks the branch called `branch` out in the worktree's folder, which this makes, copies the
    /// files git ignores into it, and answers what there is to say of those. What a failed one left is
    /// taken away, and a folder that is there already is never touched.
    async fn check_out(
        &self,
        wanted: &Wanted,
        branch: &str,
        claim: &Claim,
    ) -> Result<Vec<String>, Error> {
        let checkout = wanted.checkout();
        // Only an empty one goes, which a start that was cut off left.
        let _ = std::fs::remove_dir(&checkout);
        if let Err(source) = std::fs::create_dir(&checkout) {
            return Err(match source.kind() {
                std::io::ErrorKind::AlreadyExists => Error::Making(checkout),
                _ => Error::Folder {
                    folder: checkout,
                    source,
                },
            });
        }
        let filled = self.filled(wanted, branch, &checkout, claim).await;
        if filled.is_err() {
            // The next start says what is left, if either fails.
            let _ = self.forget(wanted, claim).await;
            let beside = Path::new(&wanted.name);
            let left = leftover::moved(Path::new(&wanted.root), &beside.join(&wanted.source.name));
            (self.aside)(Box::new(move || {
                let _ = std::fs::remove_dir_all(left);
            }))
            .await;
        }
        filled
    }

    /// Fills the empty folder `checkout`. It has git's mark [`HALF_MADE`] until all is in it, so what is
    /// cut off is cleared by the next start, and is ready only once the mark is off.
    async fn filled(
        &self,
        wanted: &Wanted,
        branch: &str,
        checkout: &str,
        claim: &Claim,
    ) -> Result<Vec<String>, Error> {
        let (main, held) = (&wanted.source.main, claim.handle());
        let end = ["--", checkout, branch];
        let add = [&["worktree", "add", "--quiet"][..], &MARKED, &end].concat();
        let marked = match self.changes(main, &add, held).await {
            // A git before 2.33 refuses to leave the mark, and has made nothing. There a copying that is
            // cut off goes unseen.
            Err(Error::Git { why, .. }) if why.contains("unknown option") => {
                let add = [&["worktree", "add", "--quiet"][..], &end].concat();
                self.changes(main, &add, held).await?;
                false
            }
            added => added.map(|()| true)?,
        };
        let said = self.included(main, checkout, claim).await?;
        if marked {
            let unlock = ["worktree", "unlock", "--", checkout];
            self.changes(main, &unlock, held).await?;
        }
        Ok(said)
    }

    async fn forget(&self, wanted: &Wanted, claim: &Claim) -> Result<(), Error> {
        // Forced twice, as a `worktree add` cut off leaves its entry locked.
        let checkout = wanted.checkout();
        let args = ["worktree", "remove", "-f", "-f", "--", &checkout];
        self.changes(&wanted.source.main, &args, claim.handle())
            .await
    }

    /// What is changed where the start was asked for, which a worktree doesn't have.
    async fn uncommitted(&self, asked: &str) -> Option<String> {
        let args = ["status", "--porcelain", "--no-renames", "-z"];
        let changed = self.git(asked, &args, ASK).await.ok()?;
        let files = changed.split_terminator('\0').count();
        let said = match files {
            0 => return None,
            1 => "1 uncommitted change".to_owned(),
            files => format!("{files} uncommitted changes"),
        };
        Some(format!("Not in it: {said} in {asked}."))
    }
}

/// Refuses a start in the worktree at `checkout` while it is taken away.
fn stays(checkout: &str) -> Result<(), Error> {
    match claim::stays(Path::new(checkout)) {
        Ok(true) => Ok(()),
        Ok(false) => Err(Error::Busy(checkout.to_owned())),
        Err(source) => Err(Error::Folder {
            folder: checkout.to_owned(),
            source,
        }),
    }
}

/// The command that runs git with `args` in `at`.
fn words(at: &str, args: &[&str]) -> Vec<String> {
    let always = [
        "git",
        "-C",
        at,
        "-c",
        "core.hooksPath=/dev/null",
        "-c",
        "core.fsmonitor=false",
    ];
    let words = always.iter().chain(args);
    words.map(|word| (*word).to_owned()).collect()
}

fn failed(args: &[&str], why: String) -> Error {
    Error::Git {
        verb: args.first().copied().unwrap_or_default().to_owned(),
        why,
    }
}

/// Whether `path` is a folder, not a link to one, with nothing in it.
fn empty(path: &Path) -> bool {
    !path.is_symlink() && std::fs::read_dir(path).is_ok_and(|mut held| held.next().is_none())
}

/// `name`, or with the first number after it that has no other repository's folder in `all`.
fn free(all: &str, name: &str) -> String {
    let mut free = name.to_owned();
    for number in 2.. {
        let path = format!("{all}{free}");
        let path = Path::new(&path);
        if path.symlink_metadata().is_err() || empty(path) {
            break;
        }
        free = format!("{name}-{number}");
    }
    free
}

/// What `listed`, git's list of a repository's worktrees, says of the one at `checkout`.
fn entry<'a>(listed: &'a str, checkout: &str) -> Option<&'a str> {
    listed.split("\n\n").find(|entry| {
        let path = entry.lines().next().unwrap_or_default();
        path.strip_prefix("worktree ") == Some(checkout)
    })
}

/// What the repository with origin `url` and the main worktree `main` is called.
fn called(url: &str, main: &str) -> String {
    let url = url.trim().trim_end_matches('/');
    let last = url.rsplit(['/', ':']).next().unwrap_or_default();
    let last = last.strip_suffix(".git").unwrap_or(last);
    if !last.is_empty() && !last.starts_with('.') {
        return last.to_owned();
    }
    let folder = Path::new(main).file_name();
    folder.map_or_else(
        || "repository".to_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// `text` as one word of a shell's.
fn word(text: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._-+:@".contains(c);
    if !text.is_empty() && text.chars().all(plain) {
        return text.to_owned();
    }
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// `env` as git runs in it: with [`SET`], without [`UNSET`].
pub fn env(
    env: impl IntoIterator<Item = (OsString, OsString)>,
) -> impl Iterator<Item = (OsString, OsString)> {
    env.into_iter()
        .filter(|(name, _)| !UNSET.iter().any(|unset| name == unset))
        .chain(SET.map(|(name, value)| (name.into(), value.into())))
}
