//! Whether Claude Code takes the plugin folder the person's skills are in. Managed settings may
//! refuse such a folder, and it then exits as it starts; they may come from a company's server too, so
//! no file says it, and Claude Code is asked.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use bazhen_protocol::agents::HarnessId;

use crate::js::Js;
use crate::skills::{Refusal, SKILLS_OF, SkillFolders};
use crate::{Output, RunPort, own_program};

/// How long it may take to answer, which it does in well under a second: a start waits for it.
const ANSWERS_WITHIN: Duration = Duration::from_secs(3);

const NOT_ALLOWED: &str = "your organization's settings let it load no plugin folder";
const TURNED_OFF: &str = "its settings turn the plugin bazhen@inline off";

/// What Claude Code answers, kept for as long as the daemon runs once it settles anything.
#[derive(Debug, Default)]
pub(super) struct Asked {
    taken: Mutex<Option<bool>>,
    pub(super) refusal: Refusal,
}

enum Said {
    Takes,
    /// It starts with the folder and leaves the skills out, until its settings change.
    TurnedOff,
    Refuses,
}

impl Asked {
    /// Whether a start may name `folders`. One that couldn't be asked may, as nothing says it can't.
    pub(super) async fn takes(&self, folders: &SkillFolders, run: &dyn RunPort) -> bool {
        self.takes_within(ANSWERS_WITHIN, folders, run).await
    }

    async fn takes_within(
        &self,
        within: Duration,
        folders: &SkillFolders,
        run: &dyn RunPort,
    ) -> bool {
        if let Some(taken) = *self.taken.lock().unwrap_or_else(PoisonError::into_inner) {
            return taken;
        }
        let program = own_program(HarnessId::ClaudeCode).program;
        let argv = [
            program,
            "--plugin-dir",
            &folders.plugin,
            "plugin",
            "list",
            "--json",
        ];
        let began = Instant::now();
        let answer = run.run(&argv.map(str::to_owned), within).await;
        let (taken, why) = match answer.as_ref().map(said) {
            Ok(Said::TurnedOff) => {
                self.refusal.is(Some(TURNED_OFF));
                return true;
            }
            Ok(Said::Refuses) => (false, Some(NOT_ALLOWED)),
            // One that couldn't be run at all may be there at the next start, which asks at no cost.
            Err(_) if began.elapsed() < within => return true,
            // One that says nothing in time isn't waited for again.
            Ok(Said::Takes) | Err(_) => (true, None),
        };
        *self.taken.lock().unwrap_or_else(PoisonError::into_inner) = Some(taken);
        self.refusal.is(why);
        taken
    }
}

/// An older one that can't list plugins so fails too, but names another reason than the folder.
fn said(answer: &Output) -> Said {
    if answer.code != Some(0) {
        let names_it = [&answer.stderr, &answer.stdout]
            .iter()
            .any(|text| text.contains("--plugin-dir"));
        return if names_it { Said::Refuses } else { Said::Takes };
    }
    let ours = format!("{SKILLS_OF}@inline");
    let off = |plugin: &Js| {
        plugin.field("id").and_then(Js::as_str) == Some(&ours)
            && matches!(plugin.field("enabled"), Some(Js::Bool(false)))
    };
    match Js::parse(answer.stdout.as_bytes()) {
        Some(Js::Array(plugins)) if plugins.iter().any(off) => Said::TurnedOff,
        _ => Said::Takes,
    }
}

#[cfg(test)]
mod tests {
    use std::future::Future as _;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::{BoxFuture, RunError};

    /// A `claude` that answers its nth question with the nth of these, and any later one with the
    /// last. One that fails as [`SLOW`] takes the time it is given first.
    struct Claude {
        answers: Vec<Result<Output, RunError>>,
        asked: AtomicUsize,
    }

    impl Claude {
        fn new<const N: usize>(answers: [Result<Output, RunError>; N]) -> Self {
            Self {
                answers: answers.into(),
                asked: AtomicUsize::new(0),
            }
        }
    }

    impl RunPort for Claude {
        fn run<'a>(
            &'a self,
            argv: &'a [String],
            within: Duration,
        ) -> BoxFuture<'a, Result<Output, RunError>> {
            assert_eq!(
                argv,
                ["claude", "--plugin-dir", "/p", "plugin", "list", "--json"]
            );
            let nth = self.asked.fetch_add(1, Ordering::Relaxed);
            let answer = self.answers[nth.min(self.answers.len() - 1)].clone();
            if answer.as_ref().is_err_and(|err| err.message == SLOW) {
                std::thread::sleep(within);
            }
            Box::pin(std::future::ready(answer))
        }
    }

    const SLOW: &str = "it didn't end in time";

    fn failed(message: &str) -> Result<Output, RunError> {
        Err(RunError {
            message: message.to_owned(),
        })
    }

    fn ended(code: i32, stdout: &str, stderr: &str) -> Output {
        Output {
            code: Some(code),
            stdout: stdout.to_owned(),
            stderr: stderr.to_owned(),
        }
    }

    /// Whether each of two starts may name the folder, why not, and how often `claude` was asked.
    fn two_starts(claude: &Claude) -> ([bool; 2], Option<&'static str>, usize) {
        let asked = Asked::default();
        let folders = SkillFolders {
            plugin: "/p".to_owned(),
            named: "/n".to_owned(),
        };
        let start = || {
            let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
            let taken = asked.takes_within(Duration::from_millis(20), &folders, claude);
            match Box::pin(taken).as_mut().poll(&mut cx) {
                std::task::Poll::Ready(taken) => taken,
                std::task::Poll::Pending => panic!("the fake never waits"),
            }
        };
        let taken = [start(), start()];
        let refused = asked.refusal.now();
        (taken, refused, claude.asked.load(Ordering::Relaxed))
    }

    const ON: &str = r#"[{"id":"bazhen@inline","enabled":true}]"#;
    const OFF: &str = r#"[{"id":"bazhen@inline","enabled":false,"errors":["no"]}]"#;

    #[test]
    fn a_folder_its_settings_refuse_is_named_to_no_start_and_it_is_asked_once() {
        let why = "--plugin-dir is disabled by your organization's managed settings \
                   (disableSideloadFlags).";
        let refuses = Claude::new([Ok(ended(1, "", why))]);
        assert_eq!(two_starts(&refuses), ([false; 2], Some(NOT_ALLOWED), 1));
        let takes = Claude::new([Ok(ended(0, ON, ""))]);
        assert_eq!(two_starts(&takes), ([true; 2], None, 1));
    }

    #[test]
    fn one_that_cant_say_is_started_with_the_folder_and_a_silent_one_is_waited_for_once() {
        let older = Claude::new([Ok(ended(1, "", "error: unknown command 'plugin'"))]);
        assert_eq!(two_starts(&older), ([true; 2], None, 1));
        let silent = Claude::new([failed(SLOW)]);
        assert_eq!(two_starts(&silent), ([true; 2], None, 1));
        let missing = Claude::new([failed("it couldn't start")]);
        assert_eq!(two_starts(&missing), ([true; 2], None, 2));
    }

    #[test]
    fn a_plugin_turned_off_is_said_until_it_is_on_again() {
        let off = Claude::new([Ok(ended(0, OFF, ""))]);
        assert_eq!(two_starts(&off), ([true; 2], Some(TURNED_OFF), 2));
        let on_again = Claude::new([Ok(ended(0, OFF, "")), Ok(ended(0, ON, ""))]);
        assert_eq!(two_starts(&on_again), ([true; 2], None, 2));
    }
}
