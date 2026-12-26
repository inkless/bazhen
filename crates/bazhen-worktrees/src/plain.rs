//! Git run by this process itself, with nothing to end one that hangs.

use std::ffi::OsString;
use std::io::Write as _;
use std::process::{Command, Stdio};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use bazhen_harness::{BoxFuture, Output, RunError, RunPort};

/// Runs each command to its end in the environment given, holding the caller's thread, however
/// long it takes.
pub struct Plain(Vec<(OsString, OsString)>);

/// Its environment by name alone: a value may be a secret of the user's.
impl std::fmt::Debug for Plain {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list()
            .entries(self.0.iter().map(|(name, _)| name))
            .finish()
    }
}

/// What `work` comes to, which never waits for anything, as git run by [`Plain`] doesn't.
pub fn to_its_end<T>(work: impl Future<Output = T>) -> T {
    let mut work = std::pin::pin!(work);
    let mut context = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(done) = work.as_mut().poll(&mut context) {
            return done;
        }
    }
}

impl Plain {
    pub fn new(env: impl IntoIterator<Item = (OsString, OsString)>) -> Self {
        Self(super::env(env).collect())
    }

    fn output(&self, argv: &[String], stdin: Stdio, input: &str) -> std::io::Result<Output> {
        let (program, words) = argv
            .split_first()
            .ok_or_else(|| std::io::Error::other("no command was named"))?;
        let mut child = Command::new(program)
            .args(words)
            .env_clear()
            .envs(self.0.iter().map(|(name, value)| (name, value)))
            .stdin(stdin)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let stdin = child.stdin.take();
        let out = std::thread::scope(|scope| {
            // Beside the read, so neither waits for the other with its pipe full.
            scope.spawn(move || stdin.map(|mut stdin| stdin.write_all(input.as_bytes())));
            child.wait_with_output()
        })?;
        Ok(Output {
            code: out.status.code(),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        })
    }
}

impl RunPort for Plain {
    fn run<'a>(
        &'a self,
        argv: &'a [String],
        timeout: Duration,
    ) -> BoxFuture<'a, Result<Output, RunError>> {
        self.run_fed(argv, "", usize::MAX, timeout)
    }

    fn run_fed<'a>(
        &'a self,
        argv: &'a [String],
        input: &'a str,
        keep: usize,
        _timeout: Duration,
    ) -> BoxFuture<'a, Result<Output, RunError>> {
        let ran = self.output(argv, Stdio::piped(), input);
        ended(ran.and_then(|out| {
            if out.stdout.len() > keep {
                let why = format!("it printed more than {keep} bytes");
                return Err(std::io::Error::other(why));
            }
            Ok(out)
        }))
    }

    fn run_holding<'a>(
        &'a self,
        argv: &'a [String],
        held: std::fs::File,
        _timeout: Duration,
    ) -> BoxFuture<'a, Result<Output, RunError>> {
        ended(self.output(argv, held.into(), ""))
    }
}

fn ended<'a>(ran: std::io::Result<Output>) -> BoxFuture<'a, Result<Output, RunError>> {
    Box::pin(std::future::ready(ran.map_err(|err| RunError {
        message: err.to_string(),
    })))
}
