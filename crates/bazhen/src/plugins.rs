//! `bazhen plugins example`: a plugin to begin from, written into the folder Bazhen looks for plugins
//! in. The files are those `docs/` shows.

use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};

use bazhen_fs_trust::rename_beneath;

use crate::Exit;
use crate::args::Parsed;
use crate::attach::config_dir;
use crate::out::Out;

pub(crate) const PLUGINS_USAGE: &str = "usage: bazhen plugins example <name> [--home <dir>]
example writes a plugin to begin from into the folder Bazhen reads your plugins in, as a folder of its
name, never over one that is there. It needs no running daemon. The names there are: github-links, which
labels links to GitHub's pull requests with how they stand, and jira-links, which labels links to Jira
tickets with their status.";

pub(crate) struct Example {
    pub(crate) name: &'static str,
    /// Each file's name, its text and its mode.
    pub(crate) files: &'static [(&'static str, &'static str, u32)],
    /// What to do once it is there.
    pub(crate) next: &'static str,
}

const EXAMPLES: [Example; 2] = [
    Example {
        name: "github-links",
        files: &[
            (
                "plugin.toml",
                include_str!("../../../docs/examples/plugins/github-links/plugin.toml"),
                0o644,
            ),
            (
                "links.sh",
                include_str!("../../../docs/examples/plugins/github-links/links.sh"),
                0o755,
            ),
        ],
        next: "Next, see that jq and gh are installed and that gh is signed in (gh auth status), then \
               press Reload in Settings and confirm the plugin there; bazhen docs plugins says more.",
    },
    Example {
        name: "jira-links",
        files: &[
            (
                "plugin.toml",
                include_str!("../../../docs/examples/plugins/jira-links/plugin.toml"),
                0o644,
            ),
            (
                "links.sh",
                include_str!("../../../docs/examples/plugins/jira-links/links.sh"),
                0o755,
            ),
        ],
        next: "Next, put in your Jira site's address and your token. The comments in its two files, \
           plugin.toml and links.sh, say what goes where; bazhen docs plugins says more.",
    },
];

/// Writes the plugin named into the home the command is for.
pub(crate) fn example(p: &Parsed, out: &mut Out) -> Exit {
    example_of("plugins", &EXAMPLES, PLUGINS_USAGE, p, out)
}

/// Writes the one of `examples` that is named into the folder `kind` of the home the command is for,
/// and says where it is and what comes next.
pub(crate) fn example_of(
    kind: &str,
    examples: &[Example],
    usage: &str,
    p: &Parsed,
    out: &mut Out,
) -> Exit {
    let wanted = p.word(2).unwrap_or_default();
    let Some(example) = examples.iter().find(|example| example.name == wanted) else {
        let names: Vec<_> = examples.iter().map(|example| example.name).collect();
        let names = names.join(", ");
        out.err(&if wanted.is_empty() {
            format!("{kind} example needs a name: {names}\n{usage}")
        } else {
            format!("there is no example {wanted}, only: {names}")
        });
        return Exit::Usage;
    };
    let Some(config) = config_dir(p) else {
        out.err(&format!("no home names a folder for {kind}"));
        return Exit::Failed;
    };
    let folder = config.join(kind);
    match written(&folder, example) {
        Ok(()) => {
            let at = folder.join(example.name);
            out.line(&format!("{} is in {}", example.name, at.display()));
            out.line(example.next);
            Exit::Done
        }
        Err(why) => {
            out.err(&why);
            Exit::Failed
        }
    }
}

/// Writes `example` into the folder `parent`, whole or not at all: beside its place under a name
/// that Bazhen passes over, then renamed, which replaces nothing.
fn written(parent: &Path, example: &Example) -> Result<(), String> {
    let at = parent.join(example.name);
    let unwritten = |err: io::Error| format!("can't write {}: {err}", at.display());
    fs::create_dir_all(parent).map_err(unwritten)?;
    let parent = parent.canonicalize().map_err(unwritten)?;
    let (Some(root), Some(folder)) = (parent.parent(), parent.file_name()) else {
        return Err(unwritten(io::ErrorKind::InvalidInput.into()));
    };
    let folder = Path::new(folder);
    let partial = folder.join(format!(".{}.{}", example.name, std::process::id()));
    let beside: PathBuf = root.join(&partial);
    // Before the rest: a folder it didn't make isn't its to remove.
    fs::create_dir(&beside).map_err(unwritten)?;
    let put = || -> Result<(), String> {
        for (name, text, mode) in example.files {
            let mut new = OpenOptions::new();
            let file = new.write(true).create_new(true).mode(*mode);
            let mut file = file.open(beside.join(name)).map_err(unwritten)?;
            file.write_all(text.as_bytes()).map_err(unwritten)?;
        }
        rename_beneath(root, &partial, &folder.join(example.name)).map_err(|err| {
            if err.kind() == io::ErrorKind::AlreadyExists {
                let at = at.display();
                format!("{at} is there already, and nothing was written. Move it away first.")
            } else {
                unwritten(err)
            }
        })
    };
    let put = put();
    if put.is_err() {
        // What stays of it is hidden, so Bazhen passes over it.
        let _ = fs::remove_dir_all(&beside);
    }
    put
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_example_cut_short_leaves_no_folder_of_its_name_and_nothing_beside_it() {
        let plugins = std::env::temp_dir().join(format!("bz-plugins-cut-{}", std::process::id()));
        let cut = Example {
            name: "cut",
            files: &[("a", "whole", 0o644), ("gone/b", "", 0o644)],
            next: "",
        };
        let said = written(&plugins, &cut);
        let left = fs::read_dir(&plugins).unwrap().count();
        fs::remove_dir_all(&plugins).unwrap();
        let why = format!("can't write {}: ", plugins.join("cut").display());
        assert!(
            said.as_ref().is_err_and(|said| said.starts_with(&why)),
            "{said:?}"
        );
        assert_eq!(left, 0);
    }

    #[test]
    fn a_folder_it_didnt_make_where_it_would_write_first_stays_as_it_is() {
        let id = std::process::id();
        let plugins = std::env::temp_dir().join(format!("bz-plugins-taken-{id}"));
        let taken = plugins.join(format!(".taken.{id}"));
        fs::create_dir_all(&taken).unwrap();
        fs::write(taken.join("mine"), "").unwrap();
        let example = Example {
            name: "taken",
            files: &[("a", "", 0o644)],
            next: "",
        };
        let said = written(&plugins, &example);
        let (stays, made) = (taken.join("mine").exists(), plugins.join("taken").exists());
        fs::remove_dir_all(&plugins).unwrap();
        assert!(said.is_err(), "{said:?}");
        assert_eq!((stays, made), (true, false));
    }
}
