//! The one at a time that may make a task's worktrees or take one away, in whatever process it
//! runs.

use std::fs::{File, TryLockError};
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};

/// The folder of a task's worktrees, held by a lock the system drops once this is let go and each git
/// given its [`Claim::handle`] has ended. Let go, the folder is taken away if nothing is in it.
pub(crate) struct Claim {
    folder: PathBuf,
    held: File,
}

impl Claim {
    /// The claim on `folder`, made if it isn't there, or none while another holds it.
    pub(crate) fn of(folder: &Path) -> std::io::Result<Option<Self>> {
        loop {
            std::fs::create_dir_all(folder)?;
            let held = match File::open(folder) {
                Err(err) if err.kind() == ErrorKind::NotFound => continue,
                held => held?,
            };
            if !taken(held.try_lock())? {
                return Ok(None);
            }
            // The one before may have taken the folder away as it was opened here.
            let ours = held.metadata()?;
            let there = std::fs::metadata(folder);
            if there.is_ok_and(|there| (there.dev(), there.ino()) == (ours.dev(), ours.ino())) {
                return Ok(Some(Self {
                    folder: folder.to_owned(),
                    held,
                }));
            }
        }
    }

    /// What a git that changes the worktrees is given, so that it holds them as long as it runs.
    pub(crate) fn handle(&self) -> &File {
        &self.held
    }
}

/// `checkout`, a worktree's own folder, held by whoever takes it away, or none while another does or
/// a start looks at it.
pub(crate) fn going(checkout: &Path) -> std::io::Result<Option<File>> {
    let held = File::open(checkout)?;
    taken(held.try_lock()).map(|taken| taken.then_some(held))
}

/// Whether `checkout` is there and nobody takes it away.
pub(crate) fn stays(checkout: &Path) -> std::io::Result<bool> {
    match File::open(checkout) {
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(false),
        held => taken(held?.try_lock_shared()),
    }
}

fn taken(tried: Result<(), TryLockError>) -> std::io::Result<bool> {
    match tried {
        Ok(()) => Ok(true),
        Err(TryLockError::WouldBlock) => Ok(false),
        Err(TryLockError::Error(err)) => Err(err),
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir(&self.folder);
    }
}

#[cfg(test)]
mod tests {
    use std::process::{Command, Stdio};

    use super::*;

    #[test]
    fn a_program_that_outlives_the_start_that_ran_it_holds_the_claim_until_it_ends() {
        let folder = std::env::temp_dir().join(format!("bazhen-claim-{}", std::process::id()));
        let claim = Claim::of(&folder).unwrap().unwrap();
        std::fs::create_dir(folder.join("app")).unwrap();
        // It ends once nobody reads what it prints.
        let mut outlives = Command::new("yes")
            .stdin(claim.handle().try_clone().unwrap())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        drop(claim);
        assert!(Claim::of(&folder).unwrap().is_none());
        drop(outlives.stdout.take());
        outlives.wait().unwrap();
        std::fs::remove_dir(folder.join("app")).unwrap();
        assert!(Claim::of(&folder).unwrap().is_some());
        assert!(!folder.exists());
    }
}
