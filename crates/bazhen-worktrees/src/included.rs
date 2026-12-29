//! The files git ignores that `.worktreeinclude` in the main worktree names, copied into a new one.

use std::io::ErrorKind;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::sync::mpsc;

use bazhen_fs_trust::{create_beneath, folder_beneath, open_beneath};

use super::{ASK, Claim, Error, Git};

pub(crate) const NAMES: &str = ".worktreeinclude";

/// How many files are named one by one.
const NAMED: usize = 10;

impl Git {
    /// Copies them from `main` to `checkout`, answering what there is to say of it. The copying has
    /// the `claim` until it ends, also where whoever asked for it is gone by then.
    ///
    /// # Errors
    ///
    /// [`Error::Uncopied`] where it ended before each file was tried.
    pub(crate) async fn included(
        &self,
        main: &str,
        checkout: &str,
        claim: &Claim,
    ) -> Result<Vec<String>, Error> {
        if !Path::new(main).join(NAMES).is_file() {
            return Ok(Vec::new());
        }
        let files = match self.named(NAMES, main).await {
            Ok(files) if files.is_empty() => return Ok(Vec::new()),
            Ok(files) => files,
            Err(err) => {
                let why = format!("What {NAMES} names wasn't copied into it: {err}.");
                return Ok(vec![why]);
            }
        };
        let held = claim.handle().try_clone().map_err(|source| Error::Folder {
            folder: checkout.to_owned(),
            source,
        })?;
        let all = files.len();
        let (from, to) = (main.to_owned(), checkout.to_owned());
        let (tell, told) = mpsc::channel();
        (self.aside)(Box::new(move || {
            let _held = held;
            for file in files {
                let copied = copy(Path::new(&from), Path::new(&to), Path::new(&file));
                let _ = tell.send((file, copied));
            }
        }))
        .await;
        let told: Vec<_> = told.try_iter().collect();
        if told.len() < all {
            return Err(Error::Uncopied(checkout.to_owned()));
        }
        let (mut copied, mut not) = (Vec::new(), Vec::new());
        for (file, outcome) in told {
            match outcome {
                Ok(true) => copied.push(file),
                Ok(false) => {}
                Err(err) => not.push(format!("{file} ({err})")),
            }
        }
        Ok([("Copied into it", copied), ("Not copied into it", not)]
            .into_iter()
            .filter(|(_, files)| !files.is_empty())
            .map(|(what, files)| format!("{what}: {}.", list(&files)))
            .collect())
    }

    /// The files in the worktree `main` that the file `by` names and git ignores there.
    pub(crate) async fn named(&self, by: &str, main: &str) -> Result<Vec<String>, Error> {
        let exclude = format!("--exclude-from={by}");
        let named = ["ls-files", "--others", "--ignored", &exclude, "-z"];
        let named = self.git(main, &named, ASK).await?;
        if named.is_empty() {
            return Ok(Vec::new());
        }
        let args = ["check-ignore", "-z", "--stdin"];
        let ignored = self.output(main, &args, &named, ASK).await?;
        // It exits 1 when it ignores none of them.
        if !matches!(ignored.code, Some(0 | 1)) {
            return Err(super::failed(&args, ignored.stderr.trim_end().to_owned()));
        }
        // A folder among them is a repository of its own.
        Ok(ignored
            .stdout
            .split_terminator('\0')
            .filter(|file| !file.ends_with('/'))
            .map(str::to_owned)
            .collect())
    }
}

/// Copies the regular file `below` in `from` to `to`, following no link in either, and whether it
/// did: what is there already stays.
fn copy(from: &Path, to: &Path, below: &Path) -> std::io::Result<bool> {
    let mut read = open_beneath(from, below)?;
    let there = read.metadata()?;
    if !there.is_file() {
        return Err(std::io::Error::other("it isn't a regular file"));
    }
    if let Some(folder) = below
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
    {
        folder_beneath(to, folder)?;
    }
    let mode = there.permissions().mode() & 0o777;
    let mut write = match create_beneath(to, below, mode) {
        Err(err) if err.kind() == ErrorKind::AlreadyExists => return Ok(false),
        new => new?,
    };
    std::io::copy(&mut read, &mut write)?;
    Ok(true)
}

pub(crate) fn list(files: &[String]) -> String {
    let named = files.iter().take(NAMED).cloned().collect::<Vec<_>>();
    match files.len().saturating_sub(NAMED) {
        0 => named.join(", "),
        more => format!("{} and {more} more", named.join(", ")),
    }
}
