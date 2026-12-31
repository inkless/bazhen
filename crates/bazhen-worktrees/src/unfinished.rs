//! A worktree with git's mark for one it hasn't finished: cleared where nothing of anybody's can be in
//! it, and else kept. When in doubt it stays, as a refused start costs less than lost work.

use std::path::Path;

use super::{ASK, Claim, Error, Git, HALF_MADE, Wanted, entry, failed, word};

impl Git {
    /// Takes a half-made worktree, whose own branch is `branch`, away that would be made from the
    /// commit `base`. No git makes it now, as one that did would have the claim. What git ignores in it
    /// isn't looked at.
    pub(crate) async fn clear(
        &self,
        wanted: &Wanted,
        branch: Option<&str>,
        base: &str,
        claim: &Claim,
    ) -> Result<(), Error> {
        let checkout = wanted.checkout();
        let holds = match self.indexed(&checkout).await {
            Ok(false) => None,
            Ok(true) => self
                .work_in(&checkout, branch, base)
                .await
                .unwrap_or_else(|err| Some(unseen(&err))),
            Err(err) => Some(unseen(&err)),
        };
        match holds {
            Some(why) => Err(unfinished(&wanted.source.main, checkout, why)),
            None => self.forget(wanted, claim).await,
        }
    }

    /// Why the half-made worktree `checkout` stays, in which an agent ran.
    pub(crate) async fn ran_in(&self, main: &str, checkout: String) -> Error {
        if matches!(self.indexed(&checkout).await, Ok(false)) {
            let run = removal(main, &checkout);
            return Error::HalfMadeAgain(checkout, run);
        }
        unfinished(main, checkout, "an agent ran in it".to_owned())
    }

    /// Whether git checked all of `checkout` out: it writes the index after the last file.
    async fn indexed(&self, checkout: &str) -> Result<bool, Error> {
        let at = Path::new(checkout);
        let asked = ["rev-parse", "--git-path", "index"];
        let there = |path: &Path| {
            path.try_exists()
                .map_err(|err| failed(&asked, err.to_string()))
        };
        // Without its file git would answer for a repository around this folder.
        if !there(&at.join(".git"))? {
            return Ok(false);
        }
        there(&at.join(self.git(checkout, &asked, ASK).await?))
    }

    /// What there is in `checkout` that may be somebody's, whose checkout from `base` was done.
    async fn work_in(
        &self,
        checkout: &str,
        branch: Option<&str>,
        base: &str,
    ) -> Result<Option<String>, Error> {
        if let Some(changed) = self.changed(checkout).await? {
            return Ok(Some(changed));
        }
        if self.has_submodule(checkout).await? {
            return Ok(Some("a submodule is checked out in it".to_owned()));
        }
        let tips = ["HEAD"].into_iter().chain(branch);
        let more: Vec<_> = ["rev-list", "--count"]
            .into_iter()
            .chain(tips)
            .chain(["--not", base, "--"])
            .collect();
        let none = self.git(checkout, &more, ASK).await? == "0";
        Ok((!none).then(|| "it has commits that aren't in what it would be made from".to_owned()))
    }
}

/// Refuses a start in the worktree `checkout`, which git lists in `listed`, before it is finished.
pub(crate) fn finished(listed: &str, checkout: &str) -> Result<(), Error> {
    let marked = |entry: &str| entry.lines().any(|line| line == HALF_MADE);
    if !entry(listed, checkout).is_some_and(marked) {
        return Ok(());
    }
    let folder = Path::new(checkout).parent().unwrap_or(Path::new(checkout));
    match Claim::of(folder) {
        Ok(None) => Err(Error::Making(checkout.to_owned())),
        Ok(Some(_)) => {
            let main = listed.lines().next().unwrap_or_default();
            let main = main.strip_prefix("worktree ").unwrap_or_default();
            let why = "no agent starts in it before that is settled".to_owned();
            Err(unfinished(main, checkout.to_owned(), why))
        }
        Err(source) => Err(Error::Folder {
            folder: folder.to_string_lossy().into_owned(),
            source,
        }),
    }
}

fn unseen(err: &Error) -> String {
    format!("what is in it couldn't be looked at: {err}")
}

fn unfinished(main: &str, checkout: String, why: String) -> Error {
    Error::Unfinished {
        why,
        keep: format!("git -C {} worktree unlock {}", word(main), word(&checkout)),
        remove: removal(main, &checkout),
        checkout,
    }
}

fn removal(main: &str, checkout: &str) -> String {
    format!(
        "git -C {} worktree remove -f -f {}",
        word(main),
        word(checkout)
    )
}
