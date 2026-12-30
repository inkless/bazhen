//! An install of 0.2.0 by npm for tests, whose `bazhen` is a script.

use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use bazhen_protocol::daemon::InstalledBy;
use bazhen_protocol::views::ThisBazhen;

#[derive(Debug)]
pub struct StandIn {
    /// Where its script runs.
    dir: PathBuf,
    pub folder: PathBuf,
}

impl StandIn {
    /// One in `dir`, whose `bazhen` does what `script` says there.
    ///
    /// # Errors
    ///
    /// The file system's.
    pub fn that(script: &str, dir: &Path) -> io::Result<Self> {
        let install = Self {
            dir: dir.to_owned(),
            folder: dir.join("installed"),
        };
        fs::create_dir(&install.folder)?;
        install.put(script)?;
        Ok(install)
    }

    /// Has another program take the place of its `bazhen`.
    ///
    /// # Errors
    ///
    /// The file system's.
    pub fn put(&self, script: &str) -> io::Result<()> {
        let fresh = self.folder.join("fresh");
        let script = format!("#!/bin/sh\ncd '{}'\n{script}\n", self.dir.display());
        fs::write(&fresh, script)?;
        fs::set_permissions(&fresh, fs::Permissions::from_mode(0o755))?;
        fs::rename(&fresh, self.folder.join("bazhen"))
    }

    /// The Bazhen that was started from it.
    pub fn this(&self) -> ThisBazhen {
        ThisBazhen {
            version: "0.2.0".to_owned(),
            folder: self.folder.to_string_lossy().into_owned(),
            by: Some(InstalledBy::Npm),
            checkout: false,
        }
    }
}
