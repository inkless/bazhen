//! The notebook's folder under its former name, `<data>/bank`, settled once on start: moved to
//! the notebook's place, removed when empty, or refused, so that nothing in it is lost or left
//! behind.

use std::io::ErrorKind;
use std::path::Path;

/// Moves `<data>/bank` to `notebook` when that is the default `<data>/notebook` and doesn't
/// exist yet, and removes it when it is empty. A notebook set to `<data>/bank` itself is where it
/// should be, and is left alone. Runs only under the start-up lock, so no other daemon moves it at
/// the same time.
///
/// # Errors
///
/// The message to refuse to start with, naming both folders, when it is there and can't be
/// settled: it is a link or not a folder, can't be read, is empty and can't be removed, or holds
/// something while the notebook is set elsewhere or already exists, or the move fails. Both are
/// left as they were.
pub(crate) fn settle(data: &Path, notebook: &Path) -> Result<(), String> {
    let old = data.join("bank");
    if notebook == old {
        return Ok(());
    }
    let refuse = |why: String| {
        Err(format!(
            "bazhen won't start: {} is the notebook's folder under its former name, and {why}: \
             move what it holds into {}, then remove it",
            old.display(),
            notebook.display()
        ))
    };
    let meta = match std::fs::symlink_metadata(&old) {
        Ok(meta) => meta,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(()),
        Err(err) => return refuse(format!("it can't be read: {err}")),
    };
    if meta.file_type().is_symlink() {
        return refuse("it is a link, which bazhen doesn't follow".to_owned());
    }
    if !meta.is_dir() {
        return refuse("it isn't a folder".to_owned());
    }
    let empty = match std::fs::read_dir(&old) {
        Ok(mut entries) => entries.next().is_none(),
        Err(err) => return refuse(format!("it can't be read: {err}")),
    };
    if empty {
        return std::fs::remove_dir(&old)
            .or_else(|err| refuse(format!("it can't be removed: {err}")));
    }
    if notebook != data.join("notebook") {
        return refuse("the notebook is set to another folder".to_owned());
    }
    match std::fs::symlink_metadata(notebook) {
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        Ok(_) => return refuse("the notebook's folder is already there".to_owned()),
        Err(err) => return refuse(format!("the notebook's folder can't be read: {err}")),
    }
    std::fs::rename(&old, notebook).or_else(|err| refuse(format!("it can't be moved: {err}")))
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    use super::*;

    /// A data folder of the test's own, removed when the test ends, whether or not it passed.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let dir =
                std::env::temp_dir().join(format!("bz-former-{name}-{}-{n}", std::process::id()));
            std::fs::create_dir(&dir).unwrap();
            Self(dir)
        }

        fn old(&self) -> PathBuf {
            self.0.join("bank")
        }

        fn new_place(&self) -> PathBuf {
            self.0.join("notebook")
        }

        /// The former folder, holding one file.
        fn with_old(name: &str) -> Self {
            let dir = Self::new(name);
            std::fs::create_dir(dir.old()).unwrap();
            std::fs::write(dir.old().join("plan.md"), "kept").unwrap();
            dir
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            // A directory left in the temp dir costs nothing a test would see.
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Whether a mode can stop this process. Root reads, writes and removes past any mode, so a
    /// test that needs a mode to refuse it returns early as root, as nothing would refuse it.
    fn modes_bind() -> bool {
        !rustix::process::geteuid().is_root()
    }

    fn holds_the_file(dir: &Path) -> bool {
        std::fs::read_to_string(dir.join("plan.md")).is_ok_and(|text| text == "kept")
    }

    fn refusal(dir: &TempDir, notebook: &Path, why: &str) -> Result<(), String> {
        Err(format!(
            "bazhen won't start: {} is the notebook's folder under its former name, and {why}: \
             move what it holds into {}, then remove it",
            dir.old().display(),
            notebook.display()
        ))
    }

    #[test]
    fn leaves_a_data_folder_with_no_former_folder_as_it_is() {
        let dir = TempDir::new("absent");
        assert_eq!(settle(&dir.0, &dir.new_place()), Ok(()));
        assert!(!dir.new_place().exists());
    }

    #[test]
    fn removes_an_empty_former_folder() {
        let dir = TempDir::new("empty");
        std::fs::create_dir(dir.old()).unwrap();
        assert_eq!(settle(&dir.0, &dir.new_place()), Ok(()));
        assert!(!dir.old().exists());
    }

    #[test]
    fn moves_a_former_folder_with_what_it_holds_to_the_notebook_s_default_place() {
        let dir = TempDir::with_old("moved");
        assert_eq!(settle(&dir.0, &dir.new_place()), Ok(()));
        assert!(!dir.old().exists());
        assert!(holds_the_file(&dir.new_place()));
    }

    #[test]
    fn refuses_to_move_onto_a_notebook_already_there_and_leaves_both() {
        let dir = TempDir::with_old("present");
        std::fs::create_dir(dir.new_place()).unwrap();
        assert_eq!(
            settle(&dir.0, &dir.new_place()),
            refusal(
                &dir,
                &dir.new_place(),
                "the notebook's folder is already there"
            )
        );
        assert!(holds_the_file(&dir.old()));
        assert_eq!(std::fs::read_dir(dir.new_place()).unwrap().count(), 0);
    }

    #[test]
    fn refuses_when_the_move_fails_and_leaves_the_former_folder() {
        if !modes_bind() {
            return;
        }
        let dir = TempDir::with_old("failing");
        std::fs::set_permissions(&dir.0, std::fs::Permissions::from_mode(0o555)).unwrap();
        let settled = settle(&dir.0, &dir.new_place());
        std::fs::set_permissions(&dir.0, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            settled,
            refusal(
                &dir,
                &dir.new_place(),
                "it can't be moved: Permission denied (os error 13)"
            )
        );
        assert!(holds_the_file(&dir.old()));
        assert!(!dir.new_place().exists());
    }

    #[test]
    fn refuses_to_guess_when_the_notebook_is_set_to_another_folder() {
        let dir = TempDir::with_old("custom");
        let elsewhere = dir.0.join("elsewhere");
        assert_eq!(
            settle(&dir.0, &elsewhere),
            refusal(&dir, &elsewhere, "the notebook is set to another folder")
        );
        assert!(holds_the_file(&dir.old()));
        assert!(!elsewhere.exists());
    }

    #[test]
    fn refuses_a_former_folder_that_is_a_link_without_following_it() {
        let dir = TempDir::new("link");
        let target = dir.0.join("target");
        std::fs::create_dir(&target).unwrap();
        std::os::unix::fs::symlink(&target, dir.old()).unwrap();
        assert_eq!(
            settle(&dir.0, &dir.new_place()),
            refusal(
                &dir,
                &dir.new_place(),
                "it is a link, which bazhen doesn't follow"
            )
        );
        assert!(
            std::fs::symlink_metadata(dir.old())
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert!(target.exists());
        assert!(!dir.new_place().exists());
    }

    #[test]
    fn refuses_a_former_folder_that_is_a_file_and_leaves_it() {
        let dir = TempDir::new("file");
        std::fs::write(dir.old(), "kept").unwrap();
        assert_eq!(
            settle(&dir.0, &dir.new_place()),
            refusal(&dir, &dir.new_place(), "it isn't a folder")
        );
        assert_eq!(std::fs::read_to_string(dir.old()).unwrap(), "kept");
        assert!(!dir.new_place().exists());
    }

    #[test]
    fn leaves_a_former_folder_the_notebook_is_set_to() {
        let dir = TempDir::with_old("set-to-it");
        assert_eq!(settle(&dir.0, &dir.old()), Ok(()));
        assert!(holds_the_file(&dir.old()));
        assert!(!dir.new_place().exists());
    }

    #[test]
    fn refuses_a_former_folder_it_can_t_read_and_leaves_it() {
        if !modes_bind() {
            return;
        }
        let dir = TempDir::with_old("unreadable");
        std::fs::set_permissions(dir.old(), std::fs::Permissions::from_mode(0o000)).unwrap();
        let settled = settle(&dir.0, &dir.new_place());
        std::fs::set_permissions(dir.old(), std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            settled,
            refusal(
                &dir,
                &dir.new_place(),
                "it can't be read: Permission denied (os error 13)"
            )
        );
        assert!(holds_the_file(&dir.old()));
        assert!(!dir.new_place().exists());
    }

    #[test]
    fn refuses_an_empty_former_folder_it_can_t_remove_and_leaves_it() {
        if !modes_bind() {
            return;
        }
        let dir = TempDir::new("unremovable");
        std::fs::create_dir(dir.old()).unwrap();
        std::fs::set_permissions(&dir.0, std::fs::Permissions::from_mode(0o555)).unwrap();
        let settled = settle(&dir.0, &dir.new_place());
        std::fs::set_permissions(&dir.0, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            settled,
            refusal(
                &dir,
                &dir.new_place(),
                "it can't be removed: Permission denied (os error 13)"
            )
        );
        assert!(dir.old().is_dir());
    }

    #[test]
    fn removes_an_empty_former_folder_when_the_notebook_is_set_elsewhere() {
        let dir = TempDir::new("empty-elsewhere");
        std::fs::create_dir(dir.old()).unwrap();
        let elsewhere = dir.0.join("elsewhere");
        assert_eq!(settle(&dir.0, &elsewhere), Ok(()));
        assert!(!dir.old().exists());
        assert!(!elsewhere.exists());
    }
}
