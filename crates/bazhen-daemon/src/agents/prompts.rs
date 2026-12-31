//! The system prompt each agent starts with, as a layer words it, filed
//! where Claude Code reads it: a file only the daemon's user can reach, so a user's prompt is never
//! in a process's arguments. Nothing here logs a prompt's text.

use std::io::Write as _;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};

use bazhen_protocol::ids::AgentId;
use bazhen_store::{Prompt, Reads};

use crate::private_dir::ensure_private_dir;
use crate::tokens::{ForgetError, forget_ended_files, hash_of, is_agent, is_hex};
use bazhen_protocol::presets::{FOLDER, NAME};
use bazhen_secret::random_bytes;

/// What an agent that goes without a folder is told in its place.
const NO_FOLDER: &str = "none, it couldn't be given";

/// The system prompt one start of an agent gives it, and its hash, which the start records.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Composed {
    pub(crate) prompt: Prompt,
    pub(crate) hash: String,
}

/// A composed prompt is what the agent is told: it shows only how long it is.
impl std::fmt::Debug for Composed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Composed")
            .field("prompt", &self.prompt)
            .field("hash", &self.hash)
            .finish()
    }
}

impl Composed {
    /// `prompt` as a layer worded it, with `folder` where it names its agent's. Without one, a path
    /// below it is none either.
    pub(crate) fn naming(prompt: &Prompt, folder: Option<&str>) -> Self {
        Self::given(match folder {
            Some(folder) => prompt.filled(FOLDER, folder, |_| 0),
            None => prompt.filled(FOLDER, NO_FOLDER, |after| {
                if after.starts_with('/') {
                    after.find(char::is_whitespace).unwrap_or(after.len())
                } else {
                    0
                }
            }),
        })
    }

    /// The same, with `name` where it says its agent's.
    pub(crate) fn named(self, name: &str) -> Self {
        if self.prompt.places(NAME) {
            Self::given(self.prompt.filled(NAME, name, |_| 0))
        } else {
            self
        }
    }

    /// The same, and `besides` after it, in a paragraph of its own.
    pub(crate) fn and(self, besides: Option<&str>) -> Self {
        match (self.prompt.text(), besides) {
            (_, None) => self,
            ("", Some(besides)) => Self::given(besides.to_owned()),
            (told, Some(besides)) => Self::given(format!("{}\n\n{besides}", told.trim_end())),
        }
    }

    /// `prompt` as it is, which the core files and hashes.
    pub(crate) fn given(prompt: impl Into<Prompt>) -> Self {
        let prompt = prompt.into();
        Self {
            hash: hash_of(prompt.text()),
            prompt,
        }
    }

    /// The text and the file at `file` holding it, as a start hands them to its harness: neither
    /// for an empty prompt, so the harness starts as it would with no prompt named.
    pub(crate) fn handed(self, file: String) -> (Option<String>, Option<String>) {
        if self.prompt.text().is_empty() {
            (None, None)
        } else {
            (Some(self.prompt.text().to_owned()), Some(file))
        }
    }
}

/// Where agents' prompts are written: a directory made private to `uid` before each write.
#[derive(Debug, Clone)]
pub(crate) struct Prompts {
    dir: PathBuf,
    uid: u32,
}

impl Prompts {
    pub(crate) fn new(dir: PathBuf, uid: u32) -> Self {
        Self { dir, uid }
    }

    /// Writes the agent's prompt for its harness to read, mode 0600, and answers where. It is
    /// renamed into place, so a harness starting meanwhile never reads half a prompt.
    ///
    /// # Errors
    ///
    /// A directory that can't be made private, or a file that can't be written.
    pub(crate) fn write(&self, agent: &AgentId, text: &str) -> std::io::Result<PathBuf> {
        ensure_private_dir(&self.dir, self.uid).map_err(std::io::Error::other)?;
        let path = self.path(agent);
        let start = random_bytes::<6>()?
            .iter()
            .fold(String::with_capacity(12), |mut hex, b| {
                hex.push(char::from_digit(u32::from(b >> 4), 16).unwrap_or('0'));
                hex.push(char::from_digit(u32::from(b & 0xf), 16).unwrap_or('0'));
                hex
            });
        let partial = self.dir.join(format!("{}.md.{start}.tmp", agent.as_str()));
        let written = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&partial)
            .and_then(|mut file| file.write_all(text.as_bytes()))
            .and_then(|()| std::fs::rename(&partial, &path));
        if let Err(err) = written {
            let _ = std::fs::remove_file(&partial);
            return Err(err);
        }
        Ok(path)
    }

    /// Removes the agent's prompt, taking one already gone.
    pub(crate) fn remove(&self, agent: &AgentId) {
        remove(&self.path(agent));
    }

    /// Removes the prompts of agents that have ended, or that the store doesn't know, and any a
    /// write left half written: an agent that ended other than by a close the daemon saw through
    /// left its prompt behind. Nothing but a prompt file is touched.
    ///
    /// # Errors
    ///
    /// A directory that can't be made private, or `SQLite`'s.
    pub(crate) fn forget_ended(&self, reads: Reads<'_>) -> Result<(), ForgetError> {
        forget_ended_files(&self.dir, self.uid, reads, prompt_file, remove)
    }

    fn path(&self, agent: &AgentId) -> PathBuf {
        self.dir.join(format!("{}.md", agent.as_str()))
    }
}

/// A prompt file's agent, and whether a write left it half written: `<agent>.md`, or
/// `<agent>.md.<start>.tmp` while it is written.
fn prompt_file(name: &str) -> Option<(&str, bool)> {
    let (agent, half_written) = match name.strip_suffix(".tmp") {
        Some(partial) => {
            let (agent, start) = partial.split_once(".md.")?;
            (is_hex(start).then_some(agent)?, true)
        }
        None => (name.strip_suffix(".md")?, false),
    };
    is_agent(agent).then_some((agent, half_written))
}

/// Removes the prompt file at `path`, taking one already gone; one that can't be removed is left,
/// said once.
fn remove(path: &Path) {
    if let Err(err) = std::fs::remove_file(path)
        && err.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!(
            "bazhen: can't remove the agent prompt file {}: {err}",
            path.display()
        );
    }
}

/// The daemon's prompts, in `run`'s `prompts`.
pub(crate) fn daemon_prompts(run: &Path, uid: u32) -> Prompts {
    Prompts::new(run.join("prompts"), uid)
}

#[cfg(test)]
mod tests {
    use bazhen_access::testing::{CLOSED, LIVE, UNKNOWN, try_store};

    use super::*;
    use crate::agents_testing::TempDir;
    use crate::redaction::hides_the_secret;

    fn store(dir: &Path) -> bazhen_store::Store {
        try_store(dir).unwrap()
    }

    #[test]
    fn says_what_is_told_besides_after_the_prompt_and_alone_where_there_is_none() {
        let and = |text: &str, besides| {
            let composed = Composed::given(text).and(besides);
            composed.prompt.text().to_owned()
        };
        assert_eq!(
            [
                and("fleet\n", Some("more")),
                and("", Some("more")),
                and("fleet\n", None)
            ],
            ["fleet\n\nmore", "more", "fleet\n"]
        );
    }

    #[test]
    fn writes_each_agents_prompt_in_place_of_its_last_and_removes_it_once() {
        let dir = TempDir::new("prompts");
        let uid = rustix::process::getuid().as_raw();
        let prompts = daemon_prompts(dir.path(), uid);
        let agent = AgentId::mint(1, [7; 16]);
        prompts.write(&agent, "first").unwrap();
        let path = prompts.write(&agent, "second").unwrap();
        let at = dir.path().join("prompts");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "second");
        assert_eq!(listed(&at), [format!("{}.md", agent.as_str())]);
        prompts.remove(&agent);
        prompts.remove(&agent);
        assert_eq!(listed(&at), Vec::<String>::new());
    }

    fn listed(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn sweeps_the_prompts_of_agents_that_ended_or_that_it_doesnt_know_and_nothing_else() {
        let dir = TempDir::new("prompt-sweep");
        let store = store(dir.path());
        let uid = rustix::process::getuid().as_raw();
        let prompts = daemon_prompts(dir.path(), uid);
        let at = dir.path().join("prompts");
        std::fs::create_dir(&at).unwrap();
        let elsewhere = dir.path().join("elsewhere.md");
        std::fs::write(&elsewhere, "x").unwrap();
        let kept = [
            format!("{LIVE}.md"),
            format!("{UNKNOWN}.md.old"),
            format!("{UNKNOWN}.MD"),
            format!("{UNKNOWN}.md.0A.tmp"),
            format!("{UNKNOWN}.0a.token"),
            "agent_.md".to_owned(),
            "notes".to_owned(),
        ];
        let swept = [
            format!("{LIVE}.md.0b.tmp"),
            format!("{CLOSED}.md"),
            format!("{UNKNOWN}.md"),
        ];
        for name in kept.iter().chain(&swept) {
            std::fs::write(at.join(name), "x").unwrap();
        }
        let link = format!("{CLOSED}.md.0c.tmp");
        std::os::unix::fs::symlink(&elsewhere, at.join(&link)).unwrap();
        prompts.forget_ended(store.reads()).unwrap();
        let mut expected = kept.to_vec();
        expected.sort();
        assert_eq!(
            (listed(&at), std::fs::read_to_string(&elsewhere).unwrap()),
            (expected, "x".to_owned())
        );
    }

    #[test]
    fn makes_the_prompt_directory_private_and_refuses_one_it_cant() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = TempDir::new("prompt-sweep-dir");
        let store = store(dir.path());
        let uid = rustix::process::getuid().as_raw();
        let run = dir.path().join("run");
        daemon_prompts(&run, uid)
            .forget_ended(store.reads())
            .unwrap();
        let mode = std::fs::metadata(run.join("prompts"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o700);
        let linked = dir.path().join("linked");
        std::fs::create_dir(&linked).unwrap();
        std::os::unix::fs::symlink(run.join("prompts"), linked.join("prompts")).unwrap();
        assert!(matches!(
            daemon_prompts(&linked, uid).forget_ended(store.reads()),
            Err(ForgetError::Unsafe(_))
        ));
    }

    #[test]
    fn names_no_path_below_a_folder_that_couldn_t_be_given() {
        let text = "In {{folder}}.\nYours: {{folder}}/own/{{name}}\nEnd {{folder}}/a";
        let said = |folder| {
            let composed = Composed::naming(&text.into(), folder).named("ada");
            composed.prompt.text().to_owned()
        };
        assert_eq!(said(Some("/n")), "In /n.\nYours: /n/own/ada\nEnd /n/a");
        assert_eq!(
            said(None),
            "In none, it couldn't be given.\nYours: none, it couldn't be given\n\
             End none, it couldn't be given"
        );
    }

    #[test]
    fn a_composed_prompt_shows_how_long_it_is_but_never_the_text() {
        let composed = Composed {
            prompt: "export TOKEN=s3cret".into(),
            hash: "c0ffee".to_owned(),
        };
        hides_the_secret(&composed, &["text: 19", "\"c0ffee\""]);
    }
}
