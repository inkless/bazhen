//! The folder each project's agents may use in the one served: made, found, moved, and what is in it.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bazhen_fs_trust::{folder_beneath, rename_beneath};
use bazhen_protocol::folders::{FolderFile, FolderFiles};

use crate::keep::{Rule, Skips, copied_from};
use crate::listing::{self, By, Everything, Extent, Level, Reach};
use crate::reading::FileReader;

/// A folder, given the one whose files the daemon serves and an agent's project, empty for an agent
/// in none ([`Layer::folder`]).
pub type FolderOf = fn(&Path, &str) -> PathBuf;

/// The folder each agent may use beyond the one it is launched in, as the layer that gives one
/// names it.
#[derive(Debug, Clone, Default)]
pub struct Folders(Option<FoldersOf>);

/// What a layer's folders are found and listed by.
#[derive(Clone)]
struct FoldersOf {
    of: FolderOf,
    served: PathBuf,
    /// Answers the rules old versions are kept by, asked at each list.
    rules: KeptBy,
    skips: Skips,
}

/// The folder served, as it is at one look.
struct ServedNow<'a> {
    /// Its canonical path.
    root: PathBuf,
    /// What old versions are kept by.
    rules: Arc<[Rule]>,
    skips: &'a Skips,
}

impl ServedNow<'_> {
    fn by(&self) -> By<'_> {
        By {
            rules: &self.rules,
            skips: self.skips,
        }
    }
}

impl fmt::Debug for FoldersOf {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FoldersOf")
            .field("served", &self.served)
            .finish_non_exhaustive()
    }
}

/// Answers the rules old versions are kept by, as they are when it is asked.
pub type KeptBy = Arc<dyn Fn() -> Arc<[Rule]> + Send + Sync>;

impl Folders {
    /// In `served`, as `of` says which folder of it is a project's, with those left out that `skips`
    /// says; none without an `of`.
    #[must_use]
    pub fn new(of: Option<FolderOf>, served: &Path, skips: Skips) -> Self {
        Self(of.map(|of| FoldersOf {
            of,
            served: served.to_owned(),
            rules: Arc::new(|| Arc::new([])),
            skips,
        }))
    }

    /// The same, with old versions told by the rules `rules` answers.
    #[must_use]
    pub fn kept_by(self, rules: KeptBy) -> Self {
        Self(self.0.map(|given| FoldersOf { rules, ..given }))
    }

    /// The folder of an agent in `project`, made if it isn't there. One it can't be given is said in
    /// the daemon's log, and its agent goes without: it can still do its work.
    pub fn of(&self, project: &str) -> Option<String> {
        let FoldersOf { of, served, .. } = self.0.as_ref()?;
        made(*of, served, project, Path::new(""))
            .inspect_err(|err| {
                tracing::warn!(
                    "bazhen: an agent of project {project:?} goes without a folder: {err}"
                );
            })
            .ok()
    }

    /// The folder at `below`, plain names, in that of an agent in `project`, empty for none, with
    /// each part made that isn't there. None where no layer gives agents a folder. It writes to the
    /// disk, so never call it on the async threads.
    ///
    /// # Errors
    ///
    /// Why it can't be made, as a part of it that is a link; the parts before that one stay.
    pub fn make(&self, project: &str, below: &Path) -> std::io::Result<Option<String>> {
        let Some(FoldersOf { of, served, .. }) = &self.0 else {
            return Ok(None);
        };
        made(*of, served, project, below).map(Some)
    }

    /// The folder [`Folders::make`] would make, where it is there already.
    #[must_use]
    pub fn there(&self, project: &str, below: &Path) -> Option<String> {
        let FoldersOf { of, served, .. } = self.0.as_ref()?;
        let folder = of(&served.canonicalize().ok()?, project).join(below);
        // An empty `below` would leave a slash at the end.
        let folder: PathBuf = folder.components().collect();
        let same = folder.is_dir() && folder.canonicalize().ok()? == folder;
        folder.into_os_string().into_string().ok().filter(|_| same)
    }

    /// The full path of the folder at `at`, plain names below the one served, whether it is there or
    /// not; none where no layer gives agents a folder. It reads the disk, so never call it on the
    /// async threads.
    ///
    /// # Errors
    ///
    /// The disk's own, or [`std::io::ErrorKind::NotADirectory`] where a part of it is there and is a
    /// link or a file.
    pub fn way_to(&self, at: &Path) -> std::io::Result<Option<String>> {
        use std::io::{Error, ErrorKind};
        let Some(FoldersOf { served, .. }) = &self.0 else {
            return Ok(None);
        };
        let mut way = match served.canonicalize() {
            Err(err) if err.kind() == ErrorKind::NotFound => served.clone(),
            served => served?,
        };
        let mut is_there = true;
        for part in at {
            way.push(part);
            if !is_there {
                continue;
            }
            match way.symlink_metadata() {
                Ok(found) if found.is_dir() => {}
                Ok(_) => return Err(ErrorKind::NotADirectory.into()),
                Err(err) if err.kind() == ErrorKind::NotFound => is_there = false,
                Err(err) => return Err(err),
            }
        }
        let way = way.into_os_string().into_string();
        way.map(Some)
            .map_err(|_| Error::other("its path isn't UTF-8"))
    }

    /// Moves the folder [`Folders::make`] would make for `from` to the one it would make for `to`, each a
    /// project and the path below its agents' folder, and answers where it then is; none where no layer
    /// gives agents a folder. It replaces nothing and follows no link. It writes to the disk, so never
    /// call it on the async threads.
    ///
    /// # Errors
    ///
    /// Why it can't be moved, as anything already at `to`: it is then still where it was.
    pub fn rename(
        &self,
        from: (&str, &Path),
        to: (&str, &Path),
    ) -> std::io::Result<Option<String>> {
        let Some(FoldersOf { of, served, .. }) = &self.0 else {
            return Ok(None);
        };
        let (project, below) = to;
        let (Some(beside), Some(name)) = (below.parent(), below.file_name()) else {
            return Err(std::io::ErrorKind::InvalidInput.into());
        };
        let folder = Path::new(&made(*of, served, project, beside)?).join(name);
        let folder = folder.into_os_string().into_string();
        let folder = folder.map_err(|_| std::io::Error::other("its path isn't UTF-8"))?;
        let path = |(project, below): (&str, &Path)| of(Path::new(""), project).join(below);
        rename_beneath(&served.canonicalize()?, &path(from), &path(to))?;
        Ok(Some(folder))
    }

    /// The files in the folder [`Folders::make`] would make, those named in `first` before any
    /// other. It reads the disk, so never call it on the async threads.
    ///
    /// # Errors
    ///
    /// The disk's own error, but for a folder closed to the daemon: that one may hold more.
    pub fn files(
        &self,
        project: &str,
        below: &Path,
        first: &[&str],
    ) -> std::io::Result<FolderFiles> {
        let Some(FoldersOf { of, .. }) = &self.0 else {
            return Ok(FolderFiles::default());
        };
        let folder = of(Path::new(""), project).join(below);
        self.files_at(&folder, Reach::Whole, first)
    }

    /// The files in the folder at `at`, plain names below the one served, or in that one where it is
    /// empty, as far as `reach` says, those named in `first` before any other. It reads the disk, so
    /// never call it on the async threads.
    ///
    /// # Errors
    ///
    /// The disk's own error, but for a folder closed to the daemon: that one may hold more.
    pub fn files_at(
        &self,
        at: &Path,
        reach: Reach,
        first: &[&str],
    ) -> std::io::Result<FolderFiles> {
        let Some(now) = self.served()? else {
            return Ok(FolderFiles::default());
        };
        listing::list(&now.root, at, reach, first, now.by())
    }

    /// The plain file at `path` as [`Folders::files_at`] lists it in the folder at `at`, which it is
    /// below, also where that list leaves it out; none where no such file is there, or only through a
    /// link. It reads the disk, so never call it on the async threads.
    ///
    /// # Errors
    ///
    /// The disk's own error.
    pub fn file_at(&self, at: &Path, path: &Path) -> std::io::Result<Option<FolderFile>> {
        let now = self.served()?;
        Ok(now.and_then(|now| listing::one(&now.root, at, path, now.by())))
    }

    /// What is directly in the folder at `at`, a path below the one served, a part at a time: folders
    /// first, each kind in the order of what `key` makes of each name, after the row `after` names, a
    /// folder's name with a slash at its end. None where no such folder is there, or only through a
    /// link, or no list shows what is in it. It reads the disk, so never call it on the async threads.
    ///
    /// # Errors
    ///
    /// The disk's own error.
    pub fn level_at<K: Ord>(
        &self,
        at: &Path,
        after: Option<&str>,
        key: impl Fn(&str) -> K,
    ) -> std::io::Result<Option<Level>> {
        let Some(now) = self.served()? else {
            return Ok(None);
        };
        listing::level(&now.root, at, after, key, now.by())
    }

    /// Every folder below the one served that holds a file, as [`Folders::files_at`] lists each:
    /// `whole` says of a folder, by its path there, whether all below it is one. Those that aren't
    /// come first, then the others, the one changed last first. It reads the disk, so never call it
    /// on the async threads.
    ///
    /// # Errors
    ///
    /// The disk's own error, but for a folder closed to the daemon: there may be more there.
    pub fn everything(
        &self,
        whole: impl Fn(&Path) -> bool,
        first: &[&str],
    ) -> std::io::Result<Everything> {
        self.everything_within(Extent::of(listing::EVERYTHING), whole, first, || true)
    }

    /// As [`Folders::everything`], but as far as `extent` says, and no further once `goes_on`, asked
    /// before each folder, says no.
    ///
    /// # Errors
    ///
    /// As [`Folders::everything`]'s.
    pub fn everything_within(
        &self,
        extent: Extent,
        whole: impl Fn(&Path) -> bool,
        first: &[&str],
        goes_on: impl Fn() -> bool,
    ) -> std::io::Result<Everything> {
        let Some(now) = self.served()? else {
            return Ok(Everything::default());
        };
        let (root, by) = (&now.root, now.by());
        let now = std::time::SystemTime::now();
        listing::everything(extent, root, whole, first, by, now, goes_on)
    }

    /// What reads the files of the folder served; none where it isn't there, or no layer gives agents
    /// a folder in it.
    ///
    /// # Errors
    ///
    /// The disk's own error.
    pub fn reader(&self) -> std::io::Result<Option<FileReader>> {
        Ok(self.served()?.map(|now| FileReader::of(now.root)))
    }

    /// Which folders under the one served are left out.
    pub fn skips(&self) -> Skips {
        let given = self.0.as_ref();
        given.map_or_else(Skips::default, |given| given.skips.clone())
    }

    /// The folder served; none where it isn't there, or no layer gives agents a folder in it.
    fn served(&self) -> std::io::Result<Option<ServedNow<'_>>> {
        let Some(FoldersOf {
            served,
            rules,
            skips,
            ..
        }) = &self.0
        else {
            return Ok(None);
        };
        match served.canonicalize() {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            served => Ok(Some(ServedNow {
                root: served?,
                rules: rules(),
                skips,
            })),
        }
    }

    /// The file that the one at `path`, below the folder served, holds old versions of, by the rules
    /// in force; none for a file that is no copy.
    #[must_use]
    pub fn copied_from(&self, path: &Path) -> Option<PathBuf> {
        copied_from(&(self.0.as_ref()?.rules)(), path)
    }

    /// What follows `/v1/files/` in the address of the plain file at `path`, plain names below the
    /// folder served; none where no such file is there, or only through a link. It reads the disk, so
    /// never call it on the async threads.
    #[must_use]
    pub fn address_of(&self, path: &Path) -> Option<String> {
        let served = self.0.as_ref()?.served.canonicalize().ok()?;
        let file = bazhen_fs_trust::open_beneath(&served, path).ok()?;
        file.metadata()
            .ok()?
            .is_file()
            .then(|| listing::address(path))?
    }
}

/// The folder at `below` in the one `of` names under `served`, made if it isn't there. `served` may
/// be a link, as the user may keep it elsewhere, but no part below it: whoever can write there could
/// point one anywhere.
fn made(of: FolderOf, served: &Path, project: &str, below: &Path) -> std::io::Result<String> {
    use std::io::{Error, ErrorKind};
    std::fs::create_dir_all(served)?;
    let served = served.canonicalize()?;
    // An empty `below` would leave a slash at the end.
    let at: PathBuf = of(&served, project).join(below).components().collect();
    let below = at.strip_prefix(&served).map_err(Error::other)?;
    folder_beneath(&served, below).map_err(|err| {
        let link = err.raw_os_error() == Some(rustix::io::Errno::LOOP.raw_os_error());
        if link || err.kind() == ErrorKind::NotADirectory {
            let barred = format!("a part of {} is a link or a file", at.display());
            return Error::other(barred);
        }
        if err.kind() == ErrorKind::CrossesDevices {
            let apart = format!("a part of {} is on another disk", at.display());
            return Error::other(apart);
        }
        err
    })?;
    // A disk may take capitals and small letters for the same, as macOS's does.
    if at.canonicalize()? != at {
        let taken = format!("{} is there in other capitals", at.display());
        return Err(Error::other(taken));
    }
    at.into_os_string()
        .into_string()
        .map_err(|_| Error::other("its path isn't UTF-8"))
}
