//! Bazhen's own approver, which answers where the human has no script: Claude Code, asked once for
//! each request by rules Bazhen ships or the user's `prompts/approver.md`, which replaces them
//! whole. It can do nothing but answer: it is offered no tool, and no hook, setting or session of
//! the user's is in the run, only their sign-in and what their organization puts in every run.
//! However it ends without an answer, the human is asked.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use bazhen_client::{Unread, errno_name, read_regular};
use bazhen_harness::{HarnessId, one_answer_argv, one_answer_question, read_one_answer};
use bazhen_host_guard::{Ended, OUTPUT_MAX, Ran, run_fed};
use bazhen_protocol::names::ModelName;
use tokio::sync::Semaphore;
use tokio::time::Instant;

use crate::commands::{Commands, output};
use crate::config::ApproverSettings;
use crate::devices::sha256_hex;
use crate::failure::failure_detail;
use crate::launchers::{Found, Launchers};
use crate::writer::Writer;

/// How long a request has, its wait for a turn too.
const LIMIT: Duration = Duration::from_secs(60);
/// The model asked when `[approver]` names none.
const MODEL: &str = "sonnet";
/// How many are asked at once; more wait, in the order they came.
const AT_ONCE: usize = 4;
/// The most of the user's file, in bytes: it is one argument of the command.
const RULES_MAX: u64 = 64 * 1024;
/// The user's file, from the config folder.
const FILE: &str = "prompts/approver.md";
const SHIPPED: &str = include_str!("../../config/prompts/approver.md");

pub(crate) struct Own {
    config: PathBuf,
    settings: ApproverSettings,
    launchers: Arc<Launchers>,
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
            sha256_hex(&self.text).chars().take(12).collect()
        } else {
            "bazhen".to_owned()
        }
    }
}

/// What Claude Code answered, and the rules it was given, as [`Rules::named`] names them.
pub(crate) struct Answered {
    pub(crate) text: String,
    pub(crate) rules: String,
}

impl Own {
    pub(crate) fn new(
        config: &Path,
        settings: ApproverSettings,
        launchers: Arc<Launchers>,
        commands: Arc<Commands>,
    ) -> Self {
        Self {
            config: config.to_owned(),
            settings,
            launchers,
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

    /// The model and the launcher `[approver]` names now, each request's one reading of them.
    fn settings(&self) -> Result<(String, Option<Found>), String> {
        let found = self.settings.launcher.as_ref();
        let found = found.map(|name| self.launchers.find(name, HarnessId::ClaudeCode));
        let model = self
            .settings
            .model
            .as_ref()
            .map_or(MODEL, ModelName::as_str);
        Ok((model.to_owned(), found.transpose()?))
    }

    /// Asks Claude Code about `request`; none, which is no failure, when its time ran out for the
    /// others before it or the rules changed meanwhile. Dropping what this answers ends the run.
    pub(crate) async fn ask(
        self: &Arc<Self>,
        store: &Writer,
        request: &str,
    ) -> Result<Option<Answered>, String> {
        let until = Instant::now() + self.limit;
        let own = Arc::clone(self);
        let read = tokio::task::spawn_blocking(move || Ok((own.rules()?, own.settings()?)));
        let (rules, (model, through)) = read
            .await
            .map_err(|err| crate::joined::ended(&err).to_owned())
            .and_then(|read: Result<_, String>| read)?;
        if let Some(through) = &through {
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
        let launcher = through.as_ref().map(|found| &found.launcher);
        let question = one_answer_question(request);
        let argv = one_answer_argv(launcher, &rules.text, &model);
        let (_turn, waited) = match self.line.try_acquire() {
            Ok(turn) => (turn, false),
            Err(_) => match tokio::time::timeout_at(until, self.line.acquire()).await {
                Ok(Ok(turn)) => (turn, true),
                _ => return Ok(None),
            },
        };
        let mut command = self.commands.command(&argv).map_err(|err| err.message)?;
        command.current_dir("/");
        let left = until.saturating_duration_since(Instant::now());
        let ran = run_fed(command, question.as_bytes(), OUTPUT_MAX, left).await;
        match &ran {
            Ok(Ran {
                ended: Ended::TimedOut,
                ..
            }) if waited => return Ok(None),
            Ok(Ran {
                ended: Ended::TimedOut,
                ..
            }) => {
                let limit = self.limit.as_secs();
                return Err(format!("Claude Code didn't answer within {limit} seconds"));
            }
            Ok(Ran {
                ended: Ended::Unstarted(err),
                ..
            }) if err.kind() == ErrorKind::NotFound && through.is_none() => {
                return Err(
                    "claude isn't on your PATH: install Claude Code, or set launcher under \
                     [approver] in config.toml to one of your [launchers]"
                        .to_owned(),
                );
            }
            _ => {}
        }
        let ran = output(left, ran).map_err(|err| err.message)?;
        let text = read_one_answer(&ran).map_err(|how| failure_detail(&how))?;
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempDir;

    fn reading(dir: &TempDir) -> Own {
        std::fs::create_dir(dir.path().join("prompts")).unwrap();
        let commands = Arc::new(Commands::new(crate::env::Env::new()));
        let launchers = Arc::new(Launchers::none());
        Own::new(dir.path(), ApproverSettings::default(), launchers, commands)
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
        assert!(sha256_hex("Say pass.").starts_with(&first.0));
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
