//! Whether a file read for an agent lies under the directory it was launched in, asked of the
//! open file the bytes came through. Resolving the path the agent named a second time would check
//! whatever that name leads to by then, which the agent can change between the read and the check.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

use bazhen_client::Regular;

/// Why a file's bytes are withheld from an agent.
#[derive(Debug)]
pub(crate) enum Outside {
    /// The file read lies outside the directory.
    Path,
    /// Where the file or the directory lies can't be said.
    Io(io::Error),
}

/// The bytes `file` holds, when the file they came through lies under `root`.
pub(crate) fn beneath(file: Regular, root: &Path) -> Result<Vec<u8>, Outside> {
    let root = std::fs::canonicalize(root).map_err(Outside::Io)?;
    let real = opened_at(file.file()).map_err(Outside::Io)?;
    if !real.starts_with(&root) {
        return Err(Outside::Path);
    }
    Ok(file.into_bytes())
}

/// Where the kernel has the open `file`, every symlink and `..` resolved.
#[cfg(target_os = "linux")]
fn opened_at(file: &File) -> io::Result<PathBuf> {
    use std::os::fd::AsRawFd as _;
    std::fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

/// Where the kernel has the open `file`, every symlink and `..` resolved.
#[cfg(target_os = "macos")]
fn opened_at(file: &File) -> io::Result<PathBuf> {
    use std::os::unix::ffi::OsStringExt as _;
    let path = rustix::fs::getpath(file)?;
    Ok(PathBuf::from(std::ffi::OsString::from_vec(
        path.into_bytes(),
    )))
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    /// A directory of the test's own, holding `work`, the root, beside the files outside it.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let dir =
                std::env::temp_dir().join(format!("bz-confine-{name}-{}-{n}", std::process::id()));
            std::fs::create_dir_all(dir.join("work/sub")).unwrap();
            Self(dir)
        }

        fn root(&self) -> PathBuf {
            self.0.join("work")
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn read_beneath(path: &Path, root: &Path) -> Result<Vec<u8>, Outside> {
        beneath(Regular::read(path, 64).unwrap(), root)
    }

    #[test]
    fn gives_a_files_bytes_only_when_the_file_read_is_under_the_root() {
        let dir = Scratch::new("beneath");
        let root = dir.root();
        std::fs::create_dir(dir.0.join("work-other")).unwrap();
        std::fs::write(root.join("in.md"), "in").unwrap();
        std::fs::write(dir.0.join("out.md"), "out").unwrap();
        std::fs::write(dir.0.join("work-other/x.md"), "beside").unwrap();
        symlink(root.join("in.md"), root.join("in-link.md")).unwrap();
        symlink(dir.0.join("out.md"), root.join("out-link.md")).unwrap();
        let inside = [
            root.join("in.md"),
            root.join("sub/../in.md"),
            root.join("in-link.md"),
        ]
        .map(|path| read_beneath(&path, &root).unwrap());
        let outside = [
            dir.0.join("out.md"),
            root.join("sub/../../out.md"),
            root.join("out-link.md"),
            dir.0.join("work-other/x.md"),
        ]
        .map(|path| matches!(read_beneath(&path, &root), Err(Outside::Path)));
        assert_eq!(inside, [b"in".to_vec(), b"in".to_vec(), b"in".to_vec()]);
        assert_eq!(outside, [true; 4]);
    }

    #[test]
    fn takes_a_root_reached_through_a_symlink_as_the_directory_it_leads_to() {
        let dir = Scratch::new("linked");
        let root = dir.root();
        std::fs::write(root.join("in.md"), "in").unwrap();
        std::fs::write(dir.0.join("out.md"), "out").unwrap();
        let linked = dir.0.join("linked-work");
        symlink(&root, &linked).unwrap();
        let inside = [root.join("in.md"), linked.join("in.md")]
            .map(|path| read_beneath(&path, &linked).unwrap());
        let outside = read_beneath(&dir.0.join("out.md"), &linked);
        assert_eq!(inside, [b"in".to_vec(), b"in".to_vec()]);
        assert!(matches!(outside, Err(Outside::Path)), "{outside:?}");
    }

    #[test]
    fn judges_the_file_read_not_what_its_path_names_by_the_check() {
        let dir = Scratch::new("swapped");
        let root = dir.root();
        std::fs::write(dir.0.join("out.md"), "out").unwrap();
        std::fs::write(root.join("in.md"), "in").unwrap();
        let path = root.join("check.md");
        symlink(dir.0.join("out.md"), &path).unwrap();
        let read = Regular::read(&path, 64).unwrap();
        std::fs::remove_file(&path).unwrap();
        std::fs::rename(root.join("in.md"), &path).unwrap();
        let swapped = beneath(read, &root);
        let gone = read_beneath(&path, &dir.0.join("gone"));
        assert!(matches!(swapped, Err(Outside::Path)), "{swapped:?}");
        assert!(matches!(gone, Err(Outside::Io(_))), "{gone:?}");
    }
}
