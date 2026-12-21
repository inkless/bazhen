//! `bazhen-testkit`: the browser suite's process work, which its TypeScript may not do itself.
//!
//! ```text
//! bazhen-testkit sandbox
//! bazhen-testkit run [NAME=VALUE…] -- PROGRAM [ARG…]
//! bazhen-testkit stop HOME…
//! bazhen-testkit teardown HOME…
//! ```
//!
//! Exits 0 when the step was done, 1 when it failed, 2 when it refused or was misused.

use std::env;
use std::io::{self, Write as _};
use std::os::unix::process::CommandExt as _;
use std::path::Path;
use std::process::ExitCode;

use bazhen_testkit::run::Launch;
use bazhen_testkit::{Error, daemon, sandbox};

const USAGE: &str = "usage: bazhen-testkit sandbox | run [NAME=VALUE…] -- PROGRAM [ARG…] | stop HOME… | teardown HOME…";

/// How a command ended short of doing its step.
enum Stop {
    Refused(String),
    Failed(Error),
}

impl From<Error> for Stop {
    fn from(e: Error) -> Self {
        Self::Failed(e)
    }
}

fn main() -> ExitCode {
    let outcome = env::args_os()
        .skip(1)
        .map(|arg| {
            arg.into_string()
                .map_err(|arg| Stop::Refused(format!("{} is not UTF-8", arg.display())))
        })
        .collect::<Result<Vec<_>, _>>()
        .and_then(|args| dispatch(&args));
    let (code, said) = match outcome {
        Ok(()) => return ExitCode::SUCCESS,
        Err(Stop::Refused(why)) => (2, why),
        Err(Stop::Failed(e)) => (1, e.to_string()),
    };
    let _ = writeln!(io::stderr(), "bazhen-testkit: {said}");
    ExitCode::from(code)
}

fn dispatch(args: &[String]) -> Result<(), Stop> {
    let (command, rest) = args
        .split_first()
        .ok_or_else(|| Stop::Refused(USAGE.to_owned()))?;
    match command.as_str() {
        "sandbox" => sandboxed(),
        "run" => {
            sandboxed()?;
            let launch = Launch::parse(rest).map_err(|e| Stop::Refused(format!("{e}; {USAGE}")))?;
            // Becomes the program, under the same pid, so whatever started this process holds it
            // and stops it as it would have.
            let failed = launch.command().exec();
            Err(Error::io(launch.program)(failed).into())
        }
        "stop" => {
            sandboxed()?;
            let homes: Vec<&Path> = rest.iter().map(Path::new).collect();
            Ok(daemon::stop_each(&homes)?)
        }
        "teardown" => {
            sandboxed()?;
            let homes: Vec<&Path> = rest.iter().map(Path::new).collect();
            Ok(daemon::teardown(&homes)?)
        }
        _ => Err(Stop::Refused(USAGE.to_owned())),
    }
}

fn sandboxed() -> Result<(), Stop> {
    sandbox::here().map_or(Ok(()), |why| Err(Stop::Refused(why.to_owned())))
}
