//! A run: sweep what dead runs left, build the image, find where containers go, run each suite in
//! a container of its own, and remove what it made on every exit it can observe.

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::time::Duration;

use bazhen_rails::SLICE;

use crate::args::{BASE_REF, Request, Suite, parse_args, shell_word, suite_command};
use crate::budget::{CPUS_VAR, MEMORY_VAR, cpu_budget, memory_budget};
use crate::context;
use crate::slice::{Placement, Probe, slice_parent};
use crate::sweep::{
    HOST_LABEL, LABEL, OWNER_LABEL, REPOSITORY, gone, remove_leftovers, run_prefix,
};
use crate::{Call, DockerResult, Host, Refused, Stop};

/// How long a sweep or cleanup command may take: a wedged daemon must not hold the run.
pub const QUIET_TIMEOUT: Duration = Duration::from_secs(30);

/// Why a run ended without running its suites to their verdict.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Refused(#[from] Refused),
    #[error(transparent)]
    Context(#[from] context::Error),
}

/// What a run's signals have done so far, and the commands it is waiting on.
struct Runner<'h> {
    host: &'h dyn Host,
    /// The first signal, which stops the command in flight and starts no other step.
    interrupted: Cell<Option<i32>>,
    /// A second signal: the cleanup is given up.
    abandoned: Cell<bool>,
    /// Commands given up on that are still stopping, polled so their grace runs out.
    draining: RefCell<Vec<Box<dyn Call>>>,
}

impl Runner<'_> {
    /// Takes in the signals that have arrived. The first is passed on to `call` as a SIGINT,
    /// whatever arrived: in a suite's container the init passes it to the whole group of the
    /// suite's command, make and capped, and a shell between them where falsify has one. make
    /// leaves a SIGINT to its group, and capped passes it on to the suite's own group, so each
    /// process of the suite gets it once. make passes a SIGTERM on to its children as well, so a
    /// SIGTERM would reach capped twice, a second signal, which vitest and nextest take as one to
    /// abandon their cleanup. Any later one abandons the cleanup and kills `call`.
    /// Polling a command given up on runs its grace out; one that has ended is let go.
    fn observe(&self, call: Option<&mut Box<dyn Call>>) {
        self.draining
            .borrow_mut()
            .retain_mut(|draining| draining.poll().is_none());
        let mut call = call;
        for signal in self.host.signals() {
            if self.interrupted.get().is_none() {
                self.interrupted.set(Some(signal));
                if let Some(call) = call.as_deref_mut() {
                    call.stop(Stop::Int);
                }
            } else if !self.abandoned.get() {
                self.abandoned.set(true);
                if let Some(call) = call.as_deref_mut() {
                    call.stop(Stop::Kill);
                }
                for draining in self.draining.borrow_mut().iter_mut() {
                    draining.stop(Stop::Kill);
                }
            }
        }
    }

    /// Waits for `call` to end, for `limit` at most, until a second signal abandons it.
    fn wait(&self, mut call: Box<dyn Call>, limit: Option<Duration>) -> DockerResult {
        let deadline = limit.map(|limit| self.host.now() + limit);
        loop {
            self.observe(Some(&mut call));
            if self.abandoned.get() {
                return DockerResult::failed("abandoned");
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
    fn step(&self, args: &[String]) -> bool {
        self.observe(None);
        if self.interrupted.get().is_some() {
            return false;
        }
        self.wait(self.host.docker(args, false), None).code == Some(0)
    }

    /// A quiet command, bounded by [`QUIET_TIMEOUT`], unless the cleanup was abandoned.
    fn quiet(&self, args: &[String]) -> DockerResult {
        self.observe(None);
        if self.abandoned.get() {
            return DockerResult::failed("abandoned");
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
fn labels(pid: u32, id: &str) -> Vec<String> {
    [
        format!("{LABEL}=1"),
        format!("{OWNER_LABEL}={pid}"),
        format!("{HOST_LABEL}={id}"),
    ]
    .into_iter()
    .flat_map(|label| ["--label".to_owned(), label])
    .collect()
}

fn owned(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| (*word).to_owned()).collect()
}

/// The image's build.
fn build_command(
    image: &str,
    labels: &[String],
    build_args: &[(String, String)],
    dir: &str,
) -> Vec<String> {
    let mut build = owned(&["build", "--tag", image]);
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

/// The variable that has falsify hand a run to `scripts/falsify.ts`, passed on to the falsify
/// suite's container when the run has it, so `BZ_FALSIFY_VITEST_HALF=node make test-real
/// ARGS=falsify` judges as it says.
pub const FALSIFY_HALF_VAR: &str = "BZ_FALSIFY_VITEST_HALF";

/// What a suite's container may use, where it goes, and the falsify half it is given.
struct Limits {
    cpus: String,
    memory: String,
    placement: Placement,
    falsify_half: Option<String>,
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
    let mut run = owned(&[
        "run",
        "--rm",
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
    ]);
    if let Some(half) = limits
        .falsify_half
        .as_ref()
        .filter(|_| suite == Suite::Falsify)
    {
        run.extend(["--env".to_owned(), format!("{FALSIFY_HALF_VAR}={half}")]);
    }
    run.extend(labels.iter().cloned());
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
    run.extend(suite_command(suite, request.mutants.as_ref())?);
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
/// first signal stops the command in flight with a SIGINT, and the run cleans up; a second
/// abandons the cleanup, so a wedged docker can't hold the run, and the next run's sweep removes
/// what was left.
///
/// Two limits: a signal in the moment between the last look for one and the exit is lost, and
/// the run exits as it would have; and a panic, which the workspace's lints leave little room
/// for, aborts the run without its cleanup, as a SIGKILL does, leaving what it made to the next
/// run's sweep.
///
/// # Errors
///
/// What the command line or the budgets' variables refuse, before anything is done, and a build
/// context that couldn't be made, after the run has cleaned up.
pub fn run(args: &[String], host: &dyn Host) -> Result<i32, Error> {
    let request = parse_args(args)?;
    check_budgets(host)?;
    if request.dry_run {
        return dry_run(&request, host).map(|()| 0);
    }
    let runner = Runner {
        host,
        interrupted: Cell::new(None),
        abandoned: Cell::new(false),
        draining: RefCell::default(),
    };
    let mut made = Made::default();
    let outcome = suites(&request, &runner, &mut made);
    clean_up(&runner, &made);
    // A signal during the last of the cleanup, after its last command, still sets the exit code.
    runner.observe(None);
    let code = outcome?;
    Ok(runner.interrupted.get().map_or(code, exit_for))
}

/// What a run made, for its cleanup.
#[derive(Debug, Default)]
struct Made {
    dir: Option<String>,
    image: Option<String>,
    containers: Vec<String>,
}

fn suites(request: &Request, runner: &Runner<'_>, made: &mut Made) -> Result<i32, Error> {
    let host = runner.host;
    remove_leftovers(host, &mut |args| {
        if runner.interrupted.get().is_some() {
            DockerResult::failed("interrupted")
        } else {
            runner.quiet(args)
        }
    });
    runner.observe(None);
    if runner.interrupted.get().is_some() {
        return Ok(1);
    }
    let prepared = host.prepare(&request.base, &run_prefix(host.pid()))?;
    let dir = prepared.dir.to_string_lossy().into_owned();
    made.dir = Some(dir.clone());
    let name = Path::new(&dir)
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    let image = format!("{REPOSITORY}:{name}");
    made.image = Some(image.clone());
    let labels = labels(host.pid(), host.id());
    let mut build_args = prepared.build_args;
    build_args.push(("BASE_REF".to_owned(), BASE_REF.to_owned()));
    if !runner.step(&build_command(&image, &labels, &build_args, &dir)) {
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
        falsify_half: host.var(FALSIFY_HALF_VAR),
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

/// Removes what the run made, and says what it couldn't.
fn clean_up(runner: &Runner<'_>, made: &Made) {
    let mut left: Vec<String> = vec![];
    // `--rm` usually got there first; a container whose docker client died did not.
    if !made.containers.is_empty() {
        let mut rm = owned(&["rm", "--force"]);
        rm.extend(made.containers.iter().cloned());
        if !gone(&runner.quiet(&rm)) {
            left.extend(made.containers.iter().cloned());
        }
    }
    // By tag, unforced: another run's tag on the same image keeps it.
    if let Some(image) = &made.image
        && !gone(&runner.quiet(&owned(&["image", "rm", image])))
    {
        left.push(image.clone());
    }
    if let Some(dir) = &made.dir {
        runner.host.remove_dir(Path::new(dir));
    }
    if !left.is_empty() {
        runner.host.say(&format!(
            "test-real: left {}; the next run's sweep removes them",
            left.join(", ")
        ));
    }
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
    let image = format!("{REPOSITORY}:{DRY_RUN_NAME}");
    let labels = labels(0, host.id());
    let limits = Limits {
        cpus: cpu_budget(host.var(CPUS_VAR).as_deref(), host.cores())?,
        memory: memory_budget(host.var(MEMORY_VAR).as_deref(), host.total_memory(), true)?,
        placement: Placement::InSlice,
        falsify_half: host.var(FALSIFY_HALF_VAR),
    };
    let mut commands = vec![build_command(&image, &labels, &build_args, DRY_RUN_CONTEXT)];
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
    use crate::fake::{
        Answer, Fake, GIB, HOST, IMAGE, OWN_PID, PROBE_ID, PROBES, RUN, passing, result,
        user_slice, verb,
    };
    use crate::sweep::owner_of;

    const SIGHUP: i32 = 1;
    const SIGINT: i32 = 2;
    const SIGTERM: i32 = 15;
    /// tini's setting that passes a signal to the whole process group of the command it runs.
    const GROUP_SIGNAL: &str = "--env TINI_KILL_PROCESS_GROUP=1";
    /// What asks a suite's outermost capped to claim the container's PID namespace.
    const OWNS_NAMESPACE: &str = "--env BZ_CAPPED_OWNS_PID_NAMESPACE=1";
    const ALL_SUITES: [&str; 9] = [
        "api", "e2e", "falsify", "rust", "holder", "mutants", "soak", "--group", "signal",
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
            assert!(command.contains(&format!("{HOST_LABEL}={HOST}")));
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
            ["NODE_VERSION=26".to_owned(), format!("BASE_REF={BASE_REF}")]
        );
        assert_eq!(value_after(&suite, "--name"), Some(format!("{RUN}-api")));
        assert_eq!(owner_of(RUN), Some(OWN_PID));
    }

    #[test]
    fn has_every_suites_init_pass_a_signal_to_the_suites_whole_group() {
        let fake = Fake::new(passing);
        assert_eq!(ran(&fake, &ALL_SUITES), 0);
        let seen: Vec<(Option<String>, bool, bool, bool)> = suite_runs(&fake)
            .iter()
            .map(|c| {
                let line = c.join(" ");
                (
                    value_after(c, "--name"),
                    c.contains(&"--init".to_owned()),
                    line.contains(GROUP_SIGNAL),
                    line.contains(OWNS_NAMESPACE),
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
    fn passes_the_falsify_half_it_was_given_to_the_falsify_suite_alone() {
        let half = |fake: &Fake| -> Vec<(Option<String>, bool)> {
            suite_runs(fake)
                .iter()
                .map(|c| {
                    (
                        value_after(c, "--name"),
                        c.join(" ").contains("--env BZ_FALSIFY_VITEST_HALF=node"),
                    )
                })
                .collect()
        };
        let given = Fake::new(passing).var(FALSIFY_HALF_VAR, "node");
        let unset = Fake::new(passing);
        assert_eq!(ran(&given, &["rust", "falsify"]), 0);
        assert_eq!(ran(&unset, &["falsify"]), 0);
        assert_eq!(
            (half(&given), half(&unset)),
            (
                vec![
                    (Some(format!("{RUN}-rust")), false),
                    (Some(format!("{RUN}-falsify")), true),
                ],
                vec![(Some(format!("{RUN}-falsify")), false)],
            )
        );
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
            .signal_when("rm --force", SIGINT);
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
                if verb(args) == "ps --all" {
                    sweep.clone()
                } else if args.first().is_some_and(|w| w == "rm") {
                    Answer::Wedged
                } else {
                    holder_hangs(args)
                }
            };
            let fake = Fake::new(answer)
                .signal_when("run --rm", SIGTERM)
                .signal_when("rm --force", SIGINT);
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
            said(&fake).contains(&format!("left {IMAGE};")),
            "{}",
            said(&fake)
        );
    }

    #[test]
    fn goes_on_cleaning_up_after_a_step_fails_and_reports_only_a_real_failure() {
        let conflict = Fake::new(when(
            "rm",
            result(1, "", "Error response from daemon: conflict"),
        ));
        assert_eq!(ran(&conflict, &["api"]), 0);
        let verbs: Vec<String> = cleanup(&conflict).iter().map(|c| verb(c)).collect();
        assert_eq!(verbs, ["rm --force", "image rm"]);
        assert_eq!(conflict.removed(), [PathBuf::from(format!("/tmp/{RUN}"))]);
        assert!(said(&conflict).contains(&format!("left {}, {RUN}-api;", PROBES.join(", "))));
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
                 {HOST_LABEL}={HOST} --build-arg NODE_VERSION=26 --build-arg BASE_REF={BASE_REF} \
                 -f '{DRY_RUN_CONTEXT}/tests/real/Dockerfile' '{DRY_RUN_CONTEXT}'"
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
}
