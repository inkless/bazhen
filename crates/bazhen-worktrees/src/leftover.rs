//! What a checkout that failed left in a worktree's place. It is moved out of it before it is deleted,
//! so one whose deletion is cut off holds up no later start there.

use std::hash::{BuildHasher as _, Hasher as _, RandomState};
use std::path::{Path, PathBuf};

use bazhen_fs_trust::{open_beneath, rename_beneath};

/// What the name such a folder is given begins with; 16 hex digits drawn at random end it. It stands
/// beside the place it was in, where a person may keep folders too.
const NAME: &str = ".bazhen-failed-checkout-";

/// Whether `name` is one [`moved`] gives.
pub(crate) fn is_name(name: &str) -> bool {
    name.strip_prefix(NAME).is_some_and(|drawn| {
        drawn.len() == 16
            && drawn
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    })
}

/// Moves the folder `within` in `root` out of its place, and answers where it then is: still there, if
/// it can't be moved, as through a link.
pub(crate) fn moved(root: &Path, within: &Path) -> PathBuf {
    let drawn = RandomState::new().build_hasher().finish();
    let beside = within.with_file_name(format!("{NAME}{drawn:016x}"));
    let now = rename_beneath(root, within, &beside).map_or(within, |()| &beside);
    root.join(now)
}

/// Deletes each folder in `beside`, a folder in `root`, that [`moved`] moved there. No link is
/// followed, to `beside` or in it.
pub(crate) fn clear(root: &Path, beside: &Path) {
    if open_beneath(root, beside).is_err() {
        return;
    }
    let held = std::fs::read_dir(root.join(beside));
    for held in held.into_iter().flatten().flatten() {
        let ours = held.file_name().to_str().is_some_and(is_name)
            && held.file_type().is_ok_and(|kind| kind.is_dir());
        if ours {
            // One that stays holds nothing up.
            let _ = std::fs::remove_dir_all(held.path());
        }
    }
}
