//! How the approver is asked: Claude Code or Codex, once for each request, by rules Bazhen ships or
//! the user's `prompts/approver.md`, which replaces them whole. It can do nothing but answer: what a
//! harness can still do beside that costs it the answer. However it ends without one, the human is
//! asked.

use std::ffi::OsString;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use bazhen_client::{Unread, errno_name, read_regular};
use bazhen_harness::{
    HarnessId, Listing, Output, one_answer_argv, one_answer_listing, one_answer_model,
    one_answer_name, one_answer_program, one_answer_question, read_one_answer,
};
use bazhen_host_guard::{Ended, OUTPUT_MAX, Ran, run_fed};
use bazhen_protocol::names::ModelName;
use bazhen_secret::hash_token;
use tokio::sync::Semaphore;
use tokio::time::Instant;

use crate::commands::{Commands, output};
use crate::failure::failure_detail;
use crate::in_force::Live;
use crate::launchers::Found;
use crate::private_dir::ensure_private_dir;
use crate::writer::Writer;

/// How long a request has, its wait for a turn too.
const LIMIT: Duration = Duration::from_secs(60);
/// How many are asked at once; more wait, in the order they came.
const AT_ONCE: usize = 4;
/// The most of the user's file, in bytes: it is one argument of the command.
const RULES_MAX: u64 = 64 * 1024;
/// The user's file, from the config folder.
const FILE: &str = "prompts/approver.md";
const SHIPPED: &str = include_str!("../../config/prompts/approver.md");

pub struct Own {
    home: PathBuf,
    config: PathBuf,
    /// A folder kept empty, for a harness that is to read nothing of the user's.
    empty: PathBuf,
    live: Live,
    commands: Arc<Commands>,
    line: Semaphore,
    limit: Duration,
}

impl std::fmt::Debug for Own {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Own").finish_non_exhaustive()
    }
}

/// The rules one request is judged by.
#[derive(PartialEq, Eq)]
pub(crate) struct Rules {
    text: String,
    /// Whether they are the user's own file.
    pub(crate) are_users: bool,
}

impl Rules {
    /// What the record of an answer names them by.
    fn named(&self) -> String {
        if self.are_users {
            hash_token(&self.text).chars().take(12).collect()
        } else {
            "bazhen".to_owned()
        }
    }
}

/// Who is asked, and how, as `[approver]` says.
#[derive(Debug)]
pub struct Who {
    pub harness: HarnessId,
    pub model: String,
    pub through: Option<Found>,
}

/// What it answered, and the rules it was given, as [`Rules::named`] names them.
pub struct Answered {
    pub text: String,
    pub rules: String,
}

/// The text is a model's words about what an agent asked: this shows only how long it is.
impl std::fmt::Debug for Answered {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Answered")
            .field("text", &self.text.len())
            .field("rules", &self.rules)
            .finish()
    }
}

impl Own {
    /// Its rules are in the folder `config`, whose path is shown under the user's `home` as `~/`.
    pub fn new(
        home: &Path,
        config: &Path,
        empty: PathBuf,
        live: Live,
        commands: Arc<Commands>,
    ) -> Self {
        Self {
            home: home.to_owned(),
            config: config.to_owned(),
            empty,
            live,
            commands,
            line: Semaphore::new(AT_ONCE),
            limit: LIMIT,
        }
    }

    /// Every turn there is, so that each request waits in the line.
    #[cfg(test)]
    pub(crate) async fn all_turns(&self) -> tokio::sync::SemaphorePermit<'_> {
        let all = u32::try_from(AT_ONCE).unwrap();
        self.line.acquire_many(all).await.unwrap()
    }

    #[cfg(test)]
    pub(crate) fn within(self, limit: Duration) -> Self {
        Self { limit, ..self }
    }

    /// The path of the user's rules for the approver, whether or not they are there, under the user's
    /// home as `~/`.
    pub fn file(&self) -> Option<String> {
        let path = self.config.join(FILE);
        let path = path.to_str()?;
        let home = self.home.to_str().filter(|home| !home.is_empty());
        let under = home
            .and_then(|home| path.strip_prefix(home))
            .and_then(|under| under.strip_prefix('/'));
        Some(under.map_or_else(|| path.to_owned(), |under| format!("~/{under}")))
    }

    /// The rules as they are now, or why the user's file can't be used: one that is there is never
    /// passed over for Bazhen's.
    pub(crate) fn rules(&self) -> Result<Rules, String> {
        let path = self.config.join(FILE);
        let refused = |why: &str| format!("{FILE} can't be used: {why}");
        // Of the entry itself: a link to nothing is a file that can't be read, not a missing one.
        if matches!(std::fs::symlink_metadata(&path), Err(err) if err.kind() == ErrorKind::NotFound)
        {
            return Ok(Rules {
                text: SHIPPED.trim().to_owned(),
                are_users: false,
            });
        }
        let bytes = read_regular(&path, RULES_MAX).map_err(|unread| match unread {
            Unread::NotAFile => refused("it isn't a regular file"),
            Unread::TooLarge { max } => refused(&format!("it is over {max} bytes")),
            Unread::Io(err) => refused(&format!("can't read it: {}", errno_name(&err))),
        })?;
        let text = String::from_utf8(bytes).map_err(|_| refused("it isn't UTF-8"))?;
        match text.trim() {
            "" => Err(refused("it is empty")),
            text if text.contains('\0') => Err(refused("it holds a NUL character")),
            text => Ok(Rules {
                text: text.to_owned(),
                are_users: true,
            }),
        }
    }

    /// The harness `[approver]` names now.
    pub fn harness(&self) -> HarnessId {
        self.live.now().approver.harness()
    }

    /// Who `[approver]` names now, each request's one reading of it.
    ///
    /// # Errors
    ///
    /// Why nobody can be asked, for a person.
    pub fn asked(&self) -> Result<Who, String> {
        let now = self.live.now();
        let harness = now.approver.harness();
        let found = now.approver.launcher.as_ref();
        let found = found.map(|name| now.launchers.find(name, harness));
        let model = now.approver.model.as_ref();
        let model = model.map(ModelName::as_str).or(one_answer_model(harness));
        let model = model.ok_or_else(|| {
            let name = one_answer_name(harness);
            format!("{name} can't be the approver")
        })?;
        Ok(Who {
            harness,
            model: model.to_owned(),
            through: found.transpose()?,
        })
    }

    /// Asks it about `request`; none, which is no failure, when its time ran out for the others
    /// before it or the rules changed meanwhile. Dropping what this answers ends the run.
    ///
    /// # Errors
    ///
    /// Why it gave no answer, for a person.
    pub async fn ask(
        self: &Arc<Self>,
        store: &Writer,
        request: &str,
    ) -> Result<Option<Answered>, String> {
        let until = Instant::now() + self.limit;
        let own = Arc::clone(self);
        let read = tokio::task::spawn_blocking(move || Ok((own.rules()?, own.asked()?)));
        let (rules, who) = read
            .await
            .map_err(|err| crate::joined::ended(&err).to_owned())
            .and_then(|read: Result<_, String>| read)?;
        if let Some(through) = &who.through {
            let (name, digest) = (&through.name, through.digest.clone());
            let started = store.run(move |store| store.reads().person_started_launcher(&digest));
            match started.await {
                Ok(Ok(true)) => {}
                Ok(Ok(false)) => {
                    return Err(format!(
                        "no person has started an agent through the launcher {name} as it is now: \
                         start one from the app first"
                    ));
                }
                failed => return Err(format!("the launcher {name} couldn't be read: {failed:?}")),
            }
        }
        let launcher = who.through.as_ref().map(|found| &found.launcher);
        let (_turn, waited) = match self.line.try_acquire() {
            Ok(turn) => (turn, false),
            Err(_) => match tokio::time::timeout_at(until, self.line.acquire()).await {
                Ok(Ok(turn)) => (turn, true),
                _ => return Ok(None),
            },
        };
        let listed = match one_answer_listing(who.harness, launcher, &self.empty) {
            None => None,
            Some(listing) => match self.listed(&who, listing, until).await? {
                None if waited => return Ok(None),
                None => return Err(self.too_slow(&who)),
                listed => listed,
            },
        };
        let (rules_text, model) = (&rules.text, &who.model);
        let argv = one_answer_argv(who.harness, launcher, rules_text, model, listed.as_ref())
            .map_err(|how| failure_detail(&how))?;
        let question = one_answer_question(request);
        let ran = match self.ran(&who, &argv, Vec::new(), &question, until).await? {
            None if waited => return Ok(None),
            None => return Err(self.too_slow(&who)),
            Some(ran) => ran,
        };
        let text = read_one_answer(who.harness, &ran).map_err(|how| failure_detail(&how))?;
        // The user may have forbidden this since, or have been saving the file as it was read.
        let own = Arc::clone(self);
        let now = tokio::task::spawn_blocking(move || own.rules()).await;
        if !matches!(now, Ok(Ok(now)) if now == rules) {
            return Ok(None);
        }
        Ok(Some(Answered {
            text,
            rules: rules.named(),
        }))
    }

    /// How the command to run before the question ended, as [`Self::ran`] says.
    async fn listed(
        &self,
        who: &Who,
        listing: Listing,
        until: Instant,
    ) -> Result<Option<Output>, String> {
        let uid = rustix::process::getuid().as_raw();
        ensure_private_dir(&self.empty, uid).map_err(|err| err.to_string())?;
        self.ran(who, &listing.argv, listing.env, "", until).await
    }

    /// How `argv` ended, `env` added to its environment and given `input` on its stdin; none when it
    /// hadn't by `until`.
    async fn ran(
        &self,
        who: &Who,
        argv: &[String],
        env: Vec<(&str, OsString)>,
        input: &str,
        until: Instant,
    ) -> Result<Option<Output>, String> {
        let mut command = self.commands.command(argv).map_err(|err| err.message)?;
        command.current_dir("/").envs(env);
        let left = until.saturating_duration_since(Instant::now());
        let ran = run_fed(command, input.as_bytes(), OUTPUT_MAX, left).await;
        match &ran {
            Ok(Ran {
                ended: Ended::TimedOut,
                ..
            }) => return Ok(None),
            Ok(Ran {
                ended: Ended::Unstarted(err),
                ..
            }) if err.kind() == ErrorKind::NotFound && who.through.is_none() => {
                let (program, name) = (
                    one_answer_program(who.harness),
                    one_answer_name(who.harness),
                );
                return Err(format!(
                    "{program} isn't on your PATH: install {name}, or set launcher under \
                     [approver] in config.toml to one of your [launchers]"
                ));
            }
            _ => {}
        }
        output(left, ran).map(Some).map_err(|err| err.message)
    }

    fn too_slow(&self, who: &Who) -> String {
        let (name, limit) = (one_answer_name(who.harness), self.limit.as_secs());
        format!("{name} didn't answer within {limit} seconds")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents_testing::TempDir;

    fn reading(dir: &TempDir) -> Own {
        std::fs::create_dir(dir.path().join("prompts")).unwrap();
        let commands = Arc::new(Commands::new(crate::env::Env::new()));
        Own::new(
            dir.path(),
            dir.path(),
            dir.path().join("empty"),
            Live::default(),
            commands,
        )
    }

    #[test]
    fn goes_by_bazhen_s_rules_until_the_user_writes_a_file_and_by_that_from_then_on() {
        let dir = TempDir::new("approver-rules");
        let own = reading(&dir);
        let file = dir.path().join(FILE);
        let now = || {
            own.rules()
                .map(|rules| (rules.named(), rules.text))
                .unwrap()
        };
        let shipped = now();
        std::fs::write(&file, "\nSay pass.\n").unwrap();
        let first = now();
        // As long as the text before it, and written within the same second.
        std::fs::write(&file, "\nSay nope.\n").unwrap();
        let second = now();
        std::fs::remove_file(&file).unwrap();
        assert_eq!(shipped.0, "bazhen");
        assert!(shipped.1.contains("yes, no or pass"));
        assert_eq!((&*first.1, &*second.1), ("Say pass.", "Say nope."));
        assert_eq!((first.0.len(), first.0 == second.0), (12, false));
        assert!(hash_token("Say pass.").starts_with(&first.0));
        assert_eq!(now(), shipped);
    }

    #[test]
    fn goes_by_no_other_rules_when_the_user_s_file_is_there_and_can_t_be_used() {
        let dir = TempDir::new("approver-rules-broken");
        let own = reading(&dir);
        let file = dir.path().join(FILE);
        let why = || own.rules().map(|rules| rules.text).unwrap_err();
        let too_long = vec![b'x'; usize::try_from(RULES_MAX).unwrap() + 1];
        let texts: [&[u8]; 5] = [b"", b" \n\t", &too_long, b"a\0b", &[0xff, 0xfe]];
        let mut said = Vec::from(texts.map(|text| {
            std::fs::write(&file, text).unwrap();
            why()
        }));
        std::fs::remove_file(&file).unwrap();
        std::os::unix::fs::symlink(dir.path().join("nowhere"), &file).unwrap();
        said.push(why());
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        said.push(why());
        assert_eq!(
            said,
            [
                "it is empty",
                "it is empty",
                "it is over 65536 bytes",
                "it holds a NUL character",
                "it isn't UTF-8",
                "can't read it: ENOENT",
                "it isn't a regular file",
            ]
            .map(|why| format!("prompts/approver.md can't be used: {why}"))
        );
    }
}
