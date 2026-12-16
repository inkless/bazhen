//! What the gallery brings back out of its container into the worktree: its screenshot baselines,
//! which `make gallery-baselines` writes afresh, and the report of a run, with each failed
//! screenshot's expected, actual and diff. Nothing else of a container reaches the host.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::Refused;

/// Where the gallery's baselines are, beneath the worktree's top.
pub const SNAPSHOTS: &str = "tests/e2e/gallery.spec.ts-snapshots";

/// Where they are in the gallery's container, beneath the image's working directory.
pub const IN_CONTAINER: &str = "/home/node/bazhen/tests/e2e/gallery.spec.ts-snapshots";

/// The report of a run, each folder where it is in the container and where it is brought to
/// beneath the worktree's top, a folder git ignores.
pub const REPORTS: [(&str, &str); 2] = [
    (
        "/home/node/bazhen/tests/e2e/playwright-report",
        "tests/e2e/gallery-report/playwright-report",
    ),
    (
        "/home/node/bazhen/tests/e2e/test-results",
        "tests/e2e/gallery-report/test-results",
    ),
];

/// The `docker cp` that copies `path` out of `container` to `to`.
///
/// # Errors
///
/// Any `path` but [`IN_CONTAINER`] or a folder of [`REPORTS`], written as it is, so nothing else
/// of a container reaches the host.
pub fn copy_out(container: &str, path: &str, to: &str) -> Result<Vec<String>, Refused> {
    if path != IN_CONTAINER && !REPORTS.iter().any(|(inside, _)| *inside == path) {
        return Err(Refused::CopyOut(path.to_owned()));
    }
    Ok(vec![
        "cp".to_owned(),
        format!("{container}:{path}"),
        to.to_owned(),
    ])
}

/// Replaces the folder `at`, beneath `top`, with what `copy` puts at the path it is handed: its
/// sibling, named for the run's `pid`, removed first should an earlier run have left it, in a
/// parent made if it is missing. So the baselines of stories that are gone go too. When `copy`
/// fails, what it left there is removed and `at` stays as it was: whether it was replaced.
///
/// # Errors
///
/// When the parent can't be made, the staged copy is no directory, holds anything but files and
/// folders, or it or `at` can't be removed or moved.
pub fn replace(
    top: &Path,
    at: &str,
    pid: u32,
    copy: &mut dyn FnMut(&Path) -> bool,
) -> io::Result<bool> {
    let target = top.join(at);
    let staging = top.join(format!("{at}.staged-{pid}"));
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(at_path(parent))?;
    }
    remove(&staging)?;
    if !copy(&staging) {
        remove(&staging)?;
        return Ok(false);
    }
    if !fs::symlink_metadata(&staging)
        .map_err(at_path(&staging))?
        .is_dir()
    {
        remove(&staging)?;
        return Err(io::Error::other(format!(
            "{} is no directory",
            staging.display()
        )));
    }
    if let Some(odd) = odd_entry(&staging)? {
        remove(&staging)?;
        return Err(io::Error::other(format!(
            "{} is neither a file nor a folder: a run brings back only files and folders",
            odd.display()
        )));
    }
    remove(&target)?;
    fs::rename(&staging, &target).map_err(at_path(&target))?;
    Ok(true)
}

/// The first entry beneath `dir` that is neither a regular file nor a folder: a link above all,
/// which would point the worktree's files at whatever the container named.
fn odd_entry(dir: &Path) -> io::Result<Option<PathBuf>> {
    for entry in fs::read_dir(dir).map_err(at_path(dir))? {
        let path = entry.map_err(at_path(dir))?.path();
        let kind = fs::symlink_metadata(&path)
            .map_err(at_path(&path))?
            .file_type();
        if kind.is_dir() {
            if let Some(odd) = odd_entry(&path)? {
                return Ok(Some(odd));
            }
        } else if !kind.is_file() {
            return Ok(Some(path));
        }
    }
    Ok(None)
}

/// Removes whatever is at `path`, a link as the link, and nothing where nothing is.
fn remove(path: &Path) -> io::Result<()> {
    let removed = match fs::symlink_metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => Err(error),
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
    };
    removed.map_err(at_path(path))
}

/// An error that names the path it happened at.
fn at_path(path: &Path) -> impl FnOnce(io::Error) -> io::Error {
    let path = path.display().to_string();
    move |error| io::Error::new(error.kind(), format!("{path}: {error}"))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    static TOPS: AtomicUsize = AtomicUsize::new(0);

    /// A worktree's top holding `files`, which the caller removes.
    fn top_with(files: &[(&str, &str)]) -> PathBuf {
        let n = TOPS.fetch_add(1, Ordering::SeqCst);
        let top = std::env::temp_dir().join(format!("bz-gallery-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&top);
        for (path, text) in files {
            let file = top.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }
        top
    }

    /// Every file beneath `dir`, by its path from it, and what it holds.
    fn files_in(dir: &Path) -> BTreeMap<String, String> {
        let mut found = BTreeMap::new();
        let mut dirs = vec![dir.to_path_buf()];
        while let Some(at) = dirs.pop() {
            for entry in fs::read_dir(&at).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    dirs.push(path);
                } else {
                    let name = path.strip_prefix(dir).unwrap().display().to_string();
                    found.insert(name, fs::read_to_string(&path).unwrap());
                }
            }
        }
        found
    }

    fn written(files: &[(&str, &str)]) -> BTreeMap<String, String> {
        files
            .iter()
            .map(|(path, text)| ((*path).to_owned(), (*text).to_owned()))
            .collect()
    }

    const OLD: [(&str, &str); 4] = [
        ("tests/e2e/gallery.spec.ts-snapshots/kept.png", "old kept"),
        (
            "tests/e2e/gallery.spec.ts-snapshots/gone.png",
            "a removed story's",
        ),
        ("tests/e2e/gallery.spec.ts", "the spec"),
        (
            "tests/e2e/gallery.spec.ts-snapshots.staged-7/left.png",
            "an earlier run's",
        ),
    ];

    #[test]
    fn replaces_the_baselines_with_the_copy_and_drops_those_of_stories_that_are_gone() {
        let top = top_with(&OLD);
        let mut handed = vec![];
        let replaced = replace(&top, SNAPSHOTS, 7, &mut |staging| {
            handed.push((staging.to_path_buf(), staging.exists()));
            fs::create_dir_all(staging).unwrap();
            fs::write(staging.join("kept.png"), "new kept").unwrap();
            fs::write(staging.join("new.png"), "a new story's").unwrap();
            true
        });
        let after = files_in(&top);
        fs::remove_dir_all(&top).unwrap();
        assert!(replaced.unwrap());
        assert_eq!(
            handed,
            [(
                top.join("tests/e2e/gallery.spec.ts-snapshots.staged-7"),
                false
            )]
        );
        assert_eq!(
            after,
            written(&[
                ("tests/e2e/gallery.spec.ts", "the spec"),
                ("tests/e2e/gallery.spec.ts-snapshots/kept.png", "new kept"),
                (
                    "tests/e2e/gallery.spec.ts-snapshots/new.png",
                    "a new story's"
                ),
            ])
        );
    }

    #[test]
    fn refuses_a_copy_holding_a_link_and_leaves_the_baselines_as_they_were() {
        let top = top_with(&OLD);
        let staging = top.join("tests/e2e/gallery.spec.ts-snapshots.staged-7");
        let replaced = replace(&top, SNAPSHOTS, 7, &mut |staging| {
            fs::create_dir_all(staging.join("deep")).unwrap();
            fs::write(staging.join("kept.png"), "new kept").unwrap();
            std::os::unix::fs::symlink("/etc/passwd", staging.join("deep/link.png")).unwrap();
            true
        });
        let (after, staged) = (files_in(&top), staging.exists());
        fs::remove_dir_all(&top).unwrap();
        assert_eq!(
            replaced.map_err(|e| e.to_string()),
            Err(format!(
                "{} is neither a file nor a folder: a run brings back only files and folders",
                staging.join("deep/link.png").display()
            ))
        );
        assert_eq!(
            (after, staged),
            (
                written(&[
                    ("tests/e2e/gallery.spec.ts", "the spec"),
                    ("tests/e2e/gallery.spec.ts-snapshots/kept.png", "old kept"),
                    (
                        "tests/e2e/gallery.spec.ts-snapshots/gone.png",
                        "a removed story's"
                    ),
                ]),
                false
            )
        );
    }

    #[test]
    fn leaves_the_baselines_as_they_were_and_nothing_staged_when_the_copy_fails() {
        let top = top_with(&OLD);
        let replaced = replace(&top, SNAPSHOTS, 7, &mut |staging| {
            fs::create_dir(staging).unwrap();
            fs::write(staging.join("half.png"), "cut short").unwrap();
            false
        });
        let after = files_in(&top);
        fs::remove_dir_all(&top).unwrap();
        assert!(!replaced.unwrap());
        assert_eq!(
            after,
            written(&[
                ("tests/e2e/gallery.spec.ts", "the spec"),
                ("tests/e2e/gallery.spec.ts-snapshots/kept.png", "old kept"),
                (
                    "tests/e2e/gallery.spec.ts-snapshots/gone.png",
                    "a removed story's"
                ),
            ])
        );
    }

    #[test]
    fn copies_the_gallerys_baselines_out_of_a_container() {
        assert_eq!(
            copy_out("bz-real-1-x-gallery", IN_CONTAINER, "/w/staged"),
            Ok(vec![
                "cp".to_owned(),
                "bz-real-1-x-gallery:/home/node/bazhen/tests/e2e/gallery.spec.ts-snapshots"
                    .to_owned(),
                "/w/staged".to_owned(),
            ])
        );
    }

    #[test]
    fn copies_each_folder_of_a_runs_report_out_of_a_container() {
        for (inside, _) in REPORTS {
            assert_eq!(
                copy_out("bz-real-1-x-gallery", inside, "/w/staged"),
                Ok(vec![
                    "cp".to_owned(),
                    format!("bz-real-1-x-gallery:{inside}"),
                    "/w/staged".to_owned(),
                ])
            );
        }
    }

    #[test]
    fn makes_the_folder_a_report_goes_in_and_puts_the_copy_there() {
        let top = top_with(&[("tests/e2e/gallery.spec.ts", "the spec")]);
        let at = "tests/e2e/gallery-report/test-results";
        // As docker cp does, the copy makes its folder but no parent of it.
        let replaced = replace(&top, at, 7, &mut |staging| {
            let made = fs::create_dir(staging).is_ok();
            if made {
                fs::create_dir(staging.join("story")).unwrap();
                fs::write(staging.join("story/actual.png"), "drawn").unwrap();
            }
            made
        });
        let after = files_in(&top);
        fs::remove_dir_all(&top).unwrap();
        assert!(replaced.unwrap());
        assert_eq!(
            after,
            written(&[
                ("tests/e2e/gallery.spec.ts", "the spec"),
                (
                    "tests/e2e/gallery-report/test-results/story/actual.png",
                    "drawn"
                ),
            ])
        );
    }

    #[test]
    fn refuses_to_copy_anything_else_out_of_a_container() {
        for path in [
            "/home/node/bazhen/tests/e2e",
            "/home/node/bazhen/tests/e2e/gallery.spec.ts",
            "/home/node/bazhen/tests/e2e/layout.spec.ts-snapshots",
            "/home/node/bazhen/tests/e2e/gallery.spec.ts-snapshots-evil",
            "/home/node/bazhen/tests/e2e/gallery.spec.ts-snapshots/../..",
            "/home/node/bazhen/tests/e2e/gallery.spec.ts-snapshots/",
            "/home/node/bazhen/tests/e2e/gallery.spec.ts-snapshots/a.png",
            "/home/node/bazhen//tests/e2e/gallery.spec.ts-snapshots",
            "/home/node/bazhen/tests/e2e/playwright-report/../..",
            "/home/node/bazhen/tests/e2e/test-results/",
            "/home/node/bazhen/tests/e2e/gallery-report",
            "tests/e2e/gallery.spec.ts-snapshots",
            "/",
            "",
        ] {
            assert_eq!(
                copy_out("bz-real-1-x-gallery", path, "/w/staged"),
                Err(Refused::CopyOut(path.to_owned())),
                "{path}"
            );
        }
    }
}
