//! The command in the person's terminals: a link in `~/.local/bin` that leads through the one in use.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::os::unix::fs::symlink;
use std::path::{Component, Path, PathBuf};

use crate::Failed;
use crate::places::{FRESH, Places};
use crate::put::relinked;

/// What has the command's name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Name {
    Free,
    /// A link into this install.
    Ours,
    /// Something else, and where it leads if it is a link.
    Taken(Option<PathBuf>),
}

/// What has the name of the command at `places`.
pub fn name_of(places: &Places) -> Name {
    whose(&places.command, &places.root)
}

fn whose(path: &Path, root: &Path) -> Name {
    // Where it can't be looked for, making it fails, and says why.
    let Ok(found) = path.symlink_metadata() else {
        return Name::Free;
    };
    if !found.is_symlink() {
        return Name::Taken(None);
    }
    let Ok(to) = fs::read_link(path) else {
        return Name::Taken(None);
    };
    let to = plain(&path.parent().unwrap_or(Path::new("/")).join(to));
    if to != root && to.starts_with(root) {
        Name::Ours
    } else {
        Name::Taken(Some(to))
    }
}

/// `path` without its `.` and `..`, links not followed: it may lead to nothing any more.
fn plain(path: &Path) -> PathBuf {
    let mut plain = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                plain.pop();
            }
            part => plain.push(part),
        }
    }
    plain
}

/// Puts the command where terminals may find it, and says what had its name. Whatever isn't this
/// install's stays.
///
/// # Errors
///
/// Why it can't be written; what was there is then as it was.
pub fn link(places: &Places) -> Result<Name, Failed> {
    let name = name_of(places);
    let command = &places.command;
    let to = places.in_use("bazhen");
    let folder = command.parent().unwrap_or(Path::new("/"));
    let made = match name {
        Name::Taken(_) => Ok(()),
        Name::Ours => {
            // Among the person's own programs, so by a name that none of theirs has.
            let mut fresh = OsString::from(".");
            fresh.push(places.root.file_name().unwrap_or_default());
            fresh.push(FRESH);
            let fresh = folder.join(fresh);
            if whose(&fresh, &places.root) == Name::Ours {
                let _ = fs::remove_file(&fresh);
            }
            relinked(&to, command, &fresh)
        }
        Name::Free => match fs::create_dir_all(folder) {
            // A file is there: the link then fails for that, in words that the person is told.
            Err(why) if why.kind() != io::ErrorKind::AlreadyExists => Err(why),
            _ => symlink(&to, command),
        },
    };
    made.map(|()| name).map_err(Failed::at(command))
}

/// Which `bazhen` a terminal runs whose `PATH` is asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reached {
    /// The command of this install.
    Ours,
    /// Another, which comes first.
    Another(PathBuf),
    /// None.
    Nothing,
}

/// Which `bazhen` is run by its name where `path` is the `PATH`, the command at `places` being there.
pub fn reached(places: &Places, path: Option<&OsStr>) -> Reached {
    let ours = places.command.canonicalize().ok();
    for entry in std::env::split_paths(path.unwrap_or_default()) {
        let named = entry.join("bazhen");
        let Ok(found) = named.canonicalize() else {
            continue;
        };
        if Some(&found) == ours.as_ref() {
            return Reached::Ours;
        }
        let runs = rustix::fs::access(&found, rustix::fs::Access::EXEC_OK).is_ok();
        if runs && found.is_file() {
            return Reached::Another(named);
        }
    }
    Reached::Nothing
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;
    use crate::testing::{TempDir, names};

    /// A home whose `~/.local/bin` is there.
    fn home(name: &str) -> (TempDir, Places, PathBuf) {
        let dir = TempDir::new(name);
        let places = Places::of_home(dir.path());
        let folder = places.command.parent().unwrap().to_owned();
        fs::create_dir_all(&folder).unwrap();
        (dir, places, folder)
    }

    #[test]
    fn leads_through_the_version_in_use_and_is_put_right_where_it_led_into_the_install() {
        let (_dir, places, folder) = home("link");
        assert_eq!(link(&places).unwrap(), Name::Free);
        let to = places.root.join("current/bazhen");
        assert_eq!(fs::read_link(&places.command).unwrap(), to);
        fs::remove_file(&places.command).unwrap();
        symlink(places.root.join("0.0.9/bazhen"), &places.command).unwrap();
        // One that an install cut short left, and one of the person's.
        symlink(
            "../share/bazhen-versions/0.0.9/bazhen",
            folder.join(".bazhen-versions.new"),
        )
        .unwrap();
        fs::write(folder.join("bazhen.new"), "the person's").unwrap();
        assert_eq!(link(&places).unwrap(), Name::Ours);
        assert_eq!(fs::read_link(&places.command).unwrap(), to);
        assert_eq!(names(&folder), ["bazhen", "bazhen.new"]);
    }

    #[test]
    fn makes_its_folder_where_there_is_none() {
        let dir = TempDir::new("no-bin");
        let places = Places::of_home(dir.path());
        assert_eq!(link(&places).unwrap(), Name::Free);
        assert_eq!(name_of(&places), Name::Ours);
    }

    #[test]
    fn leaves_whatever_else_has_the_name_and_says_where_it_leads() {
        let (dir, places, _folder) = home("taken");
        let alike = dir.path().join(".local/share/bazhen-versions-2/b");
        fs::write(&places.command, "another").unwrap();
        assert_eq!(link(&places).unwrap(), Name::Taken(None));
        assert_eq!(fs::read_to_string(&places.command).unwrap(), "another");
        for to in [PathBuf::from("/opt/bazhen"), alike] {
            fs::remove_file(&places.command).unwrap();
            symlink(&to, &places.command).unwrap();
            assert_eq!(link(&places).unwrap(), Name::Taken(Some(to.clone())));
            assert_eq!(fs::read_link(&places.command).unwrap(), to);
        }
        fs::remove_file(&places.command).unwrap();
        symlink("../../src/built/bazhen", &places.command).unwrap();
        let built = dir.path().join("src/built/bazhen");
        assert_eq!(name_of(&places), Name::Taken(Some(built)));
    }

    #[test]
    fn a_file_of_the_persons_by_the_passing_name_stays_and_so_does_the_command() {
        let (_dir, places, folder) = home("passing");
        let before = places.root.join("0.0.9/bazhen");
        let fresh = folder.join(".bazhen-versions.new");
        symlink(&before, &places.command).unwrap();
        fs::write(&fresh, "the person's").unwrap();
        link(&places).unwrap_err();
        assert_eq!(fs::read_to_string(&fresh).unwrap(), "the person's");
        assert_eq!(fs::read_link(&places.command).unwrap(), before);
    }

    #[test]
    fn says_the_place_and_the_reason_where_its_folder_is_a_file_or_may_not_be_written() {
        let (_dir, places, folder) = home("why");
        let why = |why: &str| format!("{} can't be written: {why}.", places.command.display());
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o555)).unwrap();
        // Root writes there all the same.
        if !rustix::process::geteuid().is_root() {
            let said = link(&places).unwrap_err().to_string();
            assert_eq!(said, why("you may not write there"));
        }
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
        fs::remove_dir(&folder).unwrap();
        fs::write(&folder, "the person's").unwrap();
        let said = link(&places).unwrap_err().to_string();
        assert_eq!(said, why("a file is where a folder has to be"));
    }

    #[test]
    fn a_terminal_reaches_the_first_on_its_path_that_can_be_run() {
        let (dir, places, folder) = home("reached");
        let other = dir.path().join("other");
        for at in [&other, &places.root.join("current")] {
            fs::create_dir_all(at).unwrap();
            fs::write(at.join("bazhen"), "").unwrap();
        }
        fs::set_permissions(places.in_use("bazhen"), fs::Permissions::from_mode(0o755)).unwrap();
        link(&places).unwrap();
        let on = |entries: &[&Path]| {
            let path = std::env::join_paths(entries).unwrap();
            reached(&places, Some(&path))
        };
        assert_eq!(on(&[&other, &folder]), Reached::Ours);
        let runs = fs::Permissions::from_mode(0o755);
        fs::set_permissions(other.join("bazhen"), runs).unwrap();
        assert_eq!(
            on(&[&other, &folder]),
            Reached::Another(other.join("bazhen"))
        );
        assert_eq!(on(&[&folder.join("../bin"), &other]), Reached::Ours);
        assert_eq!(on(&[dir.path()]), Reached::Nothing);
        assert_eq!(reached(&places, None), Reached::Nothing);
    }
}
