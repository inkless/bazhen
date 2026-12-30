//! Where an install of Bazhen's own is, and what it is made of.

use std::path::{Path, PathBuf};

/// What of an install is run.
pub const PROGRAMS: [&str; 4] = ["bazhen", "bazhen-daemon", "bazhen-holder", "bazhen-hook"];
/// The licences of what is in the programs.
const LICENCES: &str = "licences.txt";
/// What every release has and is copied into an install, where a later one may have further files.
/// Beside them there is `install.json`, which is written anew each time.
pub(crate) const COPIED: [&str; 5] = [
    "bazhen",
    "bazhen-daemon",
    "bazhen-holder",
    "bazhen-hook",
    LICENCES,
];

/// The link beside the versions that leads to the one in use. bazhen-service goes by this name too.
pub(crate) const CURRENT: &str = "current";
/// What a step makes before it counts, and what it takes the place of until it is gone.
pub(crate) const FRESH: &str = ".new";
pub(crate) const OLD: &str = ".old";
/// A release's archive as it comes, and the folder it is unpacked to.
pub(crate) const PART: &str = ".part";
pub(crate) const UNPACKED: &str = ".unpacked";

/// Where a person's install is, and the command their terminals may find.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Places {
    pub root: PathBuf,
    pub command: PathBuf,
}

impl Places {
    /// The places in the home folder `home`. Always these, whatever `XDG_DATA_HOME` says: the desktop
    /// app may not know where the person's login files put their data.
    pub fn of_home(home: &Path) -> Self {
        let local = home.join(".local");
        Self {
            root: local.join("share/bazhen-versions"),
            command: local.join("bin/bazhen"),
        }
    }

    /// The places of the install that `folder`, one of its versions, is in; none where it is in none.
    pub fn around(folder: &Path) -> Option<Self> {
        let root = folder.parent()?;
        let is_one = is_version(folder.file_name()?.to_str()?);
        let local = root.parent()?.parent()?;
        let places = Self {
            root: root.to_owned(),
            command: local.join("bin/bazhen"),
        };
        (is_one && places.version_in_use().is_some()).then_some(places)
    }

    /// The path of `name` in the version in use, which lasts past an update.
    pub fn in_use(&self, name: &str) -> PathBuf {
        self.root.join(CURRENT).join(name)
    }

    /// The version the link leads to; none where there is no link, or it leads elsewhere.
    pub fn version_in_use(&self) -> Option<String> {
        let to = std::fs::read_link(self.root.join(CURRENT)).ok()?;
        to.to_str().filter(|to| is_version(to)).map(str::to_owned)
    }
}

/// Whether `text` is a version, as a program says its own, and so may name a folder.
pub fn is_version(text: &str) -> bool {
    let mut parts = text.splitn(3, '.');
    let number = |part: Option<&str>| {
        part.is_some_and(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
    };
    let (major, minor) = (number(parts.next()), number(parts.next()));
    let rest = parts.next().unwrap_or_default();
    major
        && minor
        && rest.starts_with(|c: char| c.is_ascii_digit())
        && rest
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.+-".contains(&b))
}

/// Whether `name` may name a file of a release: in small letters, so that no two are one where a file
/// system knows no case, and nothing that leads elsewhere, is hidden or reads as an option.
pub(crate) fn is_plain(name: &str) -> bool {
    let is_first = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    name.bytes().next().is_some_and(is_first)
        && name.bytes().all(|b| is_first(b) || b".-_".contains(&b))
}

/// Whether a step of an install's makes `name`, and takes it away by its end.
pub(crate) fn is_passing(name: &str) -> bool {
    [FRESH, OLD, PART, UNPACKED]
        .iter()
        .find_map(|end| name.strip_suffix(end))
        .is_some_and(|of| of == CURRENT || of == INSTALL_BEFORE || is_version(of))
}

/// Which version was in use before this one, beside the link.
pub(crate) const INSTALL_BEFORE: &str = "turned.json";

#[cfg(test)]
mod tests {
    use bazhen_client::layout::INSTALL_FILE;

    use super::*;

    #[test]
    fn takes_for_a_version_what_a_program_says_of_itself_and_nothing_that_leads_elsewhere() {
        let versions = ["0.1.0", "0.1.0-beta.2", "10.20.30-dev+52b92b426-dirty"];
        assert_eq!(versions.map(is_version), [true; 3]);
        let others = [
            "", "0.1", "0.1.", "0..1", "a.b.c", "0.1.x", "../0.1.0", "0.1.0/..", "0.1.0 ",
            "current",
        ];
        assert_eq!(others.map(is_version), [false; 10]);
    }

    #[test]
    fn finds_an_install_by_the_folder_of_one_of_its_versions_alone() {
        let dir = crate::testing::TempDir::new("around");
        let places = Places::of_home(dir.path());
        let folder = places.root.join("0.1.0");
        std::fs::create_dir_all(&folder).unwrap();
        assert_eq!(Places::around(&folder), None, "none of them is in use");
        std::os::unix::fs::symlink("0.1.0", places.root.join(CURRENT)).unwrap();
        assert_eq!(Places::around(&folder), Some(places.clone()));
        assert_eq!(Places::around(&places.root), None);
    }

    #[test]
    fn copies_every_program_and_no_install_file() {
        assert!(PROGRAMS.iter().all(|name| COPIED.contains(name)));
        assert!(!COPIED.contains(&INSTALL_FILE));
        assert!(COPIED.iter().all(|name| is_plain(name)));
    }
}
