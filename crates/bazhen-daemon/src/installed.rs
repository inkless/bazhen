//! Who put this install of Bazhen where it is, as its `install.json` says, for doctor, for Settings and
//! for what tells the person of a newer one. Read once, at start. A file that is missing, broken or says
//! something else never keeps Bazhen from starting: who it was is then not known.

use std::io::{self, Read as _};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::Path;

use bazhen_client::layout::{INSTALL_FILE, Layout};
use bazhen_protocol::daemon::{Installed, InstalledBy};
use bazhen_protocol::views::ThisBazhen;
use rustix::fs::OFlags;
use serde::Deserialize as _;

/// Far more than an install file says.
const INSTALL_MAX: u64 = 64 * 1024;
/// Far more than Cargo lists of what it installed.
const CARGO_MAX: u64 = 4 * 1024 * 1024;
/// Where Cargo lists what it installed, beside the `bin` it installed it in.
const CARGO_LIST: &str = ".crates.toml";

/// Who installed the programs of `layout`; none for a checkout. It blocks.
pub(crate) fn installed(layout: &Layout) -> Option<Installed> {
    layout.is_install().then(|| {
        let folder = layout.folder();
        let (by, problem) = match said(folder) {
            Ok(Some(by)) => (Some(by), None),
            Ok(None) => (listed_by_cargo(folder).then_some(InstalledBy::Cargo), None),
            Err(why) => (None, Some(why)),
        };
        Installed {
            folder: folder.to_string_lossy().into_owned(),
            by,
            problem,
        }
    })
}

/// The Bazhen of `version` whose program is `program`, in an install or in a checkout. It blocks.
pub(crate) fn this(program: &Path, version: &str) -> ThisBazhen {
    let layout = Layout::of(program);
    let installed = installed(&layout);
    ThisBazhen {
        version: version.to_owned(),
        folder: layout.folder().to_string_lossy().into_owned(),
        checkout: installed.is_none(),
        by: installed.and_then(|installed| installed.by),
    }
}

/// What the install file in `folder` says; none where there is no such file, or why it says nothing
/// this build knows.
fn said(folder: &Path) -> Result<Option<InstalledBy>, String> {
    let file = folder.join(INSTALL_FILE);
    let shown = file.display();
    let bytes = match bytes(&file, INSTALL_MAX) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(format!("{shown} can't be read: {err}")),
    };
    let value = bazhen_json::from_slice(&bytes)
        .map_err(|err| format!("{shown} isn't JSON: {}", bazhen_json::unquoted(&err)))?;
    value
        .get("by")
        .and_then(|by| InstalledBy::deserialize(by).ok())
        .map(Some)
        .ok_or_else(|| format!("{shown} names nobody this Bazhen knows"))
}

/// Whether Cargo lists a `bazhen` it installed in `folder`, its `bin`. That folder is every Cargo
/// program's, so it holds no install file of ours.
fn listed_by_cargo(folder: &Path) -> bool {
    let list = folder
        .parent()
        .filter(|_| folder.file_name() == Some("bin".as_ref()))
        .and_then(|root| bytes(&root.join(CARGO_LIST), CARGO_MAX).ok())
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .and_then(|text| text.parse::<toml::Table>().ok());
    list.as_ref()
        .and_then(|list| list.get("v1")?.as_table())
        .is_some_and(|crates| crates.keys().any(|name| name.starts_with("bazhen ")))
}

/// What the plain file at `path` holds, `most` bytes at most. Whatever else is there, as a pipe
/// nobody writes to, holds up nothing.
fn bytes(path: &Path, most: u64) -> io::Result<Vec<u8>> {
    let flags = (OFlags::NONBLOCK | OFlags::NOCTTY).bits().cast_signed();
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(flags)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("it isn't a file"));
    }
    let mut held = Vec::new();
    file.take(most.saturating_add(1)).read_to_end(&mut held)?;
    if u64::try_from(held.len()).is_ok_and(|held| held > most) {
        return Err(io::Error::other("it is too long"));
    }
    Ok(held)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempDir;
    use std::fs;
    use std::path::PathBuf;

    /// What is made of the daemon in `folder` of a directory of the test's own, once `lay` has put
    /// there what it puts, with that folder's path taken out of the words.
    fn read(folder: &str, lay: impl FnOnce(&Path)) -> Option<(Option<InstalledBy>, String)> {
        let dir = TempDir::new("installed");
        let folder: PathBuf = dir.path().join(folder);
        fs::create_dir_all(&folder).unwrap();
        lay(&folder);
        let installed = installed(&Layout::of(&folder.join("bazhen-daemon")))?;
        assert_eq!(installed.folder, folder.to_string_lossy());
        let problem = installed.problem.unwrap_or_default();
        Some((installed.by, problem.replace(&installed.folder, "<folder>")))
    }

    fn says(text: &str) -> (Option<InstalledBy>, String) {
        read("bazhen", |folder| {
            fs::write(folder.join(INSTALL_FILE), text).unwrap();
        })
        .unwrap()
    }

    #[test]
    fn reads_each_of_those_who_install_bazhen_whatever_else_the_file_says() {
        let by = ["app", "homebrew", "npm", "cargo", "archive"]
            .map(|by| says(&format!(r#"{{"by": "{by}", "at": [1]}}"#)));
        assert_eq!(
            by,
            [
                InstalledBy::App,
                InstalledBy::Homebrew,
                InstalledBy::Npm,
                InstalledBy::Cargo,
                InstalledBy::Archive,
            ]
            .map(|by| (Some(by), String::new()))
        );
    }

    #[test]
    fn takes_an_install_with_no_file_for_nobodys_it_knows_and_finds_nothing_wrong_with_it() {
        assert_eq!(read("bazhen", |_| {}), Some((None, String::new())));
    }

    #[test]
    fn says_what_is_wrong_with_a_file_that_is_broken_or_names_somebody_else() {
        let unknown = "<folder>/install.json names nobody this Bazhen knows";
        assert_eq!(
            [
                says(r#"{"by": "snap"}"#),
                says(r#"{"by": null}"#),
                says("{}"),
                says("[]"),
            ],
            [unknown; 4].map(|why| (None, why.to_owned()))
        );
        let (by, why) = says(r#"{"by": "#);
        assert_eq!(by, None);
        assert!(
            why.starts_with("<folder>/install.json isn't JSON: "),
            "{why}"
        );
    }

    #[test]
    fn waits_for_no_pipe_and_reads_no_folder_or_file_without_end_in_its_place() {
        let pipe = read("bazhen", |folder| {
            let pipe = folder.join(INSTALL_FILE);
            let made = std::process::Command::new("mkfifo").arg(pipe).status();
            assert!(made.unwrap().success());
        });
        let folder = read("bazhen", |folder| {
            fs::create_dir(folder.join(INSTALL_FILE)).unwrap();
        });
        let endless = says(&format!(r#"{{"by": "app"}}{}"#, " ".repeat(64 * 1024)));
        let cant = |why: &str| (None, format!("<folder>/install.json can't be read: {why}"));
        assert_eq!(
            [pipe.unwrap(), folder.unwrap(), endless],
            [
                cant("it isn't a file"),
                cant("it isn't a file"),
                cant("it is too long")
            ]
        );
    }

    #[test]
    fn takes_cargos_bin_for_cargos_only_where_its_list_has_a_bazhen() {
        let with = |folder: &str, list: &str| {
            let list = format!("[v1]\n{list}\n");
            read(folder, |folder| {
                fs::write(folder.with_file_name(CARGO_LIST), list).unwrap();
            })
        };
        let ours = r#""bazhen 0.2.0 (registry+https://github.com/rust-lang/crates.io-index)" = ["bazhen"]"#;
        let others = r#""bazhen-like 0.2.0 (registry+x)" = ["bazhen-like"]"#;
        assert_eq!(
            [
                with("cargo/bin", ours),
                with("cargo/bin", others),
                with("cargo/bin", "= broken"),
                with("cargo/tools", ours),
            ],
            [Some(InstalledBy::Cargo), None, None, None].map(|by| Some((by, String::new())))
        );
    }

    #[test]
    fn names_the_bazhen_that_runs_by_its_folder_and_tells_a_checkout_from_an_install() {
        let dir = TempDir::new("installed-this");
        let named = |folder: &str, file: Option<&str>| {
            let folder = dir.path().join(folder);
            fs::create_dir_all(&folder).unwrap();
            if let Some(file) = file {
                fs::write(folder.join(INSTALL_FILE), file).unwrap();
            }
            let this = this(&folder.join("bazhen-daemon"), "0.2.0");
            assert_eq!(
                (this.version, this.folder),
                ("0.2.0".to_owned(), folder.to_string_lossy().into_owned())
            );
            (this.by, this.checkout)
        };
        assert_eq!(
            [
                named("brew", Some(r#"{"by": "homebrew"}"#)),
                named("unknown", None),
                named("target/release", None),
            ],
            [
                (Some(InstalledBy::Homebrew), false),
                (None, false),
                (None, true)
            ]
        );
    }

    #[test]
    fn says_nothing_of_a_checkout() {
        assert_eq!(read("target/release", |_| {}), None);
    }
}
