//! The commit a new worktree starts from.

use super::{ASK, Error, Git, Wanted, entry};

/// A commit, and what a start says of it, as a sentence's end.
pub(crate) struct Base {
    pub(crate) commit: String,
    pub(crate) said: String,
}

const ORIGINS: &str = "refs/remotes/origin/HEAD";

impl Git {
    /// Where `wanted` starts: from the commit of the worktree it names, or else from `origin`'s
    /// default branch as it is now, or the local branch of that name where it has all of it. With
    /// no `origin`, it is the commit checked out.
    pub(crate) async fn base(&self, wanted: &Wanted, listed: &str) -> Result<Base, Error> {
        let (main, head) = (&wanted.source.main, &wanted.source.head);
        if let Some(from) = &wanted.from {
            let other = wanted.checkout_of(from);
            if entry(listed, &other).is_none() {
                return Err(Error::Elsewhere(other, main.clone()));
            }
            let commit = ["rev-parse", "--verify", "HEAD^{commit}"];
            return Ok(Base {
                commit: self.git(&other, &commit, ASK).await?,
                said: format!("what is committed in {other}."),
            });
        }
        let remotes = self.git(main, &["remote"], ASK).await?;
        if !remotes.lines().any(|remote| remote == "origin") {
            return Ok(Base {
                commit: head.clone(),
                said: format!(
                    "the commit checked out in {}, as there is no origin.",
                    wanted.source.asked
                ),
            });
        }
        let named = ["symbolic-ref", "--quiet", "--short", ORIGINS];
        let named = self.output(main, &named, "", ASK).await?.stdout;
        let named = named.trim().strip_prefix("origin/").unwrap_or_default();
        let into = format!("refs/bazhen/start/{}", wanted.name);
        let failed = match self.fetch(main, &into).await {
            Ok(()) => {
                let commit = self.git(main, &["rev-parse", &into], ASK).await?;
                let forget = ["update-ref", "-d", &into, &commit];
                self.git(main, &forget, ASK).await?;
                let said = match named {
                    "" => "origin's main branch as it is now.".to_owned(),
                    named => format!("origin's {named} as it is now."),
                };
                return self.or_local(main, named, Base { commit, said }).await;
            }
            Err(failed) => reason(&failed.to_string()),
        };
        let read = ["log", "-1", "--format=%H%n%cr", ORIGINS, "--"];
        let known = self.git(main, &read, ASK).await.ok();
        let Some((commit, age)) = known.as_deref().and_then(|known| known.split_once('\n')) else {
            return Ok(Base {
                commit: head.clone(),
                said: format!(
                    "the commit checked out in {}, as origin couldn't be reached: {failed}.",
                    wanted.source.asked
                ),
            });
        };
        let said = format!(
            "origin's {named} as it was last fetched, its newest commit from {age}, as origin \
             couldn't be reached: {failed}."
        );
        let commit = commit.to_owned();
        self.or_local(main, named, Base { commit, said }).await
    }

    /// `origins`, or the local branch `named` where it has all of that and more.
    async fn or_local(&self, main: &str, named: &str, origins: Base) -> Result<Base, Error> {
        let local = format!("refs/heads/{named}");
        let Some(tip) = self.tip(main, &local).await? else {
            return Ok(origins);
        };
        let between = format!("{}...{tip}", origins.commit);
        let counted = ["rev-list", "--count", "--left-right", &between, "--"];
        let counted = self.git(main, &counted, ASK).await?;
        Ok(match counted.split_once('\t') {
            Some((_, "0")) | None => origins,
            Some(("0", more)) => Base {
                commit: tip,
                said: format!(
                    "the local {named}, which has all of {} It has {} beside.",
                    origins.said,
                    commits(more)
                ),
            },
            Some((_, more)) => Base {
                said: format!(
                    "{} Not in it: {} of the local {named} that origin doesn't have.",
                    origins.said,
                    commits(more)
                ),
                ..origins
            },
        })
    }

    /// Fetches `origin`'s default branch into `into`, a ref of this start's own, so nothing the
    /// user's own fetches keep is moved.
    pub(crate) async fn fetch(&self, main: &str, into: &str) -> Result<(), Error> {
        let refspec = format!("+HEAD:{into}");
        let args = [
            "fetch",
            "--quiet",
            "--no-tags",
            "--no-write-fetch-head",
            "--no-auto-maintenance",
            "--no-recurse-submodules",
            "--refmap=",
            "origin",
            &refspec,
        ];
        self.git(main, &args, self.limits.fetch).await.map(drop)
    }
}

/// The line of git's words `said` that says why it failed, as an agent's prompt holds it.
fn reason(said: &str) -> String {
    let fatal = said.lines().find(|line| line.contains("fatal: "));
    let line = fatal.or_else(|| said.lines().last()).unwrap_or_default();
    line.trim_end_matches('.').to_owned()
}

fn commits(count: &str) -> String {
    match count {
        "1" => "1 commit".to_owned(),
        count => format!("{count} commits"),
    }
}
