//! The git worktree a layer's launch starts its agent in: found before the write that records the
//! launch, chosen in it, and made after it, before the agent's harness starts.

use std::path::Path;
use std::sync::Arc;

use bazhen_harness::BoxFuture;
use bazhen_store::Reads;
use bazhen_worktrees::{Git, Source, Wanted, real};

use crate::agents::AgentError;
use crate::commands::Commands;
use crate::env::Env;
use crate::layer::Worktree;

/// The way round whatever keeps a worktree from being made.
const WITHOUT: &str = "it can start without a worktree, by --no-worktree";

/// What runs git for the agents' worktrees, and the folder they are made in.
#[derive(Debug, Clone)]
pub(crate) struct Worktrees {
    git: Git,
    root: String,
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
    /// For an agent's launch, the main worktree of the repository that agent was launched in, empty
    /// for none.
    askers: Option<String>,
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
    /// Worktrees made in the folder `root` by the git of the environment `env`.
    pub(crate) fn new(env: &Env, root: &str) -> Self {
        let own = env
            .iter()
            .map(|(name, value)| (name.clone(), value.clone()));
        let run = Commands::new(bazhen_worktrees::env(own).collect());
        Self {
            git: Git::new(Arc::new(run), aside),
            root: root.to_owned(),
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
        }
    }

    pub(crate) const fn git(&self) -> &Git {
        &self.git
    }

    /// The folder they are in, as git lists what is in it.
    pub(crate) fn root(&self) -> String {
        real(&self.root)
    }

    /// What a launch in `cwd` can start its agent in, by the agent launched in the folder `by`.
    pub(crate) async fn found(
        &self,
        asked: &Worktree,
        cwd: &str,
        by: Option<&str>,
    ) -> Option<Site> {
        let from = match asked {
            Worktree::Folder => return None,
            Worktree::Of(_) => return Some(Site::Another(cwd.to_owned())),
            Worktree::Own { from } => from.clone(),
        };
        let source = self.git.source(cwd).await.map_err(|err| err.to_string());
        let askers = match by {
            // A folder git can't answer for is in no repository it could be given a worktree of.
            Some(by) => {
                let main = self.git.main_of(by).await.ok().flatten();
                Some(main.unwrap_or_default())
            }
            None => None,
        };
        Some(Site::Own(Own {
            root: self.root(),
            from,
            cwd: cwd.to_owned(),
            source,
            askers,
        }))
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
        if !(wanted.known && Path::new(&wanted.checkout()).exists()) {
            if !new {
                return Ok(None);
            }
            if own.askers.is_some_and(|main| main != wanted.source.main) {
                return Err(AgentError::Forbidden(format!(
                    "{} is in the repository {}, and an agent starts others in worktrees only of \
                     the repository it was launched in itself; {WITHOUT}",
                    own.cwd, wanted.source.main
                )));
            }
        }
        Ok(Some(Step::Make(Box::new(wanted))))
    }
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
    use std::time::Duration;

    use bazhen_harness::{Output, RunError, RunPort};
    use bazhen_worktrees::Plain;
    use tokio::sync::Semaphore;

    use super::*;
    use crate::testing::TempDir;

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
                self.gate.acquire().await.unwrap().forget();
                self.plain.run_holding(argv, held, timeout).await
            })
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
