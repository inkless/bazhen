//! A run: sweep what dead runs left, build the image, find where containers go, run each suite in
//! a container of its own, and remove what it made on every exit it can observe.

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::time::Duration;

use bazhen_rails::SLICE;
use bazhen_rails::stops::{STOPPED_RUN_GRACE, Stop as Heard, Stops};

use crate::args::{BASE_REF, Request, Suite, parse_args, shell_word, suite_command};
use crate::budget::{CPUS_VAR, MEMORY_VAR, cpu_budget, memory_budget};
use crate::context;
use crate::slice::{Placement, Probe, slice_parent};
use crate::sweep::{
    HOST_LABEL, LABEL, OWNER_LABEL, REPOSITORY, errors, gone, labelled_as, remove_leftovers,
    run_prefix,
};
use crate::working::{RUN_ARG, host_name, remove, run_tag, short, working_containers};
use crate::{Call, DockerResult, Host, Refused, Stop};

/// How long a sweep or cleanup command may take: a wedged daemon must not hold the run.
pub const QUIET_TIMEOUT: Duration = Duration::from_secs(30);

/// How long a run's cleanup may take once a signal has stopped it, before it is given up: well
/// under the grace capped gives a stopped run before it kills it, so the run removes its context
/// and says what it left first. It runs from when the run notices the stop, not from its arrival:
/// within a tick while a docker command runs, but only once a step that doesn't watch for one
/// ends, building the context or removing it. capped's grace runs from the arrival, so the margin
/// is the 10 s the assert holds, less the longest such step, which is seconds.
pub const STOPPED_CLEANUP: Duration = Duration::from_secs(40);
const _: () = assert!(STOPPED_CLEANUP.as_secs() + 10 <= STOPPED_RUN_GRACE.as_secs());

/// Why a run ended without running its suites to their verdict.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Refused(#[from] Refused),
    #[error(transparent)]
    Context(#[from] context::Error),
}

/// What a run's signals have done so far, and the commands it is waiting on.
pub(crate) struct Runner<'h> {
    pub(crate) host: &'h dyn Host,
    /// The first signal, which stops the command in flight and starts no other step.
    pub(crate) interrupted: Cell<Option<i32>>,
    /// Which signals are copies of one stop, as a scope's systemd and capped both send it.
    stops: Cell<Stops>,
    /// When the cleanup is given up, from the first signal on.
    deadline: Cell<Option<Duration>>,
    /// Why the cleanup was given up: a second stop, or its deadline.
    pub(crate) abandoned: Cell<Option<&'static str>>,
    /// Commands given up on that are still stopping, polled so their grace runs out.
    pub(crate) draining: RefCell<Vec<Box<dyn Call>>>,
    /// Why a working container's build couldn't be read, which the run says once.
    pub(crate) blind: RefCell<Option<String>>,
}

impl Runner<'_> {
    /// Takes in the signals that have arrived. The first is passed on to `call` as a SIGINT,
    /// whatever arrived: in a suite's container the init passes it to the whole group of the
    /// suite's command, make and capped, and a shell between them where falsify has one. make
    /// leaves a SIGINT to its group, and capped passes it on to the suite's own group, so each
    /// process of the suite gets it once. make passes a SIGTERM on to its children as well, so a
    /// SIGTERM would reach capped twice. A copy of that stop, within `REPEATED_STOP` of it, is
    /// let be; a stop after that, or the cleanup's deadline, abandons the cleanup and kills
    /// `call`. Polling a command given up on runs its grace out; one that has ended is let go.
    pub(crate) fn observe(&self, call: Option<&mut Box<dyn Call>>) {
        self.draining
            .borrow_mut()
            .retain_mut(|draining| draining.poll().is_none());
        let mut call = call;
        let now = self.host.now();
        for signal in self.host.signals() {
            let mut stops = self.stops.get();
            let heard = stops.heard(now);
            self.stops.set(stops);
            match heard {
                Heard::First => {
                    self.interrupted.set(Some(signal));
                    self.deadline.set(Some(now + STOPPED_CLEANUP));
                    if let Some(call) = call.as_deref_mut() {
                        call.stop(Stop::Int);
                    }
                }
                Heard::Repeat => {}
                Heard::Again => self.abandon("abandoned", call.as_deref_mut()),
            }
        }
        if self.deadline.get().is_some_and(|at| now >= at) {
            self.abandon("out of time to clean up", call);
        }
    }

    /// Gives the cleanup up, once, killing `call` and whatever is still stopping.
    fn abandon(&self, why: &'static str, call: Option<&mut Box<dyn Call>>) {
        if self.abandoned.get().is_some() {
            return;
        }
        self.abandoned.set(Some(why));
        if let Some(call) = call {
            call.stop(Stop::Kill);
        }
        for draining in self.draining.borrow_mut().iter_mut() {
            draining.stop(Stop::Kill);
        }
    }

    /// Waits for `call` to end, for `limit` at most, until the cleanup is abandoned.
    fn wait(&self, mut call: Box<dyn Call>, limit: Option<Duration>) -> DockerResult {
        let deadline = limit.map(|limit| self.host.now() + limit);
        loop {
            self.observe(Some(&mut call));
            if let Some(why) = self.abandoned.get() {
                return DockerResult::failed(why);
            }
            if let Some(result) = call.poll() {
                return result;
            }
            if deadline.is_some_and(|at| self.host.now() >= at) {
                call.stop(Stop::Term);
                self.draining.borrow_mut().push(call);
                return DockerResult::failed("timed out");
            }
            self.host.tick();
        }
    }

    /// A step of the run, its output shown, unless the run was interrupted: whether it passed.
    pub(crate) fn step(&self, args: &[String]) -> bool {
        self.observe(None);
        if self.interrupted.get().is_some() {
            return false;
        }
        self.wait(self.host.docker(args, false), None).code == Some(0)
    }

    /// Keeps the first reason the run was blind to a working container's build.
    pub(crate) fn blind_to(&self, why: Option<String>) {
        let mut blind = self.blind.borrow_mut();
        if blind.is_none() {
            *blind = why;
        }
    }

    /// Removes what dead runs left, until a signal stops it: whether the run goes on.
    fn sweep(&self) -> bool {
        self.blind_to(remove_leftovers(self.host, &mut |args| {
            if self.interrupted.get().is_some() {
                DockerResult::failed("interrupted")
            } else {
                self.quiet(args)
            }
        }));
        self.observe(None);
        self.interrupted.get().is_none()
    }

    /// A quiet command, bounded by [`QUIET_TIMEOUT`], unless the cleanup was abandoned.
    pub(crate) fn quiet(&self, args: &[String]) -> DockerResult {
        self.observe(None);
        if let Some(why) = self.abandoned.get() {
            return DockerResult::failed(why);
        }
        let result = self.wait(self.host.docker(args, true), Some(QUIET_TIMEOUT));
        if result.code.is_none() && result.err == "timed out" {
            let shown: Vec<&str> = args.iter().take(2).map(String::as_str).collect();
            return DockerResult::failed(&format!("docker {} timed out", shown.join(" ")));
        }
        result
    }
}

/// The labels on everything a run makes: its own, its owner pid and its host.
pub(crate) fn labels(pid: u32, id: &str) -> Vec<String> {
    [
        format!("{LABEL}=1"),
        format!("{OWNER_LABEL}={pid}"),
        format!("{HOST_LABEL}={id}"),
    ]
    .into_iter()
    .flat_map(|label| ["--label".to_owned(), label])
    .collect()
}

pub(crate) fn owned(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| (*word).to_owned()).collect()
}

/// The image's build, of the Dockerfile's `stage`, or its last when there is none.
pub(crate) fn build_command(
    image: &str,
    labels: &[String],
    build_args: &[(String, String)],
    dir: &str,
    stage: Option<&str>,
) -> Vec<String> {
    let mut build = owned(&["build"]);
    build.extend(stage.iter().flat_map(|stage| owned(&["--target", stage])));
    build.extend(owned(&["--tag", image]));
    build.extend(labels.iter().cloned());
    for (name, value) in build_args {
        build.extend(["--build-arg".to_owned(), format!("{name}={value}")]);
    }
    build.extend([
        "-f".to_owned(),
        format!("{dir}/tests/real/Dockerfile"),
        dir.to_owned(),
    ]);
    build
}

/// The Dockerfile's stage a run's image is built from: a suite with one of its own runs alone.
fn stage(request: &Request) -> Option<&'static str> {
    request.suites.iter().find_map(|suite| suite.stage())
}

/// What a suite's container may use, and where it goes.
struct Limits {
    cpus: String,
    memory: String,
    placement: Placement,
}

/// A suite's container.
fn suite_run(
    suite: Suite,
    request: &Request,
    container: &str,
    labels: &[String],
    image: &str,
    limits: &Limits,
) -> Result<Vec<String>, Refused> {
    let mut run = owned(&["run", "--rm"]);
    run.extend(owned(&[
        "--init",
        // The init passes a forwarded signal to the suite's whole process group, not to make
        // alone, or to falsify's shell alone: each waits out a SIGINT for the child it is
        // running, so the suite would never get it. So a stop reaches the suite, which prints
        // what it ran, before the client's grace runs out.
        "--env",
        "TINI_KILL_PROCESS_GROUP=1",
        // The suite's outermost capped claims the container's PID namespace, which covers every
        // capped below it: the container has no systemd to give one a scope.
        "--env",
        "BZ_CAPPED_OWNS_PID_NAMESPACE=1",
        "--name",
        container,
    ]));
    run.extend(labels.iter().cloned());
    if let Some(user) = suite.user() {
        run.extend(owned(&["--user", user]));
    }
    // Chromium needs more shared memory than a container's default 64 MB.
    run.extend(owned(&[
        "--network",
        "none",
        "--shm-size",
        "1g",
        "--cpus",
        &limits.cpus,
    ]));
    run.extend(limits.placement.flags());
    // The same for memory and memory plus swap: no swap, so a runaway meets the cap at once.
    run.extend(owned(&[
        "--memory",
        &limits.memory,
        "--memory-swap",
        &limits.memory,
        image,
    ]));
    run.extend(suite_command(suite, request)?);
    Ok(run)
}

/// Checks the budgets' variables before anything is built for a run that would refuse them.
fn check_budgets(host: &dyn Host) -> Result<(), Refused> {
    cpu_budget(host.var(CPUS_VAR).as_deref(), host.cores())?;
    memory_budget(host.var(MEMORY_VAR).as_deref(), host.total_memory(), true)?;
    Ok(())
}

/// The run's name for a signal's exit: 128 + its number.
fn exit_for(signal: i32) -> i32 {
    128 + signal
}

/// Runs the suites `args` names; the exit code, 128 + the signal's number once one arrived. The
/// first signal stops the command in flight with a SIGINT, and the run cleans up within
/// [`STOPPED_CLEANUP`]; a copy of it, within `REPEATED_STOP`, changes nothing. A later signal, or
/// the deadline, abandons the cleanup, so a wedged docker can't hold the run, and the next run's
/// sweep removes what was left.
///
/// Two limits: a signal in the moment between the last look for one and the exit is lost, and
/// the run exits as it would have; and a panic, which the workspace's lints leave little room
/// for, aborts the run without its cleanup, as a SIGKILL does, leaving what it made to the next
/// run's sweep.
///
/// # Errors
///
/// What the command line or the budgets' variables refuse, before anything is done, and a build
/// context that couldn't be made, after the run has cleaned up. `--pins` errs only on pins that
/// can't be read: it looks at nothing else of the machine, so it runs on a CI runner too.
pub fn run(args: &[String], host: &dyn Host) -> Result<i32, Error> {
    let request = parse_args(args)?;
    if request.pins {
        for (name, value) in host.pins()? {
            host.tell(&format!("{name}={value}"));
        }
        return Ok(0);
    }
    check_budgets(host)?;
    if request.dry_run {
        return dry_run(&request, host).map(|()| 0);
    }
    cleaned_up(host, |runner, made| suites(&request, runner, made))
}

/// Runs `body` with a runner on `host`, then removes what it made, on every exit it can observe:
/// the exit code, 128 + the signal's number once one arrived. Its sweep removes what dead runs
/// left first, unless a signal stops it.
pub(crate) fn cleaned_up(
    host: &dyn Host,
    body: impl FnOnce(&Runner<'_>, &mut Made) -> Result<i32, Error>,
) -> Result<i32, Error> {
    let runner = Runner {
        host,
        interrupted: Cell::new(None),
        stops: Cell::default(),
        deadline: Cell::new(None),
        abandoned: Cell::new(None),
        draining: RefCell::default(),
        blind: RefCell::default(),
    };
    let mut made = Made::default();
    let outcome = if runner.sweep() {
        body(&runner, &mut made)
    } else {
        Ok(1)
    };
    clean_up(&runner, &made);
    if let Some(why) = runner.blind.take() {
        host.say(&format!(
            "test-real: the sweep is blind to the working containers builds leave, and keeps \
             them: {why}"
        ));
    }
    // A signal during the last of the cleanup, after its last command, still sets the exit code.
    runner.observe(None);
    let code = outcome?;
    Ok(runner.interrupted.get().map_or(code, exit_for))
}

/// What a run made, for its cleanup.
#[derive(Debug, Default)]
pub(crate) struct Made {
    pub(crate) dir: Option<String>,
    pub(crate) image: Option<String>,
    /// The tag its build gave the working containers it makes.
    pub(crate) tag: Option<String>,
    pub(crate) containers: Vec<String>,
}

fn suites(request: &Request, runner: &Runner<'_>, made: &mut Made) -> Result<i32, Error> {
    let host = runner.host;
    let prepared = host.prepare(&request.base, &run_prefix(host.pid()))?;
    let dir = prepared.dir.to_string_lossy().into_owned();
    made.dir = Some(dir.clone());
    let name = Path::new(&dir)
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    let image = format!("{REPOSITORY}:{name}");
    made.image = Some(image.clone());
    let labels = labels(host.pid(), &host_name(host));
    let mut build_args = prepared.build_args;
    build_args.push(("BASE_REF".to_owned(), BASE_REF.to_owned()));
    let tag = run_tag(host, &name);
    build_args.push((RUN_ARG.to_owned(), tag.clone()));
    made.tag = Some(tag);
    if !runner.step(&build_command(
        &image,
        &labels,
        &build_args,
        &dir,
        stage(request),
    )) {
        return Ok(1);
    }
    let probes = [
        format!("{name}-slice-probe-0"),
        format!("{name}-slice-probe-1"),
    ];
    // A probe whose stop timed out may outlive the run, but for the removal on the way out.
    made.containers.extend(probes.iter().cloned());
    let probe = Probe {
        image: &image,
        names: &probes,
        labels: &labels,
    };
    let placement = slice_parent(host, &mut |args| runner.quiet(args), &probe, &|| {
        runner.observe(None);
        runner.interrupted.get().is_some()
    });
    runner.observe(None);
    if runner.interrupted.get().is_some() {
        return Ok(1);
    }
    if let Placement::Outside(why) = &placement {
        if !host.disposable() {
            host.say(&format!(
                "test-real: {why}, so its containers would run outside the memory cap every \
                 capped run shares. Refusing to start: run it where containers join {SLICE} \
                 (rootless Podman, or rootless Docker with the systemd cgroup driver, under a \
                 user systemd), or on a disposable host. Rootful Docker and Docker Desktop put \
                 containers outside it, so a workstation can't run it on them"
            ));
            return Ok(1);
        }
        host.say(&format!(
            "test-real: {why}, so on this disposable host each container gets a quarter of the \
             machine's memory, outside the cap every capped run shares"
        ));
    }
    let in_slice = placement == Placement::InSlice;
    let limits = Limits {
        cpus: cpu_budget(host.var(CPUS_VAR).as_deref(), host.cores())?,
        memory: memory_budget(
            host.var(MEMORY_VAR).as_deref(),
            host.total_memory(),
            in_slice,
        )?,
        placement,
    };
    let mut failed: Vec<&str> = vec![];
    for suite in &request.suites {
        let container = format!("{name}-{}", suite.name());
        made.containers.push(container.clone());
        let run = suite_run(*suite, request, &container, &labels, &image, &limits)?;
        let passed = runner.step(&run);
        if runner.interrupted.get().is_some() {
            return Ok(1);
        }
        if !passed {
            failed.push(suite.name());
        }
    }
    let names: Vec<&str> = request.suites.iter().map(|suite| suite.name()).collect();
    host.tell(&if failed.is_empty() {
        format!("test-real: {} passed", names.join(", "))
    } else {
        format!("test-real: {} failed", failed.join(", "))
    });
    Ok(i32::from(!failed.is_empty()))
}

/// Removes what the run made, and says what it couldn't and why.
pub(crate) fn clean_up(runner: &Runner<'_>, made: &Made) {
    let mut left: Vec<(String, String)> = vec![];
    // First, as they pin the parent layers of the run's image.
    if let Some(tag) = &made.tag {
        let working = working_containers(runner.host, &mut |args| runner.quiet(args));
        let kept = remove(&working, &mut |args| runner.quiet(args), |found| {
            found == tag
        });
        for (id, result) in kept {
            left.push((format!("build container {}", short(&id)), reason(&result)));
        }
        runner.blind_to(working.blind);
    }
    // `--rm` usually got there first; a container whose docker client died did not.
    if !made.containers.is_empty() {
        let mut rm = owned(&["rm", "--force"]);
        rm.extend(made.containers.iter().cloned());
        let forced = runner.quiet(&rm);
        // A removal killed partway leaves a container listed, "removing", that one more `rm`
        // finishes. Podman may call that `rm` "not known" yet still list it, so it lists again.
        match still_listed(runner, made) {
            Some(listed) => {
                for name in &listed {
                    let again = runner.quiet(&owned(&["rm", name]));
                    if !gone(&again) {
                        left.push((name.clone(), reason(&again)));
                    }
                }
                if !listed.is_empty() {
                    for name in still_listed(runner, made).unwrap_or_default() {
                        if !left.iter().any(|(what, _)| *what == name) {
                            left.push((name, "still listed after its rm".to_owned()));
                        }
                    }
                }
            }
            None if !gone(&forced) => {
                let why = reason(&forced);
                left.extend(made.containers.iter().map(|c| (c.clone(), why.clone())));
            }
            None => {}
        }
    }
    // By tag, unforced: another run's tag on the same image keeps it.
    if let Some(image) = &made.image {
        let removed = runner.quiet(&owned(&["image", "rm", image]));
        if !gone(&removed) {
            // Podman removes the tag and its image, then fails on a parent layer the image
            // shares with something else, such as a container an interrupted build left.
            let tagged = runner.quiet(&owned(&["image", "inspect", "--format", "{{.Id}}", image]));
            if tagged.code != Some(0) && gone(&tagged) {
                runner.host.say(&format!(
                    "test-real: removed {image}; docker kept a layer it shares: {}",
                    reason(&removed)
                ));
            } else {
                left.push((image.clone(), reason(&removed)));
            }
        }
    }
    if let Some(dir) = &made.dir {
        runner.host.remove_dir(Path::new(dir));
    }
    if !left.is_empty() {
        runner.host.say(&format!(
            "test-real: left {}; the next run's sweep removes them",
            by_reason(&left)
        ));
    }
}

/// The containers the run made that docker still lists, or nothing when docker couldn't list
/// them. Listed by the run's labels, not its image, which another run's tag may name, and kept to
/// the names the run gave, since a run in another PID namespace may share its pid.
fn still_listed(runner: &Runner<'_>, made: &Made) -> Option<Vec<String>> {
    let host = runner.host;
    let listed = labelled_as(&mut |args| runner.quiet(args), host.pid(), &host_name(host))?;
    Some(
        listed
            .into_iter()
            .filter(|name| made.containers.contains(name))
            .collect(),
    )
}

/// What a failed docker command said went wrong, on one line.
pub(crate) fn reason(result: &DockerResult) -> String {
    let said = errors(&result.err).join("; ");
    match result.code {
        Some(code) if said.is_empty() => format!("exit status {code}"),
        _ => said,
    }
}

/// What was left, each reason once after everything it kept: `a, b (why); c (other)`.
fn by_reason(left: &[(String, String)]) -> String {
    let mut groups: Vec<(&str, Vec<&str>)> = vec![];
    for (what, why) in left {
        match groups.iter_mut().find(|(reason, _)| reason == why) {
            Some((_, names)) => names.push(what),
            None => groups.push((why, vec![what])),
        }
    }
    groups
        .iter()
        .map(|(why, names)| format!("{} ({why})", names.join(", ")))
        .collect::<Vec<_>>()
        .join("; ")
}

/// The name a dry run gives its run, its owner pid 0, which no sweep reads as an owner.
pub const DRY_RUN_NAME: &str = "bz-real-0-dry-run";
/// The build context a dry run names in its build.
pub const DRY_RUN_CONTEXT: &str = "<context>";

/// Prints the docker commands a run would start, one a line with its words as a shell reads them:
/// the build, its pins read from the worktree, and each suite's container, in the slice. It
/// sweeps nothing, makes no context, and starts nothing.
fn dry_run(request: &Request, host: &dyn Host) -> Result<(), Error> {
    let mut build_args = host.pins()?;
    build_args.push(("BASE_REF".to_owned(), BASE_REF.to_owned()));
    build_args.push((RUN_ARG.to_owned(), run_tag(host, DRY_RUN_NAME)));
    let image = format!("{REPOSITORY}:{DRY_RUN_NAME}");
    let labels = labels(0, &host_name(host));
    let limits = Limits {
        cpus: cpu_budget(host.var(CPUS_VAR).as_deref(), host.cores())?,
        memory: memory_budget(host.var(MEMORY_VAR).as_deref(), host.total_memory(), true)?,
        placement: Placement::InSlice,
    };
    let mut commands = vec![build_command(
        &image,
        &labels,
        &build_args,
        DRY_RUN_CONTEXT,
        stage(request),
    )];
    for suite in &request.suites {
        let container = format!("{DRY_RUN_NAME}-{}", suite.name());
        commands.push(suite_run(
            *suite, request, &container, &labels, &image, &limits,
        )?);
    }
    for command in commands {
        let words: Vec<String> = command.iter().map(|word| shell_word(word)).collect();
        host.tell(&format!("docker {}", words.join(" ")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use bazhen_rails::stops::REPEATED_STOP;

    use crate::fake::{
        Answer, FAKE_START, Fake, GIB, HOST, IMAGE, OWN_PID, PINS, PROBE_ID, PROBES, RUN, SPACE,
        passing, result, user_slice, verb, with_storage, working_id,
    };
    use crate::sweep::owner_of;
    use crate::working::{RUN_ARG, short};

    const SIGHUP: i32 = 1;
    const SIGINT: i32 = 2;
    const SIGTERM: i32 = 15;
    /// tini's setting that passes a signal to the whole process group of the command it runs.
    const GROUP_SIGNAL: &str = "TINI_KILL_PROCESS_GROUP=1";
    /// What asks a suite's outermost capped to claim the container's PID namespace.
    const OWNS_NAMESPACE: &str = "BZ_CAPPED_OWNS_PID_NAMESPACE=1";
    const ALL_SUITES: [&str; 11] = [
        "api", "e2e", "gallery", "falsify", "rust", "holder", "mutants", "soak", "fleet",
        "--group", "signal",
    ];

    fn words(words: &[&str]) -> Vec<String> {
        words.iter().map(|word| (*word).to_owned()).collect()
    }

    fn ran(fake: &Fake, args: &[&str]) -> i32 {
        run(&words(args), fake).unwrap()
    }

    /// A suite's own container, not the probe that checks where containers land.
    fn is_suite_run(args: &[String]) -> bool {
        args.first().is_some_and(|word| word == "run") && !args.iter().any(|a| a == "--detach")
    }

    fn suite_runs(fake: &Fake) -> Vec<Vec<String>> {
        fake.calls()
            .into_iter()
            .filter(|c| is_suite_run(c))
            .collect()
    }

    fn first_suite_run(fake: &Fake) -> Vec<String> {
        suite_runs(fake).into_iter().next().unwrap()
    }

    /// The argument after `flag` in a command.
    fn value_after(args: &[String], flag: &str) -> Option<String> {
        let at = args.iter().position(|arg| arg == flag)?;
        args.get(at + 1).cloned()
    }

    /// Whether `--env <pair>` is one of docker's options: before the image, past which a word is
    /// the suite's argument, and the whole pair, not the start of a longer one.
    fn sets_env(args: &[String], pair: &str) -> bool {
        args.iter()
            .position(|arg| arg == IMAGE)
            .and_then(|image| args.get(..image))
            .is_some_and(|options| {
                options
                    .windows(2)
                    .any(|w| matches!(w, [flag, value] if flag == "--env" && value == pair))
            })
    }

    fn cleanup(fake: &Fake) -> Vec<Vec<String>> {
        fake.calls()
            .into_iter()
            .filter(|c| c.first().is_some_and(|w| w == "rm") || verb(c) == "image rm")
            .collect()
    }

    fn removed_all(containers: &[&str]) -> Vec<String> {
        let mut rm = words(&["rm", "--force"]);
        rm.extend(PROBES.iter().map(|probe| (*probe).to_owned()));
        rm.extend(containers.iter().map(|c| format!("{RUN}-{c}")));
        rm
    }

    fn said(fake: &Fake) -> String {
        fake.said().join("\n")
    }

    fn probe_has_pid(args: &[String]) -> Answer {
        if verb(args) == "inspect --format" {
            result(0, &format!("4343 {PROBE_ID}\n"), "")
        } else {
            passing(args)
        }
    }

    fn is_holder(args: &[String]) -> bool {
        is_suite_run(args) && args.iter().any(|arg| arg == "test-holder")
    }

    fn holder_hangs(args: &[String]) -> Answer {
        if is_holder(args) {
            Answer::Pending
        } else {
            passing(args)
        }
    }

    fn when(kind: &'static str, answer: Answer) -> impl Fn(&[String]) -> Answer {
        move |args: &[String]| {
            let first = args.first().map_or("", String::as_str);
            if verb(args) == kind || first == kind {
                answer.clone()
            } else {
                passing(args)
            }
        }
    }

    fn in_user_slice() -> String {
        format!("{}/libpod-{PROBE_ID}.scope", user_slice())
    }

    fn elsewhere() -> String {
        format!("/bazhen.slice/{SLICE}/docker-{PROBE_ID}.scope")
    }

    #[test]
    fn names_its_run_image_and_containers_by_its_own_pid_and_host_and_labels_them_with_both() {
        let fake = Fake::new(passing);
        assert_eq!(ran(&fake, &["api"]), 0);
        let calls = fake.calls();
        let build = calls
            .iter()
            .find(|c| c.first().is_some_and(|w| w == "build"))
            .unwrap();
        let suite = first_suite_run(&fake);
        for command in [build, &suite] {
            assert!(command.contains(&format!("{OWNER_LABEL}={OWN_PID}")));
            assert!(command.contains(&format!("{HOST_LABEL}={HOST}/{SPACE}")));
            assert!(command.contains(&format!("{LABEL}=1")));
            assert!(command.contains(&IMAGE.to_owned()));
        }
        assert_eq!(value_after(build, "--tag").as_deref(), Some(IMAGE));
        let build_args: Vec<String> = build
            .iter()
            .zip(build.iter().skip(1))
            .filter(|(flag, _)| *flag == "--build-arg")
            .map(|(_, arg)| arg.clone())
            .collect();
        assert_eq!(
            build_args,
            [
                format!("NODE_IMAGE={}", PINS[0].1),
                format!("PNPM_VERSION={}", PINS[1].1),
                format!("BASE_REF={BASE_REF}"),
                format!("{RUN_ARG}={HOST}/{SPACE}/{RUN}"),
            ]
        );
        assert_eq!(value_after(&suite, "--name"), Some(format!("{RUN}-api")));
        assert_eq!(owner_of(RUN), Some(OWN_PID));
    }

    #[test]
    fn builds_the_desktop_suites_own_stage_for_it_and_the_last_one_for_every_other() {
        let stage = |suite: &str| {
            let fake = Fake::new(passing);
            assert_eq!(ran(&fake, &[suite]), 0);
            let calls = fake.calls();
            let build = calls.iter().find(|c| verb(c).starts_with("build")).unwrap();
            value_after(build, "--target")
        };
        assert_eq!(stage("desktop").as_deref(), Some("desktop"));
        assert_eq!([stage("api"), stage("gallery")], [None, None]);
    }

    #[test]
    fn has_every_suites_init_pass_a_signal_to_the_suites_whole_group() {
        let fake = Fake::new(passing);
        assert_eq!(ran(&fake, &ALL_SUITES), 0);
        let mut runs = suite_runs(&fake);
        for apart in ["computers", "page", "desktop"] {
            let fake = Fake::new(passing);
            assert_eq!(ran(&fake, &[apart]), 0);
            runs.extend(suite_runs(&fake));
        }
        let seen: Vec<(Option<String>, bool, bool, bool)> = runs
            .iter()
            .map(|c| {
                (
                    value_after(c, "--name"),
                    c.contains(&"--init".to_owned()),
                    sets_env(c, GROUP_SIGNAL),
                    sets_env(c, OWNS_NAMESPACE),
                )
            })
            .collect();
        let wanted: Vec<_> = Suite::ALL
            .iter()
            .map(|s| (Some(format!("{RUN}-{}", s.name())), true, true, true))
            .collect();
        assert_eq!(seen, wanted);
    }

    #[test]
    fn passes_any_signal_on_to_the_running_suite_as_sigint() {
        for signal in [SIGINT, SIGHUP, SIGTERM] {
            let fake = Fake::new(holder_hangs).signal_when("run --rm", signal);
            assert_eq!(ran(&fake, &["holder"]), 128 + signal);
            assert_eq!(fake.stopped(), [Stop::Int], "{signal}");
        }
    }

    #[test]
    fn gives_each_suites_container_cpus_and_a_memory_cap_with_no_swap_beyond_it() {
        let fake = Fake::new(passing);
        assert_eq!(ran(&fake, &["api"]), 0);
        let suite = first_suite_run(&fake);
        assert_eq!(value_after(&suite, "--cpus").as_deref(), Some("8"));
        assert_eq!(
            value_after(&suite, "--memory"),
            Some((16 * GIB).to_string())
        );
        assert_eq!(
            value_after(&suite, "--memory-swap"),
            value_after(&suite, "--memory")
        );
    }

    #[test]
    fn puts_each_suites_container_in_the_slice_where_a_probe_lands_however_deep() {
        for cgroup in [in_user_slice(), format!("{}/container", in_user_slice())] {
            let fake = Fake::new(probe_has_pid)
                .workstation()
                .lands(&cgroup, Some(1 << 34));
            assert_eq!(ran(&fake, &["api"]), 0);
            assert_eq!(
                value_after(&first_suite_run(&fake), "--cgroup-parent").as_deref(),
                Some(SLICE)
            );
            assert_eq!(
                value_after(&first_suite_run(&fake), "--memory"),
                Some((32 * GIB).to_string())
            );
        }
    }

    #[test]
    fn stops_the_probe_it_started_and_tries_once_more_where_it_couldnt_read_where_it_landed() {
        let fake = Fake::new(passing);
        assert_eq!(ran(&fake, &["api"]), 0);
        let calls = fake.calls();
        assert_eq!(
            calls.iter().filter(|c| verb(c) == "run --detach").count(),
            2
        );
        let stopped: Vec<&str> = calls
            .iter()
            .filter(|c| c.first().is_some_and(|w| w == "stop"))
            .filter_map(|c| c.last().map(String::as_str))
            .collect();
        assert_eq!(stopped, PROBES);
    }

    #[test]
    fn on_a_disposable_host_runs_outside_a_slice_it_cant_use_and_says_so() {
        let uncapped = Fake::new(probe_has_pid).lands(&in_user_slice(), None);
        let away = Fake::new(probe_has_pid).lands(&elsewhere(), Some(1 << 34));
        for (fake, why) in [
            (&uncapped, format!("{SLICE} has no memory cap")),
            (&away, format!("lands in {}", elsewhere())),
        ] {
            assert_eq!(ran(fake, &["api"]), 0);
            let suite = first_suite_run(fake);
            assert!(!suite.contains(&"--cgroup-parent".to_owned()));
            assert_eq!(
                value_after(&suite, "--memory"),
                Some((16 * GIB).to_string())
            );
            assert!(said(fake).contains(&why), "{}", said(fake));
            assert!(said(fake).contains("a quarter of the machine"));
        }
    }

    /// What a run on a machine people work on did, where the probe answers `answer` and lands
    /// in `cgroup` under a slice capped at `cap`.
    fn on_a_workstation(
        answer: impl Fn(&[String]) -> Answer + 'static,
        cgroup: Option<String>,
        cap: Option<u64>,
        why: &str,
    ) {
        let mut fake = Fake::new(answer).workstation();
        if let Some(cgroup) = cgroup {
            fake = fake.lands(&cgroup, cap);
        }
        assert_eq!(ran(&fake, &["api"]), 1);
        assert_eq!(suite_runs(&fake), [] as [Vec<String>; 0]);
        assert!(cleanup(&fake).contains(&words(&["image", "rm", IMAGE])));
        assert!(said(&fake).contains("Refusing to start"));
        assert!(said(&fake).contains(why), "{} lacks {why}", said(&fake));
    }

    #[test]
    fn refuses_to_run_outside_the_slice_on_a_machine_people_work_on() {
        on_a_workstation(passing, None, None, "cgroup couldn't be read");
        on_a_workstation(
            probe_has_pid,
            Some(elsewhere()),
            None,
            &format!("lands in {}", elsewhere()),
        );
        on_a_workstation(
            probe_has_pid,
            Some(in_user_slice()),
            None,
            &format!("{SLICE} has no memory cap"),
        );
        on_a_workstation(
            probe_has_pid,
            Some(in_user_slice()),
            Some(64 * GIB),
            "has no memory cap",
        );
        on_a_workstation(
            when("run --detach", result(125, "", "")),
            None,
            None,
            "wouldn't start",
        );
        // A runtime in a pid namespace of its own hands back a pid that means another process here.
        let ours = format!("{}/bazhen-capped-1.scope", user_slice());
        on_a_workstation(
            probe_has_pid,
            Some(ours.clone()),
            Some(1 << 34),
            &format!("names a process in {ours}"),
        );
    }

    #[test]
    fn removes_both_probes_on_the_way_out_should_a_probes_own_stop_have_left_one() {
        let fake = Fake::new(probe_has_pid).lands(&in_user_slice(), Some(1 << 34));
        assert_eq!(ran(&fake, &["api"]), 0);
        assert_eq!(
            cleanup(&fake),
            [removed_all(&["api"]), words(&["image", "rm", IMAGE])]
        );
        assert_eq!(fake.told(), ["test-real: api passed"]);
    }

    #[test]
    fn starts_no_second_probe_once_interrupted_and_doesnt_call_the_interruption_a_refusal() {
        let first_probe_hangs = |args: &[String]| {
            if verb(args) != "run --detach" {
                passing(args)
            } else if args.contains(&PROBES[0].to_owned()) {
                Answer::Pending
            } else {
                result(125, "", "")
            }
        };
        let fake = Fake::new(first_probe_hangs)
            .workstation()
            .signal_when("run --detach", SIGINT);
        assert_eq!(ran(&fake, &["api"]), 130);
        assert_eq!(
            fake.calls()
                .iter()
                .filter(|c| verb(c) == "run --detach")
                .count(),
            1
        );
        assert!(!said(&fake).contains("Refusing to start"));
    }

    #[test]
    fn removes_its_image_and_context_when_the_build_fails_and_runs_no_suite() {
        let fake = Fake::new(when("build", result(1, "", "")));
        assert_eq!(ran(&fake, &["api"]), 1);
        assert_eq!(suite_runs(&fake), [] as [Vec<String>; 0]);
        assert_eq!(cleanup(&fake), [words(&["image", "rm", IMAGE])]);
        assert_eq!(fake.removed(), [PathBuf::from(format!("/tmp/{RUN}"))]);
    }

    #[test]
    fn removes_its_containers_image_and_context_when_a_suite_fails_after_running_the_rest() {
        let holder_fails = |args: &[String]| {
            if is_holder(args) {
                result(1, "", "")
            } else {
                passing(args)
            }
        };
        let fake = Fake::new(holder_fails);
        assert_eq!(ran(&fake, &["holder", "api"]), 1);
        assert_eq!(suite_runs(&fake).len(), 2);
        assert_eq!(
            cleanup(&fake),
            [
                removed_all(&["holder", "api"]),
                words(&["image", "rm", IMAGE])
            ]
        );
        assert_eq!(fake.removed(), [PathBuf::from(format!("/tmp/{RUN}"))]);
        assert_eq!(fake.told(), ["test-real: holder failed"]);
    }

    #[test]
    fn stops_the_running_suite_on_sigterm_runs_no_other_cleans_up_and_exits_143() {
        let fake = Fake::new(holder_hangs).signal_when("run --rm", SIGTERM);
        assert_eq!(ran(&fake, &["holder", "api"]), 143);
        assert_eq!(fake.stopped(), [Stop::Int]);
        assert_eq!(suite_runs(&fake).len(), 1);
        assert_eq!(
            cleanup(&fake),
            [removed_all(&["holder"]), words(&["image", "rm", IMAGE])]
        );
        assert_eq!(fake.removed(), [PathBuf::from(format!("/tmp/{RUN}"))]);
        assert_eq!(fake.told(), [] as [String; 0]);
    }

    #[test]
    fn stops_an_interrupted_build_removes_whatever_it_tagged_and_exits_130() {
        let fake = Fake::new(when("build", Answer::Pending)).signal_when("build --tag", SIGINT);
        assert_eq!(ran(&fake, &["api"]), 130);
        assert_eq!(fake.stopped(), [Stop::Int]);
        assert_eq!(suite_runs(&fake), [] as [Vec<String>; 0]);
        assert_eq!(cleanup(&fake), [words(&["image", "rm", IMAGE])]);
        assert_eq!(fake.removed(), [PathBuf::from(format!("/tmp/{RUN}"))]);
    }

    /// A host whose build hangs until a SIGTERM stops it, with the working containers `listed`,
    /// each as the digit of its id, its state and its build's tag.
    fn interrupted_build(listed: &[(char, &'static str, Option<String>)]) -> Fake {
        let states = listed
            .iter()
            .map(|(digit, state, _)| (working_id(*digit), *state))
            .collect();
        listed
            .iter()
            .fold(
                Fake::new(with_storage(states, when("build", Answer::Pending))),
                |fake, (digit, _, tag)| fake.working(&working_id(*digit), tag.as_deref()),
            )
            .alive(&[222])
            .signal_when("build --tag", SIGTERM)
    }

    fn own_tag() -> String {
        format!("{HOST}/{SPACE}/{RUN}")
    }

    #[test]
    fn force_removes_the_working_containers_its_interrupted_build_left_before_its_image() {
        let fake = interrupted_build(&[
            ('a', "storage", Some(own_tag())),
            ('b', "storage", Some(own_tag())),
            (
                'c',
                "storage",
                Some(format!("{HOST}/{SPACE}/bz-real-222-cccccc")),
            ),
            ('d', "storage", Some(format!("devcontainer/{RUN}"))),
            ('e', "storage", Some(format!("{HOST}/{SPACE}/{RUN}-other"))),
            ('f', "storage", None),
            ('0', "exited", Some(own_tag())),
        ]);
        assert_eq!(ran(&fake, &["api"]), 143);
        assert_eq!(
            cleanup(&fake),
            [
                words(&["rm", "--force", &working_id('a')]),
                words(&["rm", "--force", &working_id('b')]),
                words(&["image", "rm", IMAGE]),
            ]
        );
        assert_eq!(said(&fake), "");
    }

    #[test]
    fn says_which_working_container_its_force_couldnt_remove_and_why() {
        let states = vec![(working_id('a'), "storage")];
        let refuses = with_storage(states, |args: &[String]| {
            if args.starts_with(&words(&["rm", "--force"])) {
                result(125, "", "Error: removing storage: device or resource busy")
            } else {
                passing(args)
            }
        });
        let fake = Fake::new(refuses).working(&working_id('a'), Some(own_tag().as_str()));
        assert_eq!(ran(&fake, &["api"]), 0);
        assert!(
            said(&fake).contains(&format!(
                "left build container {} (Error: removing storage: device or resource busy)",
                short(&working_id('a'))
            )),
            "{}",
            said(&fake)
        );
    }

    #[test]
    fn warns_once_a_run_that_it_cant_read_which_run_left_a_working_container_and_keeps_it() {
        let states = vec![(working_id('a'), "storage"), (working_id('b'), "storage")];
        let fake = Fake::new(with_storage(states, passing));
        assert_eq!(ran(&fake, &["api"]), 0);
        let blind: Vec<String> = fake
            .said()
            .into_iter()
            .filter(|line| line.contains("blind"))
            .collect();
        assert_eq!(blind.len(), 1, "{blind:?}");
        let line = blind.first().unwrap();
        assert!(line.contains(&working_id('a')), "{line}");
        let ids = [working_id('a'), working_id('b')];
        assert!(!fake.calls().iter().flatten().any(|word| ids.contains(word)));
    }

    #[test]
    fn exits_128_and_the_signals_number_when_it_arrives_during_a_passing_runs_cleanup() {
        let fake = Fake::new(when("image rm", Answer::Pending)).signal_when("image rm", SIGHUP);
        assert_eq!(ran(&fake, &["api"]), 129);
        assert_eq!(fake.stopped(), [Stop::Int]);
    }

    #[test]
    fn exits_128_and_the_signals_number_when_it_arrives_after_the_cleanups_last_command() {
        let fake = Fake::new(passing).signal_when("remove_dir", SIGTERM);
        assert_eq!(ran(&fake, &["api"]), 143);
    }

    #[test]
    fn abandons_the_rest_of_its_cleanup_on_a_second_signal_and_says_what_it_left() {
        let hangs_then_wedged = |args: &[String]| {
            if args.first().is_some_and(|w| w == "rm") {
                Answer::Wedged
            } else {
                holder_hangs(args)
            }
        };
        let fake = Fake::new(hangs_then_wedged)
            .signal_when("run --rm", SIGTERM)
            .signal_after("rm --force", SIGINT, REPEATED_STOP);
        assert_eq!(ran(&fake, &["holder"]), 143);
        assert_eq!(fake.stopped(), [Stop::Int, Stop::Kill]);
        assert!(!fake.calls().iter().any(|c| verb(c) == "image rm"));
        assert_eq!(fake.removed(), [PathBuf::from(format!("/tmp/{RUN}"))]);
        assert!(
            said(&fake).contains(&format!("{RUN}-holder, {IMAGE}")),
            "{}",
            said(&fake)
        );
    }

    #[test]
    fn takes_a_copy_of_the_stop_that_arrives_with_it_as_that_stop_and_cleans_up_whole() {
        let answer = |args: &[String]| {
            if args.starts_with(&words(&["rm", "--force"])) {
                Answer::Wedged
            } else {
                holder_hangs(args)
            }
        };
        let wedged = Fake::new(answer)
            .signal_when("run --rm", SIGHUP)
            .signal_after("run --rm", SIGTERM, Duration::from_millis(500));
        assert_eq!(ran(&wedged, &["holder"]), 129);
        assert_eq!(wedged.stopped(), [Stop::Int, Stop::Term]);
        assert!(cleanup(&wedged).contains(&words(&["image", "rm", IMAGE])));
        assert_eq!(wedged.removed(), [PathBuf::from(format!("/tmp/{RUN}"))]);
    }

    #[test]
    fn gives_up_a_stopped_runs_cleanup_at_its_deadline_and_says_what_it_left() {
        let answer = |args: &[String]| {
            if args.first().is_some_and(|w| w == "rm") || verb(args) == "image rm" {
                Answer::Wedged
            } else {
                holder_hangs(args)
            }
        };
        let fake = Fake::new(answer).signal_when("run --rm", SIGTERM);
        assert_eq!(ran(&fake, &["holder"]), 143);
        assert_eq!(
            fake.stopped(),
            [Stop::Int, Stop::Term, Stop::Kill, Stop::Kill]
        );
        assert!(fake.now() < FAKE_START + STOPPED_CLEANUP + Duration::from_secs(1));
        assert_eq!(fake.removed(), [PathBuf::from(format!("/tmp/{RUN}"))]);
        assert!(
            said(&fake).contains(&format!("left {IMAGE} (out of time to clean up)")),
            "{}",
            said(&fake)
        );
    }

    #[test]
    fn stops_the_sweep_on_a_signal_and_starts_nothing_more() {
        let fake = Fake::new(when("ps --all", Answer::Pending)).signal_when("ps --all", SIGINT);
        assert_eq!(ran(&fake, &["api"]), 130);
        assert_eq!(fake.stopped(), [Stop::Int]);
        assert_eq!(fake.removed(), [] as [PathBuf; 0]);
        let kinds: Vec<String> = fake.calls().iter().map(|c| verb(c)).collect();
        assert_eq!(kinds, ["ps --all"]);
    }

    #[test]
    fn starts_no_build_once_a_signal_arrives_while_the_context_is_made() {
        let fake = Fake::new(passing).signal_when("prepare", SIGTERM);
        assert_eq!(ran(&fake, &["api"]), 143);
        assert!(
            !fake
                .calls()
                .iter()
                .any(|c| c.first().is_some_and(|w| w == "build"))
        );
        assert_eq!(cleanup(&fake), [words(&["image", "rm", IMAGE])]);
        assert_eq!(fake.removed(), [PathBuf::from(format!("/tmp/{RUN}"))]);
    }

    #[test]
    fn kills_on_a_second_signal_a_command_given_up_on_that_is_still_stopping_and_no_other() {
        for (sweep, stopped) in [
            (Answer::Pending, vec![Stop::Term, Stop::Int, Stop::Kill]),
            (
                Answer::Wedged,
                vec![Stop::Term, Stop::Int, Stop::Kill, Stop::Kill],
            ),
        ] {
            let answer = move |args: &[String]| {
                if verb(args) == "ps --all" && !args.iter().any(|arg| arg == "--external") {
                    sweep.clone()
                } else if args.first().is_some_and(|w| w == "rm") {
                    Answer::Wedged
                } else {
                    holder_hangs(args)
                }
            };
            let fake = Fake::new(answer)
                .signal_when("run --rm", SIGTERM)
                .signal_after("rm --force", SIGINT, REPEATED_STOP);
            assert_eq!(ran(&fake, &["holder"]), 143);
            assert_eq!(fake.stopped(), stopped);
        }
    }

    #[test]
    fn gives_up_a_cleanup_command_that_hangs_stops_it_and_says_what_it_left() {
        let fake = Fake::new(when("image rm", Answer::Wedged));
        assert_eq!(ran(&fake, &["api"]), 0);
        assert_eq!(fake.stopped(), [Stop::Term]);
        assert_eq!(fake.removed(), [PathBuf::from(format!("/tmp/{RUN}"))]);
        assert!(
            said(&fake).contains(&format!("left {IMAGE} (docker image rm timed out);")),
            "{}",
            said(&fake)
        );
    }

    /// The query a run lists its own containers with, by its owner and host labels.
    fn is_own_listing(args: &[String]) -> bool {
        verb(args) == "ps --all"
            && args.contains(&format!("label={OWNER_LABEL}={OWN_PID}"))
            && args.contains(&format!("label={HOST_LABEL}={HOST}/{SPACE}"))
    }

    #[test]
    fn goes_on_cleaning_up_after_a_step_fails_and_reports_only_a_real_failure() {
        let conflict = Fake::new(|args: &[String]| {
            if is_own_listing(args) {
                result(0, &format!("{}\n{RUN}-api\n", PROBES.join("\n")), "")
            } else {
                when("rm", result(1, "", "Error response from daemon: conflict"))(args)
            }
        });
        assert_eq!(ran(&conflict, &["api"]), 0);
        let verbs: Vec<String> = cleanup(&conflict).iter().map(|c| verb(c)).collect();
        let mut expected = vec!["rm --force".to_owned()];
        expected.extend(PROBES.iter().map(|p| format!("rm {p}")));
        expected.extend([format!("rm {RUN}-api"), "image rm".to_owned()]);
        assert_eq!(verbs, expected);
        assert_eq!(conflict.removed(), [PathBuf::from(format!("/tmp/{RUN}"))]);
        assert!(
            said(&conflict).contains(&format!(
                "left {}, {RUN}-api (Error response from daemon: conflict);",
                PROBES.join(", ")
            )),
            "{}",
            said(&conflict)
        );
        let nothing = Fake::new(when(
            "rm",
            result(
                1,
                "",
                &format!("Error response from daemon: No such container: {RUN}-api"),
            ),
        ));
        let notice =
            "Emulate Docker CLI using podman. Create /etc/containers/nodocker to quiet msg.";
        let not_known = Fake::new(when(
            "image rm",
            result(
                2,
                "",
                &format!("{notice}\nError: {IMAGE}: image not known\n"),
            ),
        ));
        for fake in [&nothing, &not_known] {
            assert_eq!(ran(fake, &["api"]), 0);
            assert!(!said(fake).contains("left"), "{}", said(fake));
        }
    }

    /// What Podman says when it has removed a tag and its image, then can't remove a parent
    /// layer the image shares with a container an interrupted build left.
    const SHARED_LAYER: &str = "Emulate Docker CLI using podman. Create /etc/containers/nodocker \
         to quiet msg.\nError: image used by c004db17b4cc: image is in use by a container: \
         consider listing external containers and force-removing image\n";

    fn image_rm_fails_on_a_shared_layer(tag: Answer) -> impl Fn(&[String]) -> Answer {
        move |args: &[String]| match verb(args).as_str() {
            "image rm" => result(2, "Untagged: x\nDeleted: y\n", SHARED_LAYER),
            "image inspect" => tag.clone(),
            _ => passing(args),
        }
    }

    #[test]
    fn doesnt_call_its_image_left_when_only_a_layer_it_shares_was_kept_and_says_why() {
        let fake = Fake::new(image_rm_fails_on_a_shared_layer(result(
            125,
            "",
            &format!("Error: {IMAGE}: image not known"),
        )));
        assert_eq!(ran(&fake, &["api"]), 0);
        assert!(!said(&fake).contains("left"), "{}", said(&fake));
        assert!(
            said(&fake).contains(&format!(
                "test-real: removed {IMAGE}; docker kept a layer it shares: Error: image used by \
                 c004db17b4cc: image is in use by a container"
            )),
            "{}",
            said(&fake)
        );
    }

    #[test]
    fn says_its_image_is_left_and_why_when_its_tag_still_names_it() {
        let fake = Fake::new(image_rm_fails_on_a_shared_layer(result(
            0,
            "sha256:1cd0414db4f1\n",
            "",
        )));
        assert_eq!(ran(&fake, &["api"]), 0);
        assert!(
            said(&fake).contains(&format!(
                "left {IMAGE} (Error: image used by c004db17b4cc: image is in use by a container"
            )),
            "{}",
            said(&fake)
        );
    }

    #[test]
    fn removes_a_container_its_rm_left_half_removed_before_its_image_and_only_its_own() {
        let removed = Cell::new(false);
        let half_removed = move |args: &[String]| {
            if is_own_listing(args) {
                let listed = if removed.get() {
                    String::new()
                } else {
                    format!("{RUN}-api\n")
                };
                result(0, &listed, "")
            } else if args == words(&["rm", &format!("{RUN}-api")]) {
                removed.set(true);
                result(
                    2,
                    "",
                    &format!(
                        "Error: cleaning up storage: removing container {RUN}-api root \
                         filesystem: container not known"
                    ),
                )
            } else {
                passing(args)
            }
        };
        let fake = Fake::new(half_removed);
        assert_eq!(ran(&fake, &["api"]), 0);
        assert_eq!(
            cleanup(&fake),
            [
                removed_all(&["api"]),
                words(&["rm", &format!("{RUN}-api")]),
                words(&["image", "rm", IMAGE]),
            ]
        );
        let listings: Vec<Vec<String>> = fake
            .calls()
            .into_iter()
            .filter(|c| {
                c.iter()
                    .any(|a| a.starts_with(&format!("label={OWNER_LABEL}=")))
            })
            .collect();
        assert_eq!(listings.len(), 2, "{listings:?}");
        assert!(
            listings
                .iter()
                .all(|c| is_own_listing(c) && !c.iter().any(|a| a.starts_with("ancestor="))),
            "{listings:?}"
        );
        assert!(!said(&fake).contains("left"), "{}", said(&fake));
    }

    #[test]
    fn leaves_a_container_another_run_with_its_pid_labelled_as_its_own() {
        let other = format!("bz-real-{OWN_PID}-ZzZ999-api");
        let listed = format!("{other}\n");
        let fake = Fake::new(move |args: &[String]| {
            if is_own_listing(args) {
                result(0, &listed, "")
            } else {
                passing(args)
            }
        });
        assert_eq!(ran(&fake, &["api"]), 0);
        assert_eq!(
            cleanup(&fake),
            [removed_all(&["api"]), words(&["image", "rm", IMAGE])]
        );
        assert!(!said(&fake).contains("left"), "{}", said(&fake));
    }

    #[test]
    fn says_a_container_docker_called_not_known_but_still_lists_is_left() {
        let fake = Fake::new(|args: &[String]| {
            if is_own_listing(args) {
                result(0, &format!("{RUN}-api\n"), "")
            } else if args == words(&["rm", &format!("{RUN}-api")]) {
                result(2, "", "Error: container not known")
            } else {
                passing(args)
            }
        });
        assert_eq!(ran(&fake, &["api"]), 0);
        assert!(
            said(&fake).contains(&format!("left {RUN}-api (still listed after its rm);")),
            "{}",
            said(&fake)
        );
    }

    #[test]
    fn says_which_container_is_still_there_after_its_second_rm_and_why() {
        let stuck = |args: &[String]| {
            if is_own_listing(args) {
                result(0, &format!("{RUN}-api\n"), "")
            } else if args == words(&["rm", &format!("{RUN}-api")]) {
                result(2, "", "Error: container state improper")
            } else {
                passing(args)
            }
        };
        let fake = Fake::new(stuck);
        assert_eq!(ran(&fake, &["api"]), 0);
        assert!(
            said(&fake).contains(&format!(
                "left {RUN}-api (Error: container state improper); the next run's sweep"
            )),
            "{}",
            said(&fake)
        );
    }

    #[test]
    fn builds_nothing_when_the_context_cant_be_prepared() {
        let fake = Fake::new(passing).unpreparable();
        let refused = run(&words(&["api"]), &fake);
        assert!(
            matches!(refused, Err(Error::Context(context::Error::Pins(_)))),
            "{refused:?}"
        );
        assert!(
            !fake
                .calls()
                .iter()
                .any(|c| c.first().is_some_and(|w| w == "build"))
        );
    }

    #[test]
    fn refuses_a_bad_budget_before_it_sweeps_or_builds() {
        for (name, value) in [(CPUS_VAR, "0.05"), (MEMORY_VAR, "lots")] {
            let fake = Fake::new(passing).var(name, value);
            assert!(matches!(
                run(&words(&["api"]), &fake),
                Err(Error::Refused(_))
            ));
            assert_eq!(fake.calls(), [] as [Vec<String>; 0]);
        }
    }

    #[test]
    fn refuses_before_it_sweeps_or_builds_on_a_machine_whose_memory_it_cant_read() {
        let fake = Fake::new(passing).unknown_memory();
        assert!(matches!(
            run(&words(&["api"]), &fake),
            Err(Error::Refused(Refused::NoMemory))
        ));
        assert_eq!(fake.calls(), [] as [Vec<String>; 0]);
        let set = Fake::new(passing).unknown_memory().var(MEMORY_VAR, "2");
        assert!(matches!(run(&words(&["api"]), &set), Ok(0)));
    }

    #[test]
    fn prints_the_commands_a_run_would_start_and_starts_none() {
        let fake = Fake::new(passing).dirs(&["/tmp/bz-real-111-xxxxxx".to_owned()]);
        assert_eq!(ran(&fake, &["api", "--dry-run"]), 0);
        assert_eq!(fake.calls(), [] as [Vec<String>; 0]);
        assert_eq!(fake.removed(), [] as [PathBuf; 0]);
        let told = fake.told();
        assert_eq!(told.len(), 2);
        let image = format!("{REPOSITORY}:{DRY_RUN_NAME}");
        assert_eq!(
            told.first().unwrap(),
            &format!(
                "docker build --tag {image} --label {LABEL}=1 --label {OWNER_LABEL}=0 --label \
                 {HOST_LABEL}={HOST}/{SPACE} --build-arg NODE_IMAGE={} --build-arg PNPM_VERSION={} \
                 --build-arg BASE_REF={BASE_REF} \
                 --build-arg {RUN_ARG}={HOST}/{SPACE}/{DRY_RUN_NAME} \
                 -f '{DRY_RUN_CONTEXT}/tests/real/Dockerfile' '{DRY_RUN_CONTEXT}'",
                PINS[0].1, PINS[1].1,
            )
        );
        let suite = told.get(1).unwrap();
        assert!(suite.starts_with("docker run --rm --init "), "{suite}");
        assert!(
            suite.contains(&format!("--name {DRY_RUN_NAME}-api ")),
            "{suite}"
        );
        assert!(
            suite.contains(&format!("--cgroup-parent {SLICE} ")),
            "{suite}"
        );
    }

    #[test]
    fn prints_the_api_suites_fish_3_command_in_a_dry_run() {
        let fake = Fake::new(passing);
        assert_eq!(ran(&fake, &["api", "--fish", "3", "--dry-run"]), 0);
        assert_eq!(fake.calls(), [] as [Vec<String>; 0]);
        let told = fake.told();
        assert!(
            told.get(1).unwrap().ends_with(
                "sh -c 'set -e; PATH=/opt/fish-3/bin:$PATH; export PATH; fish --version | grep \
                 '\\''^fish, version 3\\.'\\''; make test-api'"
            ),
            "{told:?}"
        );
    }

    fn copies(fake: &Fake) -> Vec<Vec<String>> {
        fake.calls()
            .into_iter()
            .filter(|c| c.first().is_some_and(|w| w == "cp"))
            .collect()
    }

    #[test]
    fn runs_the_rust_suites_named_tests_in_its_container_and_refuses_a_bad_name_before_building() {
        let fake = Fake::new(passing);
        assert_eq!(ran(&fake, &["rust", "--test", "a_test,daemon::b"]), 0);
        let suite = first_suite_run(&fake);
        assert!(
            suite.ends_with(&words(&[
                IMAGE,
                "make",
                "test-rust-all",
                "ARGS=a_test daemon::b"
            ])),
            "{suite:?}"
        );
        let whole = Fake::new(passing);
        assert_eq!(ran(&whole, &["rust"]), 0);
        let suite = first_suite_run(&whole);
        assert!(
            suite.ends_with(&words(&[IMAGE, "make", "test-rust-all"])),
            "{suite:?}"
        );
        let refused = Fake::new(passing);
        assert!(matches!(
            run(&words(&["rust", "--test", "a;b"]), &refused),
            Err(Error::Refused(Refused::TestName(_)))
        ));
        assert_eq!(refused.calls(), [] as [Vec<String>; 0]);
    }

    #[test]
    fn runs_the_gallery_in_a_container_removed_as_it_exits_and_copies_nothing_out() {
        let fake = Fake::new(passing);
        assert_eq!(ran(&fake, &["gallery"]), 0);
        let suite = first_suite_run(&fake);
        assert_eq!(suite.get(..2), Some(&words(&["run", "--rm"])[..]));
        assert!(
            suite.ends_with(&words(&[IMAGE, "make", "test-gallery-in-renderer"])),
            "{suite:?}"
        );
        assert_eq!(copies(&fake), [] as [Vec<String>; 0]);
        assert_eq!(fake.replaced(), [] as [PathBuf; 0]);
        assert_eq!(fake.told(), ["test-real: gallery passed"]);
    }

    #[test]
    fn prints_the_pins_in_order_and_looks_at_nothing_else_even_where_a_run_would_refuse() {
        let fake = Fake::new(passing)
            .workstation()
            .unknown_memory()
            .var(CPUS_VAR, "0.05");
        let printed = run(&words(&["--pins"]), &fake);
        assert!(matches!(printed, Ok(0)), "{printed:?}");
        assert_eq!(
            fake.told(),
            PINS.map(|(name, value)| format!("{name}={value}"))
        );
        assert_eq!(fake.calls(), [] as [Vec<String>; 0]);
        assert_eq!(fake.removed(), [] as [PathBuf; 0]);
        assert_eq!(fake.said(), [] as [String; 0]);
        let refused = Fake::new(passing);
        assert!(matches!(
            run(&words(&["--pins", "api"]), &refused),
            Err(Error::Refused(Refused::PinsAlone))
        ));
        assert_eq!(refused.told(), [] as [String; 0]);
        assert_eq!(refused.calls(), [] as [Vec<String>; 0]);
    }
}
