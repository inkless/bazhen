//! Why a step of an install failed, in words for the person.

use std::io;
use std::path::PathBuf;

use rustix::io::Errno;

/// Why an install couldn't be done. Nothing that counted before is changed then.
#[derive(Debug, thiserror::Error)]
pub enum Failed {
    /// A place that can't be written.
    #[error("{} can't be written: {}", .path.display(), plain(.why))]
    At { path: PathBuf, why: io::Error },
    /// A file that is to be copied and can't be read.
    #[error("{} can't be read: {why}", .path.display())]
    Unread { path: PathBuf, why: io::Error },
    #[error("{0:?} isn't a version")]
    NoVersion(String),
    #[error("{} isn't what was copied to it", .0.display())]
    Differs(PathBuf),
    #[error("another install or update of Bazhen is under way; try again once it is done")]
    Busy,
}

impl Failed {
    /// `why`, of the place `path`.
    pub(crate) fn at(path: impl Into<PathBuf>) -> impl FnOnce(io::Error) -> Self {
        let path = path.into();
        move |why| Self::At { path, why }
    }
}

/// `why` in plain words, where the person can do something about it; else as the system says it.
fn plain(why: &io::Error) -> String {
    let said = match Errno::from_io_error(why) {
        Some(Errno::NOSPC) => "the disk is full.",
        Some(Errno::DQUOT) => "your share of the disk is used up.",
        Some(Errno::ACCESS | Errno::PERM) => "you may not write there.",
        Some(Errno::ROFS) => "that disk can only be read.",
        Some(Errno::NOTDIR) => "a file is where a folder has to be.",
        _ => return why.to_string(),
    };
    said.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_place_and_what_is_wrong_with_it() {
        let said = |errno: Errno| Failed::at("/h/versions")(errno.into()).to_string();
        assert_eq!(
            [
                Errno::NOSPC,
                Errno::DQUOT,
                Errno::ACCESS,
                Errno::PERM,
                Errno::ROFS,
                Errno::NOTDIR
            ]
            .map(said),
            [
                "/h/versions can't be written: the disk is full.",
                "/h/versions can't be written: your share of the disk is used up.",
                "/h/versions can't be written: you may not write there.",
                "/h/versions can't be written: you may not write there.",
                "/h/versions can't be written: that disk can only be read.",
                "/h/versions can't be written: a file is where a folder has to be.",
            ]
        );
        assert!(said(Errno::IO).starts_with("/h/versions can't be written: "));
    }
}
