//! Which branch was made for a worktree, remembered in its repository, as it needn't be called what the
//! worktree is.
//!
//! It is a ref to a blob that holds the branch's whole name: a symbolic ref would have `git fsck`
//! fail once a person deleted the branch. It outlives the worktree, as the branch may.

use super::{ASK, Error, Git, failed};

const BRANCHES: &str = "refs/heads/";

/// What a repository says of the branch made for a name.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Made {
    /// Nothing, so it is the one of that name, by its whole name.
    Unsaid(String),
    /// That it is this one, by its whole name.
    Said(String),
    /// Something that names no branch. Then none is known to be its own.
    Unread,
}

impl Made {
    pub(crate) fn branch(&self) -> Option<&str> {
        match self {
            Self::Unsaid(branch) | Self::Said(branch) => Some(branch),
            Self::Unread => None,
        }
    }
}

/// The whole name of the branch called `branch`.
pub(crate) fn whole(branch: &str) -> String {
    format!("{BRANCHES}{branch}")
}

/// What the branch with the whole name `branch` is called.
pub(crate) fn short(branch: &str) -> &str {
    branch.strip_prefix(BRANCHES).unwrap_or(branch)
}

fn record(name: &str) -> String {
    format!("refs/bazhen/made/{name}")
}

impl Git {
    /// The branch made for `name` in the repository `main`.
    pub(crate) async fn made_for(&self, main: &str, name: &str) -> Result<Made, Error> {
        let Some(blob) = self.tip(main, &record(name)).await? else {
            return Ok(Made::Unsaid(whole(name)));
        };
        let said = self.git(main, &["cat-file", "blob", &blob], ASK).await;
        let branch = said.ok().filter(|said| said.starts_with(BRANCHES));
        Ok(branch.map_or(Made::Unread, Made::Said))
    }

    /// Remembers that the branch called `branch` is the one made for `name`.
    pub(crate) async fn remember(&self, main: &str, name: &str, branch: &str) -> Result<(), Error> {
        if branch == name {
            return self.forget_made(main, name).await;
        }
        let args = ["hash-object", "-w", "--stdin"];
        let blob = self.output(main, &args, &whole(branch), ASK).await?;
        if blob.code != Some(0) {
            return Err(failed(&args, blob.stderr.trim_end().to_owned()));
        }
        let record = record(name);
        let set = ["update-ref", "--no-deref", &record, blob.stdout.trim_end()];
        self.git(main, &set, ASK).await.map(drop)
    }

    /// Takes away what [`Git::remember`] wrote for `name`, if it did.
    pub(crate) async fn forget_made(&self, main: &str, name: &str) -> Result<(), Error> {
        let record = record(name);
        if self.tip(main, &record).await?.is_none() {
            return Ok(());
        }
        // A symbolic ref in its place would else have what it leads to deleted.
        let args = ["update-ref", "--no-deref", "-d", &record];
        self.git(main, &args, ASK).await.map(drop)
    }

    /// Refuses a new branch called `branch` that git can't make in `main`, but for what `goes`, the
    /// whole name of one that is deleted before.
    pub(crate) async fn can_make(
        &self,
        main: &str,
        branch: &str,
        goes: Option<&str>,
    ) -> Result<(), Error> {
        // `update-ref` takes names that git gives no branch, such as HEAD.
        let named = ["check-ref-format", "--branch", branch];
        self.git(main, &named, ASK).await?;
        let new = whole(branch);
        // Git lists each with those below it.
        let parts = branch.split('/').scan(String::new(), |above, part| {
            *above = format!("{above}/{part}");
            Some(whole(above.trim_start_matches('/')))
        });
        let parts: Vec<_> = parts.collect();
        let mut args = vec!["for-each-ref", "--format=%(refname)"];
        args.extend(parts.iter().map(String::as_str));
        let there = self.git(main, &args, ASK).await?;
        let below = |one: &str, other: &str| {
            let rest = one.strip_prefix(other);
            rest.is_some_and(|rest| rest.starts_with('/'))
        };
        for there in there.lines().filter(|there| Some(*there) != goes) {
            if there == new {
                return Err(Error::BranchThere(branch.to_owned()));
            }
            if below(&new, there) || below(there, &new) {
                let there = short(there).to_owned();
                return Err(Error::InTheWay(branch.to_owned(), there));
            }
        }
        Ok(())
    }
}
