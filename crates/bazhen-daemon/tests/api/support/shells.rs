//! Shells with the integration on, each started on an rc file of a test's own, as
//! docs/shell-integration.md has zsh, bash and fish source it.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::Res;
use super::programs::shell_word;

/// A shell the integration supports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Zsh,
    Bash,
    Fish,
}

impl Kind {
    /// The line docs/shell-integration.md gives the shell's rc file.
    pub(crate) fn rc_line(self) -> &'static str {
        match self {
            Self::Zsh => {
                r#"[[ -n $BAZHEN_SHELL_INTEGRATION && -r $BAZHEN_SHELL_INTEGRATION/zsh ]] && source "$BAZHEN_SHELL_INTEGRATION/zsh""#
            }
            Self::Bash => {
                r#"[[ -n $BAZHEN_SHELL_INTEGRATION && -r $BAZHEN_SHELL_INTEGRATION/bash ]] && . "$BAZHEN_SHELL_INTEGRATION/bash""#
            }
            Self::Fish => {
                r#"test -n "$BAZHEN_SHELL_INTEGRATION"; and test -r "$BAZHEN_SHELL_INTEGRATION/fish"; and source "$BAZHEN_SHELL_INTEGRATION/fish""#
            }
        }
    }

    /// Whether the integration types a line back into this shell as installed here: into every
    /// zsh and bash, and into fish 3.7 and 4.0 only, as the integration's fish script checks.
    pub(crate) fn types_back(self) -> Res<bool> {
        if self != Self::Fish {
            return Ok(true);
        }
        let out = Command::new("fish").arg("--version").output()?;
        let version = String::from_utf8_lossy(&out.stdout);
        Ok(["3.7.", "4.0."]
            .iter()
            .any(|tested| version.starts_with(&format!("fish, version {tested}"))))
    }
}

/// A `$SHELL` that starts its kind on an rc file of its own, in `dir`, so the real HOME's rc
/// files, which can stop a shell to ask something, stay out. The rc may test for the file `mark`
/// makes, so a shell started after it can be told from one started before, and wait while the
/// one `hold` makes is there.
#[derive(Debug)]
pub(crate) struct RcShell {
    shell: PathBuf,
    marked: PathBuf,
    held: PathBuf,
}

impl RcShell {
    /// Writes the shell into `dir`, with the rc `rc` makes of the marked and held paths, each
    /// quoted for the shell as one word.
    pub(crate) fn write(
        dir: &Path,
        kind: Kind,
        rc: impl FnOnce(&str, &str) -> String,
    ) -> Res<Self> {
        fs::create_dir_all(dir)?;
        let marked = dir.join("marked");
        let held = dir.join("held");
        let word = |path: &Path| shell_word(&path.display().to_string());
        let name = match kind {
            Kind::Zsh => ".zshrc",
            Kind::Bash => "bashrc",
            Kind::Fish => "fishrc",
        };
        let rc_file = dir.join(name);
        fs::write(&rc_file, format!("{}\n", rc(&word(&marked), &word(&held))))?;
        let start = match kind {
            Kind::Zsh => {
                // As bash's --rcfile does, zsh skips the host's global rc files: a CI runner's
                // runs compinit, which asks about insecure directories and takes the first keys
                // typed as the answer.
                fs::write(dir.join(".zshenv"), "unsetopt GLOBAL_RCS\n")?;
                format!("ZDOTDIR={} exec zsh -i", word(dir))
            }
            Kind::Bash => format!("exec bash --rcfile {} -i", word(&rc_file)),
            Kind::Fish => {
                // An interactive fish that finds no generated completions in its data dir (3.x)
                // or its cache dir (4.x) starts a generator it orphans on purpose, which would
                // outlive the test.
                for xdg in ["data", "cache"] {
                    fs::create_dir_all(dir.join(xdg).join("fish/generated_completions"))?;
                }
                format!(
                    "XDG_DATA_HOME={} XDG_CACHE_HOME={} exec fish -i -C \"source {}\"",
                    word(&dir.join("data")),
                    word(&dir.join("cache")),
                    word(&rc_file)
                )
            }
        };
        let shell = dir.join("shell");
        fs::write(&shell, format!("#!/bin/sh\n{start}\n"))?;
        fs::set_permissions(&shell, fs::Permissions::from_mode(0o755))?;
        Ok(Self {
            shell,
            marked,
            held,
        })
    }

    /// The `$SHELL` to give the daemon.
    pub(crate) fn shell(&self) -> &Path {
        &self.shell
    }

    /// Marks the shells started from now on.
    pub(crate) fn mark(&self) -> Res<()> {
        Ok(fs::write(&self.marked, "")?)
    }

    /// Holds the shells started from now on in their rc, for at most 5 s, until what this
    /// answers is dropped.
    pub(crate) fn hold(&self) -> Res<Held<'_>> {
        fs::write(&self.held, "")?;
        Ok(Held(&self.held))
    }
}

/// Shells held in their rc, until this is dropped.
#[derive(Debug)]
pub(crate) struct Held<'a>(&'a Path);

impl Drop for Held<'_> {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.0);
    }
}
