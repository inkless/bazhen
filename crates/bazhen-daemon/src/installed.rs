//! Which version of an install may run: the one its link leads to. A start may have waited for the locks
//! while an update turned the link, or put the database back for the other version. So each looks at the
//! link once it holds them, before it opens the database, and where that leads to another version it
//! becomes that one. The process stays the same: what started it, systemd too, goes on with it.

use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use bazhen_install::places::Places;

/// The argument, after all others, of a daemon that another version became. A later version gives it to
/// this one, so it stays as it is. No variable, as what the daemon starts would inherit that.
pub(crate) const INSTEAD_ARG: &str = "--instead";
const DAEMON: &str = "bazhen-daemon";

/// The version this daemon is, of the install it is in.
#[derive(Debug, Clone)]
pub(crate) struct Installed {
    places: Places,
    version: String,
    /// Whether another version became this one.
    instead: bool,
}

impl Installed {
    /// That of the daemon whose program is `program`, read before it waits for anything. None where that
    /// is in no install, as in a checkout, or where the link is missing or can't be read: an update
    /// replaces it in one step, and a damaged install is no reason not to start.
    pub(crate) fn of(program: &Path, instead: bool) -> Option<Self> {
        let folder = program.parent()?;
        Some(Self {
            places: Places::around(folder)?,
            version: folder.file_name()?.to_str()?.to_owned(),
            instead,
        })
    }

    /// The version the link leads to by now, where it is another.
    fn other(&self) -> Option<String> {
        let version = self.places.version_in_use()?;
        (version != self.version).then_some(version)
    }

    fn daemon_of(&self, version: &str) -> PathBuf {
        self.places.root.join(version).join(DAEMON)
    }

    /// Becomes the daemon of the version the link leads to, where that is another. Returns where it is
    /// not, or with why it couldn't. One that another version became does so no more.
    pub(crate) fn give_way(&self) -> Result<(), String> {
        let Some(other) = self.other() else {
            return Ok(());
        };
        let own = &self.version;
        if self.instead {
            return Err(format!(
                "bazhen won't start: this is Bazhen {own}, started in place of another version, and by \
                 now {other} is installed. To start that: bazhen start"
            ));
        }
        tracing::info!("bazhen: {other} is installed, so this daemon of {own} becomes that one");
        let why = Command::new(self.daemon_of(&other))
            .args(std::env::args_os().skip(1))
            .arg(INSTEAD_ARG)
            .exec();
        Err(format!(
            "bazhen won't start: Bazhen {other} is installed, not {own}, and its daemon can't be run: \
             {why}"
        ))
    }
}

#[cfg(test)]
mod tests {
    use crate::testing::Made as _;
    use std::os::unix::fs::symlink;

    use super::*;
    use crate::testing::TempDir;

    #[test]
    fn looks_at_the_link_of_an_install_alone_and_goes_on_where_that_is_gone() {
        let dir = TempDir::new("installed");
        let root = dir.path().join("share/bazhen-versions");
        let program = root.join("0.1.0").join(DAEMON);
        std::fs::create_dir_all(root.join("0.1.0")).unwrap();
        let link = root.join("current");
        assert!(Installed::of(&program, false).is_none(), "no link");
        symlink("0.1.0", &link).unwrap();
        let installed = Installed::of(&program, false).unwrap();
        assert_eq!(installed.other(), None);
        let checkout = root.join("release").join(DAEMON);
        assert!(Installed::of(&checkout, false).is_none(), "no version's");
        std::fs::remove_file(&link).unwrap();
        assert_eq!(installed.other(), None, "the link is gone");
        symlink("0.2.0", &link).unwrap();
        assert_eq!(installed.other().as_deref(), Some("0.2.0"));
        // Nothing is there to be run.
        let why = installed.give_way().unwrap_err();
        assert!(why.contains("0.2.0 is installed, not 0.1.0"), "{why}");
    }
}
