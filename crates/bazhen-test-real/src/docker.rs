//! A docker command in a process group of its own, so a stop reaches it and whatever it started.

use std::io::Read;
use std::process::{Command, Stdio};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use bazhen_host_guard::{Leads, SpawnedGroup};
use bazhen_rails::Env;
use rustix::process::Signal;

use crate::stop::{STOP_GRACE, Stopper};
use crate::{Call, DockerResult, Stop};

/// What docker is given of the caller's environment: all of it but a default platform, which a
/// shell can set to one Docker would emulate, rather than the host's own.
#[must_use]
pub(crate) fn docker_env(env: &Env) -> Env {
    env.iter()
        .filter(|(name, _)| *name != "DOCKER_DEFAULT_PLATFORM")
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect()
}

/// One docker command started by [`start`].
#[derive(Debug)]
struct Running {
    group: Option<SpawnedGroup>,
    /// A quiet command's output, read as it comes so a full pipe can't stall it.
    readers: Option<Readers>,
    stopper: Stopper,
    origin: Instant,
    result: Option<DockerResult>,
}

/// Starts `docker <args>` with `env` as the leader of a group of its own; a quiet one's output is
/// captured, a loud one's shown. Its stdin is closed, so it never reads the terminal. A stop
/// gives it [`STOP_GRACE`] before it is killed.
pub(crate) fn start(args: &[String], quiet: bool, env: &Env) -> Box<dyn Call> {
    start_with_grace(args, quiet, env, STOP_GRACE)
}

/// [`start`], with `grace` between a stop and the kill.
fn start_with_grace(args: &[String], quiet: bool, env: &Env, grace: Duration) -> Box<dyn Call> {
    let (group, readers) = match spawn(args, quiet, env) {
        Ok(started) => started,
        Err(error) => {
            return Box::new(Running {
                group: None,
                readers: None,
                stopper: Stopper::new(grace),
                origin: Instant::now(),
                result: Some(DockerResult::failed(&format!(
                    "docker couldn't start: {error}"
                ))),
            });
        }
    };
    Box::new(Running {
        group: Some(group),
        readers,
        stopper: Stopper::new(grace),
        origin: Instant::now(),
        result: None,
    })
}

fn spawn(
    args: &[String],
    quiet: bool,
    env: &Env,
) -> std::io::Result<(SpawnedGroup, Option<Readers>)> {
    let mut command = Command::new("docker");
    command
        .args(args)
        .env_clear()
        .envs(env)
        .stdin(Stdio::null());
    let pipes = if quiet {
        let (out, out_end) = std::io::pipe()?;
        let (err, err_end) = std::io::pipe()?;
        command.stdout(out_end).stderr(err_end);
        Some((out, err))
    } else {
        None
    };
    let group = SpawnedGroup::spawn(&mut command, Leads::Group)?;
    // The command holds the pipes' write ends: once it is gone, only docker's own hold them, and
    // a read ends when docker, and whatever it started, closes them.
    drop(command);
    Ok((group, pipes.map(|(out, err)| (drain(out), drain(err)))))
}

/// The threads reading a quiet command's stdout and stderr.
type Readers = (JoinHandle<String>, JoinHandle<String>);

/// Reads a pipe to its end on a thread of its own, as text.
fn drain(mut pipe: impl Read + Send + 'static) -> JoinHandle<String> {
    std::thread::spawn(move || {
        let mut bytes = vec![];
        // What was read before an error is what there is.
        let _ = pipe.read_to_end(&mut bytes);
        String::from_utf8_lossy(&bytes).into_owned()
    })
}

impl Running {
    fn now(&self) -> Duration {
        self.origin.elapsed()
    }

    /// Whether the leader has exited, unreaped; one whose state can't be read counts as exited.
    fn exited(&self) -> bool {
        self.group
            .as_ref()
            .is_none_or(|group| !matches!(group.ended(), Ok(None)))
    }

    /// Whether its output has been read to the end, which something it started can put off.
    fn read(&self) -> bool {
        self.readers
            .as_ref()
            .is_none_or(|(out, err)| out.is_finished() && err.is_finished())
    }

    /// Whether nothing of it is left to stop: its leader exited and its output read.
    fn finished(&self) -> bool {
        self.exited() && self.read()
    }

    fn send(&self, stop: Stop) {
        let signal = match stop {
            Stop::Int => Signal::INT,
            Stop::Term => Signal::TERM,
            Stop::Kill => Signal::KILL,
        };
        if let Some(group) = &self.group {
            // A group already gone has nothing left to stop.
            let _ = group.signal(signal);
        }
    }
}

impl Call for Running {
    fn poll(&mut self) -> Option<DockerResult> {
        if let Some(result) = &self.result {
            return Some(result.clone());
        }
        if let Some(kill) = self.stopper.due(self.now(), self.finished()) {
            self.send(kill);
        }
        // Reaped only once its output is read: until then the group is still this call's to stop,
        // should something it started hold the pipes open.
        if !self.finished() {
            return None;
        }
        let status = self.group.take().map(SpawnedGroup::reap);
        let (out, err) = self
            .readers
            .take()
            .map_or_else(Default::default, |(out, err)| {
                (
                    out.join().unwrap_or_default(),
                    err.join().unwrap_or_default(),
                )
            });
        let result = match status {
            Some(Ok(status)) => DockerResult {
                code: status.code(),
                out,
                err,
            },
            Some(Err(error)) => {
                DockerResult::failed(&format!("docker's end couldn't be read: {error}"))
            }
            None => DockerResult::failed("docker never started"),
        };
        self.result = Some(result.clone());
        Some(result)
    }

    fn stop(&mut self, stop: Stop) {
        if let Some(stop) = self.stopper.stop(stop, self.now(), self.finished()) {
            self.send(stop);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::fs;
    use std::os::unix::fs::PermissionsExt as _;
    use std::path::PathBuf;

    use super::*;

    /// An environment whose `docker` is a shell script running `body`, in a dir of `name`'s.
    fn docker_running(name: &str, body: &str) -> (PathBuf, Env) {
        let dir =
            std::env::temp_dir().join(format!("test-real-docker-{}-{name}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let docker = dir.join("docker");
        fs::write(&docker, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&docker, fs::Permissions::from_mode(0o755)).unwrap();
        let path = format!("{}:/usr/bin:/bin", dir.display());
        (
            dir,
            [(OsString::from("PATH"), OsString::from(path))]
                .into_iter()
                .collect(),
        )
    }

    /// Polls `call` until it ends, for a minute at most.
    fn ended(call: &mut Box<dyn Call>) -> Option<DockerResult> {
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(60) {
            if let Some(result) = call.poll() {
                return Some(result);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        None
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn captures_a_quiet_commands_output_and_shows_a_loud_ones() {
        bazhen_test_signal::require_sandbox().unwrap();
        let (dir, env) = docker_running("output", "echo \"$@\"; echo err >&2; exit 3");
        let quiet = ended(&mut start(
            &["ps".to_owned(), "--all".to_owned()],
            true,
            &env,
        ));
        let loud = ended(&mut start(&["ps".to_owned()], false, &env));
        fs::remove_dir_all(dir).unwrap();
        let ran = |out: &str, err: &str| DockerResult {
            code: Some(3),
            out: out.to_owned(),
            err: err.to_owned(),
        };
        assert_eq!(quiet, Some(ran("ps --all\n", "err\n")));
        assert_eq!(loud, Some(ran("", "")));
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn passes_a_stop_on_to_the_commands_whole_group() {
        bazhen_test_signal::require_sandbox().unwrap();
        // The script's child, not the script, says it was stopped. The script catches the
        // SIGINT its group gets too, as dash would otherwise end on it once the child has, and a
        // caught signal is the default again in the child, which can catch it in turn. The child
        // sleeps in `wait`, as macOS's `/bin/sh` can lose a trapped signal during a foreground
        // `sleep`.
        let (dir, env) = docker_running(
            "stop",
            "trap true INT; sh -c 'trap \"echo stopped; exit 0\" INT; while :; do sleep 0.05 & wait $!; done'; exit 7",
        );
        let mut call = start(&[], true, &env);
        std::thread::sleep(Duration::from_millis(300));
        call.stop(Stop::Int);
        let result = ended(&mut call);
        fs::remove_dir_all(dir).unwrap();
        assert_eq!(
            result.map(|r| (r.code, r.out)),
            Some((Some(7), "stopped\n".to_owned()))
        );
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn kills_a_command_that_outlasts_its_grace_and_whatever_holds_its_output() {
        bazhen_test_signal::require_sandbox().unwrap();
        let (dir, env) = docker_running("grace", "trap '' INT; sleep 60 & exit 0");
        let grace = Duration::from_secs(1);
        let mut call = start_with_grace(&[], true, &env, grace);
        std::thread::sleep(Duration::from_millis(300));
        let stopped = Instant::now();
        call.stop(Stop::Int);
        let result = ended(&mut call);
        let took = stopped.elapsed();
        fs::remove_dir_all(dir).unwrap();
        // The script has long exited; its sleep held the pipes until the grace ran out.
        assert_eq!(result.map(|r| r.code), Some(Some(0)));
        assert!(took >= grace && took < grace * 3, "{took:?}");
    }

    #[test]
    fn fails_a_command_docker_isnt_there_to_run() {
        let env: Env = [(OsString::from("PATH"), OsString::from("/nonexistent"))]
            .into_iter()
            .collect();
        let result = start(&[], true, &env).poll();
        assert!(
            result.is_some_and(|r| r.code.is_none() && r.err.starts_with("docker couldn't start"))
        );
    }

    #[test]
    fn gives_docker_the_callers_environment_but_a_default_platform() {
        let env: Env = [
            ("PATH", "/bin"),
            ("DOCKER_DEFAULT_PLATFORM", "linux/amd64"),
            ("DOCKER_HOST", "unix:///x"),
        ]
        .into_iter()
        .map(|(name, value)| (OsString::from(name), OsString::from(value)))
        .collect();
        let names: Vec<OsString> = docker_env(&env).into_keys().collect();
        assert_eq!(names, ["DOCKER_HOST", "PATH"].map(OsString::from));
    }
}
