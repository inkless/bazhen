//! The git worktree a layer's launch starts its agent in: found before the write that records the
//! launch, chosen in it, and made after it, before the agent's harness starts.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bazhen_client::paths::Paths;
use bazhen_harness::BoxFuture;
use bazhen_protocol::ids::AgentId;
use bazhen_store::{InFolder, Reads};
use bazhen_worktrees::{Error, Git, Owner, Place, Source, Wanted, by_hand, real};

use crate::agents::AgentError;
use crate::commands::Commands;
use crate::env::Env;
use crate::promised::{OnCloses, Worktree};
use crate::writer::Writer;

/// The way round whatever keeps a worktree from being made.
const WITHOUT: &str = "it can start without a worktree, by --no-worktree";

/// The folder in the cache that the looks are in.
const LOOKS: &str = "looks";

/// What runs git for the agents' worktrees, and the folder they are made in.
#[derive(Debug, Clone)]
pub(crate) struct Worktrees {
    git: Git,
    root: String,
    /// Where each look at what changed has its own folder while it lasts.
    looks: PathBuf,
}

/// What a launch found of the worktree it may start its agent in.
pub(crate) enum Site {
    /// The folder in another's worktree.
    Another(String),
    Own(Own),
}

/// What there is to make a worktree of an agent's own from.
pub(crate) struct Own {
    root: String,
    from: Option<String>,
    cwd: String,
    /// The repository `cwd` is in, or why git couldn't say.
    source: Result<Option<Source>, String>,
}

/// What is left to do for an agent's folder once its launch is recorded.
pub(crate) enum Step {
    /// Have this worktree there.
    Make(Box<Wanted>),
    /// Say what this folder is, a worktree that is there.
    Keep(String),
    /// Say that it works in this folder, in no repository.
    Plain(String),
}

impl Step {
    pub(crate) fn cwd(&self) -> String {
        match self {
            Self::Make(wanted) => wanted.cwd(),
            Self::Keep(cwd) | Self::Plain(cwd) => cwd.clone(),
        }
    }
}

fn aside(work: Box<dyn FnOnce() + Send>) -> BoxFuture<'static, ()> {
    Box::pin(async {
        if let Err(err) = tokio::task::spawn_blocking(work).await {
            tracing::warn!(
                "bazhen: work on a worktree's files {}",
                crate::joined::ended(&err)
            );
        }
    })
}

impl Worktrees {
    /// Worktrees made in their folder of `paths` by the git of the environment `env`. What the looks
    /// of a daemon that was cut off left in the cache is taken away.
    pub(crate) fn new(env: &Env, paths: &Paths) -> Self {
        let looks = Path::new(&paths.cache).join(LOOKS);
        let _ = std::fs::remove_dir_all(&looks);
        let own = env
            .iter()
            .map(|(name, value)| (name.clone(), value.clone()));
        let run = Commands::new(bazhen_worktrees::env(own).collect());
        Self {
            git: Git::new(Arc::new(run), aside),
            root: paths.worktrees.clone(),
            looks,
        }
    }

    /// Those of a test, in the home `home`, by a git with none of the machine's own settings. It
    /// holds the thread as it runs: a paused clock would else pass git's limit while it waits.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn for_test(home: &str) -> Self {
        Self::run_by(Arc::new(plain(home)), home)
    }

    #[cfg(any(test, feature = "testing"))]
    fn run_by(run: Arc<dyn bazhen_harness::RunPort>, home: &str) -> Self {
        Self {
            git: Git::new(run, aside),
            root: format!("{home}/worktrees"),
            looks: Path::new(home).join(LOOKS),
        }
    }

    pub(crate) const fn git(&self) -> &Git {
        &self.git
    }

    pub(crate) fn looks(&self) -> &Path {
        &self.looks
    }

    /// The folder they are in, as git lists what is in it.
    pub(crate) fn root(&self) -> String {
        real(&self.root)
    }

    /// What a launch in `cwd` can start its agent in.
    pub(crate) async fn found(&self, asked: &Worktree, cwd: &str) -> Option<Site> {
        let from = match asked {
            Worktree::Folder => return None,
            Worktree::Of(_) => return Some(Site::Another(cwd.to_owned())),
            Worktree::Own { from } => from.clone(),
        };
        let source = self.git.source(cwd).await.map_err(|err| err.to_string());
        Some(Site::Own(Own {
            root: self.root(),
            from,
            cwd: cwd.to_owned(),
            source,
        }))
    }

    /// Whether `at` is in `folder`, or in a git worktree of a repository that is in it, or that it
    /// is in. What git can't say of a folder counts as no.
    pub(crate) async fn belongs(&self, at: &str, folder: &str) -> bool {
        let home = real(folder);
        let within = |path: &str| Path::new(path).starts_with(&home);
        if within(&real(at)) {
            return true;
        }
        let Ok(Some(main)) = self.git.main_of(at).await else {
            return false;
        };
        within(&real(&main))
            || matches!(self.git.main_of(folder).await, Ok(Some(other)) if other == main)
    }

    /// Does `step`, answering what there is to say of the agent's folder.
    pub(crate) async fn take(&self, step: Step) -> Result<String, String> {
        let done = match step {
            Step::Plain(cwd) => {
                return Ok(format!(
                    "The agent works in {cwd} itself, not in a worktree: that folder is in no \
                     commit of a git repository."
                ));
            }
            Step::Keep(cwd) => self.git.joined(&self.root(), &cwd).await,
            Step::Make(wanted) => {
                let made = self.git.ready(&wanted).await;
                if !wanted.ran {
                    return made.map_err(|err| format!("{err}; {WITHOUT}"));
                }
                made
            }
        };
        done.map_err(|err| err.to_string())
    }
}

impl Site {
    /// What the agent launched under `name` starts in, or none for the folder asked for. A new
    /// worktree is made only where `new` says so, and one that is there is used either way.
    pub(crate) fn choose(
        self,
        reads: Reads<'_>,
        name: Option<&str>,
        new: bool,
    ) -> Result<Option<Step>, AgentError> {
        let own = match self {
            Self::Another(cwd) => return Ok(Some(Step::Keep(cwd))),
            Self::Own(own) => own,
        };
        let Some(name) = name else {
            return Ok(None);
        };
        let source = match own.source {
            Ok(source) => source,
            Err(why) if new => {
                return Err(AgentError::Invalid(format!(
                    "this agent gets no worktree: {why}; {WITHOUT}"
                )));
            }
            Err(_) => return Ok(None),
        };
        let Some(source) = source else {
            let last = reads.last_cwd_below(&format!("{}/{name}", own.root))?;
            if let Some(cwd) = last.filter(|cwd| Path::new(cwd).is_dir()) {
                return Ok(Some(Step::Keep(cwd)));
            }
            return match own.from {
                Some(from) if new => Err(AgentError::Invalid(format!(
                    "{} is in no commit of a git repository, so nothing there starts from {from}",
                    own.cwd
                ))),
                _ => Ok(new.then_some(Step::Plain(own.cwd))),
            };
        };
        let mut wanted = Wanted {
            source,
            root: own.root,
            name: name.to_owned(),
            from: own.from,
            known: false,
            ran: false,
        };
        let used = reads.used_folder(&wanted.checkout())?;
        (wanted.known, wanted.ran) = (used.known, used.ran);
        if !(new || wanted.known && Path::new(&wanted.checkout()).exists()) {
            return Ok(None);
        }
        Ok(Some(Step::Make(Box::new(wanted))))
    }
}

/// Takes the worktree at `place` away, where no one is in it, answering what is gone.
pub(crate) async fn gone(
    store: &Writer,
    worktrees: &Worktrees,
    place: &Place,
    forced: bool,
) -> Result<String, Error> {
    let owner = owner_of(place).await?;
    let free = async {
        let there = who_is_in(store, place).await;
        let held = held_by(&there.map_err(|err| err.to_string())?);
        if !held.is_empty() {
            return Err(held.join("; "));
        }
        let unknown = worktrees.git().unknown_setting(&owner).await;
        match unknown.map_err(|err| err.to_string())? {
            Some(setting) => Err(by_hand(place, &owner, &setting)),
            None => Ok(()),
        }
    };
    worktrees.git().remove(place, &owner, forced, free).await
}

/// Takes each worktree away that the closed `agent` worked in, where what it was made for is
/// finished and nothing would be lost. One that stays is for the list to tell of.
pub(crate) async fn go_with(store: Writer, worktrees: Worktrees, closes: OnCloses, agent: AgentId) {
    let places = all(worktrees.root()).await;
    if places.is_empty() {
        return;
    }
    let reads = store.clone();
    let its = tokio::task::spawn_blocking(move || its_finished(&reads, &closes, &agent, places));
    let places = match its.await {
        Ok(Ok(places)) => places,
        Ok(Err(err)) => {
            return tracing::warn!("bazhen: a closed agent's worktrees aren't looked at: {err}");
        }
        Err(err) => {
            let ended = crate::joined::ended(&err);
            return tracing::warn!("bazhen: the look at a closed agent's worktrees {ended}");
        }
    };
    for place in places {
        match gone(&store, &worktrees, &place, false).await {
            Ok(said) => tracing::info!("bazhen: {said}"),
            Err(why) => tracing::info!("bazhen: {why}"),
        }
    }
}

/// Whether the worktree at `place` is one of those of the agent `name` launched in `cwd`.
pub(crate) fn is_its(place: &Place, cwd: &str, name: Option<&str>) -> bool {
    name == Some(&place.name) || Path::new(cwd).starts_with(place.all_of_its_name())
}

/// Those of `places` made for something finished that `agent` was named for or launched in one of.
pub(crate) fn its_finished(
    store: &Writer,
    closes: &OnCloses,
    agent: &AgentId,
    mut places: Vec<Place>,
) -> rusqlite::Result<Vec<Place>> {
    let Some((cwd, name)) = store.reader()?.reads().agent_place(agent.as_str())? else {
        return Ok(Vec::new());
    };
    places.retain(|place| is_its(place, &cwd, name.as_deref()));
    let mut finished = HashMap::new();
    for place in &places {
        if !finished.contains_key(&place.name) {
            let done = closes.finished(store, &place.name)?;
            finished.insert(place.name.clone(), done);
        }
    }
    places.retain(|place| finished.get(&place.name) == Some(&true));
    Ok(places)
}

/// Every worktree there is.
pub(crate) async fn all(root: String) -> Vec<Place> {
    let read = tokio::task::spawn_blocking(move || Place::all(&root)).await;
    read.unwrap_or_default()
}

pub(crate) async fn owner_of(place: &Place) -> Result<Owner, Error> {
    let checkout = place.checkout();
    let folder = checkout.clone();
    let read = tokio::task::spawn_blocking(move || Owner::of(folder.as_ref())).await;
    let read = read.unwrap_or_else(|err| Err(std::io::Error::other(err)));
    read.map_err(|source| Error::Folder {
        folder: checkout,
        source,
    })
}

/// Who is in any of the worktrees made for what `place` was, as an agent works in all of them
/// wherever it was started.
pub(crate) async fn who_is_in(store: &Writer, place: &Place) -> Result<InFolder, AgentError> {
    let (folder, name) = (place.all_of_its_name(), place.name.clone());
    Ok(store
        .run(move |store| store.reads().who_is_in(&folder, &name))
        .await??)
}

/// Who keeps a worktree from going, each to show.
pub(crate) fn held_by(there: &InFolder) -> Vec<String> {
    let agents = there
        .agents
        .iter()
        .map(|name| format!("agent {name} isn't closed"));
    let shells = there
        .shells
        .iter()
        .map(|name| format!("shell {name} is open in it"));
    agents.chain(shells).collect()
}

/// What git is run in for a test in the home `home`.
#[cfg(any(test, feature = "testing"))]
fn test_env(home: &str) -> impl Iterator<Item = (std::ffi::OsString, std::ffi::OsString)> {
    [
        ("PATH", "/usr/local/bin:/usr/bin:/bin"),
        ("HOME", home),
        ("GIT_CONFIG_NOSYSTEM", "1"),
        ("GIT_CEILING_DIRECTORIES", home),
        ("GIT_AUTHOR_NAME", "t"),
        ("GIT_AUTHOR_EMAIL", "t@example.invalid"),
        ("GIT_COMMITTER_NAME", "t"),
        ("GIT_COMMITTER_EMAIL", "t@example.invalid"),
    ]
    .map(|(name, value)| (name.into(), value.into()))
    .into_iter()
}

#[cfg(any(test, feature = "testing"))]
fn plain(home: &str) -> bazhen_worktrees::Plain {
    bazhen_worktrees::Plain::new(test_env(home))
}

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) mod held {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use bazhen_harness::{Output, RunError, RunPort};
    use bazhen_worktrees::Plain;
    use tokio::sync::Semaphore;

    use super::*;
    use crate::agents_testing::TempDir;

    /// Git whose checkouts each wait to be let go on.
    pub(crate) struct Held {
        dir: TempDir,
        gate: Arc<Semaphore>,
    }

    struct Run {
        plain: Plain,
        gate: Arc<Semaphore>,
    }

    impl Held {
        pub(crate) fn new() -> Self {
            Self {
                dir: TempDir::new("held"),
                gate: Arc::new(Semaphore::new(0)),
            }
        }

        pub(crate) fn worktrees(&self) -> Worktrees {
            let home = self.dir.path().to_string_lossy();
            let run = Run {
                plain: plain(&home),
                gate: Arc::clone(&self.gate),
            };
            Worktrees::run_by(Arc::new(run), &home)
        }

        pub(crate) fn let_go(&self) {
            self.gate.add_permits(1);
        }
    }

    impl RunPort for Run {
        fn run<'a>(
            &'a self,
            argv: &'a [String],
            timeout: Duration,
        ) -> BoxFuture<'a, Result<Output, RunError>> {
            self.plain.run(argv, timeout)
        }

        fn run_fed<'a>(
            &'a self,
            argv: &'a [String],
            input: &'a str,
            keep: usize,
            timeout: Duration,
        ) -> BoxFuture<'a, Result<Output, RunError>> {
            self.plain.run_fed(argv, input, keep, timeout)
        }

        fn run_holding<'a>(
            &'a self,
            argv: &'a [String],
            held: std::fs::File,
            timeout: Duration,
        ) -> BoxFuture<'a, Result<Output, RunError>> {
            Box::pin(async move {
                if argv.iter().any(|word| word == "add") {
                    self.gate.acquire().await.unwrap().forget();
                }
                self.plain.run_holding(argv, held, timeout).await
            })
        }
    }

    /// Git that others get on beside while each of its runs goes on, the longest for a folder with
    /// `last` in its path.
    pub(crate) struct Slow {
        last: &'static str,
        now: AtomicUsize,
        most: AtomicUsize,
        ran: std::sync::Mutex<Vec<Vec<String>>>,
    }

    struct SlowRun(Arc<Slow>, Plain);

    impl Slow {
        pub(crate) fn new(last: &'static str) -> Arc<Self> {
            Arc::new(Self {
                last,
                now: AtomicUsize::new(0),
                most: AtomicUsize::new(0),
                ran: std::sync::Mutex::default(),
            })
        }

        pub(crate) fn git(self: &Arc<Self>, home: &str) -> Git {
            Git::new(Arc::new(SlowRun(Arc::clone(self), plain(home))), aside)
        }

        /// The most that went on at once.
        pub(crate) fn most(&self) -> usize {
            self.most.load(Ordering::Relaxed)
        }

        /// The words of each run since this was last asked.
        pub(crate) fn ran(&self) -> Vec<Vec<String>> {
            std::mem::take(&mut *self.ran.lock().unwrap())
        }
    }

    impl RunPort for SlowRun {
        fn run<'a>(
            &'a self,
            argv: &'a [String],
            timeout: Duration,
        ) -> BoxFuture<'a, Result<Output, RunError>> {
            self.run_fed(argv, "", usize::MAX, timeout)
        }

        fn run_fed<'a>(
            &'a self,
            argv: &'a [String],
            input: &'a str,
            keep: usize,
            timeout: Duration,
        ) -> BoxFuture<'a, Result<Output, RunError>> {
            Box::pin(async move {
                let Self(slow, plain) = self;
                slow.ran.lock().unwrap().push(argv.to_vec());
                let now = slow.now.fetch_add(1, Ordering::Relaxed) + 1;
                slow.most.fetch_max(now, Ordering::Relaxed);
                let last = argv.iter().any(|word| word.contains(slow.last));
                for _ in 0..if last { 500 } else { 5 } {
                    tokio::task::yield_now().await;
                }
                let ran = plain.run_fed(argv, input, keep, timeout).await;
                slow.now.fetch_sub(1, Ordering::Relaxed);
                ran
            })
        }

        fn run_holding<'a>(
            &'a self,
            argv: &'a [String],
            held: std::fs::File,
            timeout: Duration,
        ) -> BoxFuture<'a, Result<Output, RunError>> {
            self.1.run_holding(argv, held, timeout)
        }
    }

    /// What git answers `args` in the folder `at`.
    pub(crate) fn git(at: &Path, args: &[&str]) -> String {
        let at = at.to_string_lossy();
        let words: Vec<String> = ["git", "-C", &at]
            .iter()
            .chain(args)
            .map(|word| (*word).to_owned())
            .collect();
        let ran = tokio::runtime::Builder::new_current_thread()
            .build()
            .map(crate::agents_testing::Runtime::from)
            .unwrap()
            .block_on(plain(&at).run(&words, Duration::MAX))
            .unwrap();
        assert_eq!(ran.code, Some(0), "{}", ran.stderr);
        ran.stdout.trim_end().to_owned()
    }

    /// Makes the folder `at` a git repository with one commit.
    pub(crate) fn repository(at: &Path) {
        git(at, &["init", "--quiet", "-b", "trunk"]);
        git(at, &["commit", "--quiet", "--allow-empty", "-m", "one"]);
    }
}
