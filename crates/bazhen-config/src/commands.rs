//! The daemon's bounded run of a harness's own CLI ([`RunPort`]), such as the command that starts
//! its server: the program and arguments the harness names, in the environment captured for
//! agents, so it finds the harness the agents run. It runs with no stdin but what its caller gives
//! it, in a process group of its own that is killed once the run outlives its timeout, and keeps the
//! first [`bazhen_host_guard::OUTPUT_MAX`] bytes of each of its stdout and stderr, or as many as its caller asks for;
//! nothing runs through a shell.

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use bazhen_harness::{BoxFuture, Output, RunError, RunPort};
use bazhen_host_guard::{Ended, Ran, run_fed, run_holding, run_kept};
use tokio::process::Command;

use crate::env::Env;

/// Runs a harness's commands in `env`, and in it alone. It is what the login shell answered as Bazhen
/// started, or since then as a person had Bazhen look again: never what `bazhen env refresh` brought.
pub struct Commands {
    env: Mutex<Env>,
}

/// Its environment by name alone: a value may be a secret of the user's.
impl std::fmt::Debug for Commands {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Commands")
            .field("env", &self.env().keys().collect::<Vec<_>>())
            .finish()
    }
}

impl Commands {
    pub fn new(env: Env) -> Self {
        Self {
            env: Mutex::new(env),
        }
    }

    pub fn env(&self) -> Env {
        let env = self.env.lock().unwrap_or_else(PoisonError::into_inner);
        env.clone()
    }

    /// Runs in `env` each command that starts from now on; one that runs ends on what it began with.
    pub fn replace(&self, env: Env) {
        *self.env.lock().unwrap_or_else(PoisonError::into_inner) = env;
    }

    /// The command `argv` is in this environment.
    ///
    /// # Errors
    ///
    /// `argv` names no command.
    pub fn command(&self, argv: &[String]) -> Result<Command, RunError> {
        let Some((program, rest)) = argv.split_first() else {
            return Err(refused("no command was named".to_owned()));
        };
        let mut command = Command::new(program);
        command.args(rest).env_clear().envs(self.env());
        Ok(command)
    }
}

/// What a run given `timeout` printed, or why it has no answer. It names no program: a launcher's
/// is the user's own, and what is said of its start names the launcher.
///
/// # Errors
///
/// The run didn't start, couldn't be waited for, or took longer than `timeout`.
pub fn output(
    timeout: Duration,
    ran: Result<Ran, bazhen_host_guard::Error>,
) -> Result<Output, RunError> {
    let ran = ran.map_err(|err| {
        refused(format!(
            "it ran past its {timeout:?}, and its group couldn't be ended: {err}"
        ))
    })?;
    let (stdout, stderr) = ran.text();
    match ran.ended {
        Ended::Exited(status) => Ok(Output {
            code: status.code(),
            stdout,
            stderr,
        }),
        Ended::TimedOut => Err(refused(format!("it didn't end within {timeout:?}"))),
        Ended::Unstarted(err) => Err(refused(format!("it couldn't start: {err}"))),
        Ended::Unwaited(err) => Err(refused(format!("it couldn't be waited for: {err}"))),
    }
}

fn refused(message: String) -> RunError {
    RunError { message }
}

impl RunPort for Commands {
    fn run<'a>(
        &'a self,
        argv: &'a [String],
        timeout: Duration,
    ) -> BoxFuture<'a, Result<Output, RunError>> {
        Box::pin(async move {
            let command = self.command(argv)?;
            output(timeout, run_kept(command, timeout).await)
        })
    }

    fn run_fed<'a>(
        &'a self,
        argv: &'a [String],
        input: &'a str,
        keep: usize,
        timeout: Duration,
    ) -> BoxFuture<'a, Result<Output, RunError>> {
        Box::pin(async move {
            let command = self.command(argv)?;
            let ran = run_fed(command, input.as_bytes(), keep, timeout).await;
            if let Ok(Ran {
                ended: Ended::Exited(_),
                cut: true,
                ..
            }) = ran
            {
                return Err(refused(format!("it printed more than {keep} bytes")));
            }
            output(timeout, ran)
        })
    }

    fn run_holding<'a>(
        &'a self,
        argv: &'a [String],
        held: std::fs::File,
        timeout: Duration,
    ) -> BoxFuture<'a, Result<Output, RunError>> {
        Box::pin(async move {
            let command = self.command(argv)?;
            output(timeout, run_holding(command, held, timeout).await)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use super::*;
    use crate::testing::runtime;

    const LONG: Duration = Duration::from_secs(30);

    fn commands(env: &[(&str, &str)]) -> Commands {
        Commands::new(
            env.iter()
                .map(|(k, v)| (OsString::from(k), OsString::from(v)))
                .collect(),
        )
    }

    fn argv(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| (*w).to_owned()).collect()
    }

    #[test]
    fn commands_show_their_environment_by_name_alone() {
        let run = commands(&[("API_KEY", "s3cret")]);
        for shown in [format!("{run:?}"), format!("{run:#?}")] {
            assert!(!shown.contains("s3cret"), "{shown}");
            assert!(shown.contains("Commands"), "{shown}");
            assert!(shown.contains(r#""API_KEY""#), "{shown}");
        }
    }

    #[test]
    fn says_what_a_command_printed_and_its_exit_in_the_environment_it_was_given_alone() {
        let run = commands(&[("PATH", "/usr/bin:/bin"), ("GIVEN", "yes")]);
        let script = r#"printf 'out %s %s' "$GIVEN" "${HOME-unset}"; printf err >&2; exit 3"#;
        let ran = runtime().block_on(run.run(&argv(&["sh", "-c", script]), LONG));
        assert_eq!(
            ran,
            Ok(Output {
                code: Some(3),
                stdout: "out yes unset".to_owned(),
                stderr: "err".to_owned(),
            })
        );
    }

    #[test]
    fn runs_what_starts_once_its_environment_is_replaced_in_the_new_one_alone() {
        let run = commands(&[("PATH", "/usr/bin:/bin"), ("OLD", "1")]);
        let words = argv(&[
            "sh",
            "-c",
            r#"printf '%s %s' "${OLD-unset}" "${NEW-unset}""#,
        ]);
        let printed = |command| {
            let ran = runtime().block_on(run_kept(command, LONG));
            output(LONG, ran).map(|output| output.stdout)
        };
        let begun = run.command(&words).unwrap();
        let env = [("PATH", "/usr/bin:/bin"), ("NEW", "2")];
        run.replace(env.map(|(n, v)| (n.into(), v.into())).into());
        let since = run.command(&words).unwrap();
        assert_eq!(
            [printed(begun), printed(since)],
            [Ok("1 unset".to_owned()), Ok("unset 2".to_owned())]
        );
    }

    #[test]
    fn hands_a_fed_command_its_input_and_refuses_an_answer_cut_short() {
        let run = commands(&[("PATH", "/usr/bin:/bin")]);
        let cat = argv(&["cat"]);
        let fed = |keep| runtime().block_on(run.run_fed(&cat, "four", keep, LONG));
        assert_eq!(
            [fed(4), fed(3)],
            [
                Ok(Output {
                    code: Some(0),
                    stdout: "four".to_owned(),
                    stderr: String::new(),
                }),
                Err(refused("it printed more than 3 bytes".to_owned())),
            ]
        );
    }

    #[test]
    fn refuses_a_command_it_cant_start_or_none_named() {
        let run = commands(&[]);
        let rt = runtime();
        let missing = rt.block_on(run.run(&argv(&["/nonexistent/codex", "--version"]), LONG));
        assert!(
            missing
                .as_ref()
                .is_err_and(|err| err.message.starts_with("it couldn't start: ")),
            "{missing:?}"
        );
        assert_eq!(
            rt.block_on(run.run(&[], LONG)),
            Err(refused("no command was named".to_owned()))
        );
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn ends_a_command_that_outlives_its_timeout_and_says_so() {
        bazhen_test_signal::require_sandbox().unwrap();
        let run = commands(&[("PATH", "/usr/bin:/bin")]);
        let ran = runtime().block_on(run.run(&argv(&["sleep", "30"]), Duration::from_millis(200)));
        assert_eq!(ran, Err(refused("it didn't end within 200ms".to_owned())));
    }
}
