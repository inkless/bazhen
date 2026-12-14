//! The system prompt each agent starts with: what every agent is told about the fleet, then its
//! launch role's prompt as the role's file says it now. Claude Code reads it from a file only the
//! daemon's user can reach, so a user's prompt is never in a process's arguments. Nothing here
//! logs a prompt's text.

use std::io::Write as _;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};

use bazhen_core::roles::RoleBook;
use bazhen_protocol::ids::AgentId;
use bazhen_protocol::names::Role;
use bazhen_store::Reads;

use crate::pairing::random_bytes;
use crate::private_dir::ensure_private_dir;
use crate::tokens::{ForgetError, forget_ended_files, hash_of, is_agent, is_hex};

/// What every agent Bazhen launches is told about the fleet it runs in, beside its harness's own
/// instructions, so it knows the task verbs before any task arrives: the TypeScript daemon's
/// words, whose hash a launch records.
pub(crate) const FLEET: &str = concat!(
    "You are an agent in a Bazhen fleet, launched and managed by Bazhen. Your agent id is in $BAZHEN_AGENT_ID; bazhen agents whoami says your name, your tasks and whom you report to.\n",
    "Tasks reach you as messages from Bazhen, and you answer them with the bazhen command:\n",
    "- bazhen tasks list: the tasks you are assigned; bazhen tasks show <task>: one in full.\n",
    "- bazhen tasks done <task> --note \"<what you did>\": report a task finished, to whoever gave it to you.\n",
    "- bazhen tasks note [<task>] \"<text>\": say in a line how your work on a task stands, at a milestone or when it changes; your latest note is your headline in the fleet. Add --handoff when it is what whoever takes the task after you needs to pick it up: their brief carries it.\n",
    "- bazhen inbox escalate \"<question>\" [--task <task>]: put a question or problem in the human's inbox.\n",
    "- bazhen agents list shows the other agents, with what each is doing and its headline (--json for a program), and bazhen agents send <agent> \"<text>\" (or --file <path>, for text with quotes or several lines) sends one a message: a question it can answer, or something it needs to act on. bazhen tasks send <task> \"<text>\" sends it to everyone else on that task. With --wait, either send waits until the agent's prompt carries the message and exits 0, or 4 if it bounced, or 5 if it is still on its way at the timeout. An agent is named by its name or its id. A message from another agent names its sender. Answer it only when there is something to answer or act on, never just to acknowledge or thank.\n",
    "- To wait for something, run one wait instead of polling bazhen agents list or sleeping: bazhen agents wait <agent> idle (its turn ended, after every message sent to it arrived), ready or ended; bazhen tasks wait <task> done (done, or everyone on it finished their part); or bazhen agents send <agent> \"<text>\" --reply, which sends and waits for that agent's answer, then prints who replied and the reply's id: the reply itself reaches you as a message. Each blocks until it happens and exits once: 0 when it did, 1 when it can't now, 4 if a --reply message bounced, 5 when --timeout (60 s unless given) ran out. Run one in the background for each thing you wait on, and act when it exits.\n",
    "- As a task's coordinator or lead, bazhen tasks delegate <agent> --task <task> --title \"<title>\" --brief \"<instructions>\" hands part of it to another agent; with --launch claude-code or --launch codex in place of the agent, to a new agent started for it.",
);

/// The system prompt one start of an agent gives it, and its hash, which the start records.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Composed {
    pub(crate) text: String,
    pub(crate) hash: String,
}

/// A composed prompt is what the agent is told: it shows only how long it is.
impl std::fmt::Debug for Composed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Composed")
            .field("text", &self.text.len())
            .field("hash", &self.hash)
            .finish()
    }
}

/// The prompt an agent launched in `role` starts with now. A role whose file has since gone
/// gives the fleet's instructions alone.
impl Composed {
    /// `text` as a layer gave it, which the core files and hashes and never reads.
    pub(crate) fn given(text: &str) -> Self {
        Self {
            text: text.to_owned(),
            hash: hash_of(text),
        }
    }
}

pub(crate) fn compose(fleet: &str, book: &RoleBook, role: Option<&Role>) -> Composed {
    let text = match role.and_then(|role| book.get(role)) {
        None => fleet.to_owned(),
        Some(definition) => format!(
            "{fleet}\n\n## Your role: {}\n\n{}",
            definition.title, definition.prompt
        ),
    };
    let hash = hash_of(&text);
    Composed { text, hash }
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
    use super::*;
    use crate::redaction::hides_the_secret;
    use crate::testing::TempDir;
    use crate::tokens::tests::{CLOSED, LIVE, UNKNOWN, store};

    #[test]
    fn tells_every_agent_the_fleets_instructions_as_the_typescript_daemon_does() {
        // The SHA-256 of the TypeScript daemon's fleet instructions, which launches record.
        assert_eq!(
            hash_of(FLEET),
            "3e9e7439a71a064399c493974cf842ee53bced6eb43dbc8d7856862a3d51a3cb"
        );
    }

    #[test]
    fn gives_the_fleets_instructions_alone_for_no_role_or_one_no_file_defines() {
        let book = RoleBook::new(Vec::new());
        let alone = Composed {
            text: "fleet".to_owned(),
            hash: hash_of("fleet"),
        };
        assert_eq!(
            [
                compose("fleet", &book, None),
                compose("fleet", &book, Role::parse("gone").as_ref()),
            ],
            [alone.clone(), alone]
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
    fn a_composed_prompt_shows_how_long_it_is_but_never_the_text() {
        let composed = Composed {
            text: "export TOKEN=s3cret".to_owned(),
            hash: "c0ffee".to_owned(),
        };
        hides_the_secret(&composed, &["text: 19", "\"c0ffee\""]);
    }
}
