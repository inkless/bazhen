//! A host in memory, for the tests of a run, its sweep and its probe.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use bazhen_rails::SLICE;

use crate::{Call, DockerResult, Host, Prepared, Stop, context};

pub(crate) const OWN_PID: u32 = 4242;
pub(crate) const HOST: &str = "this-host";
/// The pid namespace the fake runs in.
pub(crate) const SPACE: &str = "0123abcd:4026531836";
pub(crate) const UID: u32 = 1000;
pub(crate) const RUN: &str = "bz-real-4242-AbC123";
pub(crate) const IMAGE: &str = "bazhen-test-real:bz-real-4242-AbC123";
pub(crate) const PROBES: [&str; 2] = [
    "bz-real-4242-AbC123-slice-probe-0",
    "bz-real-4242-AbC123-slice-probe-1",
];
/// The probe's container id, as `docker inspect` prints it and its cgroup names it.
pub(crate) const PROBE_ID: &str =
    "8308b241d5e554f9f53cb7d564ac0d4005e37119f15c6cb6bbd630ea6d859ded";
pub(crate) const GIB: u64 = 1024 * 1024 * 1024;
/// The top of the worktree the fake runs in.
pub(crate) const TOP: &str = "/work/bazhen";
/// The build arguments the fake's worktree pins.
pub(crate) const PINS: [(&str, &str); 2] = [
    ("NODE_IMAGE", "node:26-trixie@sha256:0123"),
    ("PNPM_VERSION", "12"),
];
/// How far the fake's clock moves each time a run waits.
const TICK: Duration = Duration::from_millis(100);
pub(crate) const FAKE_START: Duration = Duration::from_secs(1000);
/// Longer than any wait a run bounds, so a wait it doesn't bound fails rather than hangs.
const PATIENCE: Duration = Duration::from_secs(3600);

/// The user's own slice, where a probe lands under rootless Podman.
pub(crate) fn user_slice() -> String {
    format!("/user.slice/user-{UID}.slice/user@{UID}.service/bazhen.slice/{SLICE}")
}

/// The container storage the fake's `info` names: its graph root, and its driver.
pub(crate) const STORE: &str = "/home/u/.local/share/containers/storage";
pub(crate) const DRIVER: &str = "overlay";

/// A working container's id, its 64 hex digits all `digit`.
pub(crate) fn working_id(digit: char) -> String {
    digit.to_string().repeat(64)
}

/// Where a working container's `buildah.json` is in the fake's storage.
pub(crate) fn buildah_json(id: &str) -> String {
    format!("{STORE}/{DRIVER}-containers/{id}/userdata/buildah.json")
}

/// A `buildah.json` whose build arguments are `args`, as JSON.
pub(crate) fn with_args(args: &str) -> Vec<u8> {
    format!(r#"{{"type":"buildah 0.0.1","container-name":"node-working-container","Args":{args}}}"#)
        .into_bytes()
}

/// A docker whose `ps --external` lists `listed`, each an id and its state, whose `info` names
/// the fake's storage, and which answers anything else as `otherwise` does.
pub(crate) fn with_storage(
    listed: Vec<(String, &'static str)>,
    otherwise: impl Fn(&[String]) -> Answer,
) -> impl Fn(&[String]) -> Answer {
    move |args: &[String]| {
        if args.iter().any(|arg| arg == "--external") {
            let out: String = listed
                .iter()
                .flat_map(|(id, state)| [id.as_str(), "\t", state, "\n"])
                .collect();
            result(0, &out, "")
        } else if args.first().is_some_and(|word| word == "info") {
            result(0, &format!("{STORE}\t{DRIVER}\n"), "")
        } else {
            otherwise(args)
        }
    }
}

/// What the fake answers one docker command with. A pending call ends when it is stopped, as
/// docker does when a signal reaches it; a wedged one never ends, as on a stuck daemon.
#[derive(Debug, Clone)]
pub(crate) enum Answer {
    Done(DockerResult),
    Pending,
    Wedged,
}

pub(crate) fn result(code: i32, out: &str, err: &str) -> Answer {
    Answer::Done(DockerResult {
        code: Some(code),
        out: out.to_owned(),
        err: err.to_owned(),
    })
}

pub(crate) fn passing(_: &[String]) -> Answer {
    result(0, "", "")
}

/// A command's first two words, which tell its kind.
pub(crate) fn verb(args: &[String]) -> String {
    args.iter().take(2).cloned().collect::<Vec<_>>().join(" ")
}

type Answers = Box<dyn Fn(&[String]) -> Answer>;

pub(crate) struct Fake {
    answer: Answers,
    calls: RefCell<Vec<Vec<String>>>,
    stopped: Rc<RefCell<Vec<Stop>>>,
    removed: RefCell<Vec<PathBuf>>,
    /// Each staged dir that took the place of the gallery's baselines or a folder of its report.
    replaced: RefCell<Vec<PathBuf>>,
    said: RefCell<Vec<String>>,
    told: RefCell<Vec<String>>,
    alive: Vec<u32>,
    dirs: Vec<PathBuf>,
    disposable: bool,
    cgroup: Option<String>,
    slice_cap: Option<u64>,
    probe_runs: Cell<bool>,
    unpreparable: bool,
    vars: BTreeMap<String, String>,
    /// A signal to arrive once a command of the kind named is left waiting, in order, and how
    /// long after.
    signal_on: RefCell<Vec<(String, i32, Duration)>>,
    /// Each signal sent, and when on the clock it arrives.
    arriving: RefCell<Vec<(Duration, i32)>>,
    clock: Cell<Duration>,
    total_memory: Option<u64>,
    files: BTreeMap<PathBuf, Vec<u8>>,
    pid_space: Result<String, String>,
}

impl std::fmt::Debug for Fake {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Fake")
            .field("calls", &self.calls)
            .finish_non_exhaustive()
    }
}

impl Fake {
    /// A host whose docker answers each command with `answer`. It is disposable unless told
    /// otherwise, as a CI runner is, so a test of something other than where containers land
    /// needs no slice. Its probe's cgroup reads only while the probe runs, as `/proc` does.
    pub(crate) fn new(answer: impl Fn(&[String]) -> Answer + 'static) -> Self {
        Self {
            answer: Box::new(answer),
            calls: RefCell::default(),
            stopped: Rc::default(),
            removed: RefCell::default(),
            replaced: RefCell::default(),
            said: RefCell::default(),
            told: RefCell::default(),
            alive: vec![],
            dirs: vec![],
            disposable: true,
            cgroup: None,
            slice_cap: None,
            probe_runs: Cell::new(false),
            unpreparable: false,
            vars: BTreeMap::new(),
            signal_on: RefCell::default(),
            arriving: RefCell::default(),
            clock: Cell::new(FAKE_START),
            total_memory: Some(64 * GIB),
            files: BTreeMap::new(),
            pid_space: Ok(SPACE.to_owned()),
        }
    }

    pub(crate) fn alive(mut self, pids: &[u32]) -> Self {
        self.alive = pids.to_vec();
        self
    }

    pub(crate) fn dirs(mut self, dirs: &[String]) -> Self {
        self.dirs = dirs.iter().map(PathBuf::from).collect();
        self
    }

    /// A machine whose memory can't be read.
    pub(crate) fn unknown_memory(mut self) -> Self {
        self.total_memory = None;
        self
    }

    pub(crate) fn workstation(mut self) -> Self {
        self.disposable = false;
        self
    }

    /// Where the probe lands, and the slice's cap.
    pub(crate) fn lands(mut self, cgroup: &str, slice_cap: Option<u64>) -> Self {
        self.cgroup = Some(cgroup.to_owned());
        self.slice_cap = slice_cap;
        self
    }

    /// A file the host has, for its `read`.
    pub(crate) fn file(mut self, path: &str, bytes: &[u8]) -> Self {
        self.files.insert(PathBuf::from(path), bytes.to_vec());
        self
    }

    /// A host whose pid namespace can't be named, and why.
    pub(crate) fn unnamed_space(mut self, why: &str) -> Self {
        self.pid_space = Err(why.to_owned());
        self
    }

    /// A working container in storage whose build was tagged `tag`, or wasn't tagged.
    pub(crate) fn working(self, id: &str, tag: Option<&str>) -> Self {
        let args = tag.map_or_else(
            || r#"{"NODE_VERSION":"26"}"#.to_owned(),
            |tag| {
                format!(
                    r#"{{"NODE_VERSION":"26","{}":"{tag}"}}"#,
                    crate::working::RUN_ARG
                )
            },
        );
        self.file(&buildah_json(id), &with_args(&args))
    }

    pub(crate) fn unpreparable(mut self) -> Self {
        self.unpreparable = true;
        self
    }

    pub(crate) fn var(mut self, name: &str, value: &str) -> Self {
        self.vars.insert(name.to_owned(), value.to_owned());
        self
    }

    /// Sends `signal` once a command of the kind `verb` is left waiting, or, for `prepare` and
    /// `remove_dir`, once the run makes or removes a context.
    pub(crate) fn signal_when(self, verb: &str, signal: i32) -> Self {
        self.signal_after(verb, signal, Duration::ZERO)
    }

    /// [`Fake::signal_when`], the signal arriving `after` that.
    pub(crate) fn signal_after(self, verb: &str, signal: i32, after: Duration) -> Self {
        self.signal_on
            .borrow_mut()
            .push((verb.to_owned(), signal, after));
        self
    }

    pub(crate) fn calls(&self) -> Vec<Vec<String>> {
        self.calls.borrow().clone()
    }

    pub(crate) fn stopped(&self) -> Vec<Stop> {
        self.stopped.borrow().clone()
    }

    pub(crate) fn removed(&self) -> Vec<PathBuf> {
        self.removed.borrow().clone()
    }

    pub(crate) fn replaced(&self) -> Vec<PathBuf> {
        self.replaced.borrow().clone()
    }

    pub(crate) fn said(&self) -> Vec<String> {
        self.said.borrow().clone()
    }

    pub(crate) fn told(&self) -> Vec<String> {
        self.told.borrow().clone()
    }

    /// One quiet command run to its end, as the sweep's tests need nothing more.
    pub(crate) fn quiet(&self, args: &[String]) -> DockerResult {
        let mut call = self.docker(args, true);
        loop {
            if let Some(result) = call.poll() {
                return result;
            }
            self.tick();
        }
    }
}

struct FakeCall {
    answer: Answer,
    stopped: Rc<RefCell<Vec<Stop>>>,
    ended: bool,
}

impl Call for FakeCall {
    fn poll(&mut self) -> Option<DockerResult> {
        match &self.answer {
            Answer::Done(result) => Some(result.clone()),
            Answer::Pending if self.ended => Some(DockerResult {
                code: Some(130),
                out: String::new(),
                err: String::new(),
            }),
            Answer::Pending | Answer::Wedged => None,
        }
    }

    /// Records a stop of a command still waiting; one that ended has nothing left to signal.
    fn stop(&mut self, stop: Stop) {
        if !matches!(self.answer, Answer::Done(_)) {
            self.stopped.borrow_mut().push(stop);
            self.ended = true;
        }
    }
}

impl Fake {
    /// Sends the first signal waiting on `kind`.
    fn arrive(&self, kind: &str) {
        let now = self.clock.get();
        let mut arriving = self.arriving.borrow_mut();
        self.signal_on.borrow_mut().retain(|(on, signal, after)| {
            let fires = on == kind;
            if fires {
                arriving.push((now + *after, *signal));
            }
            !fires
        });
    }
}

impl Host for Fake {
    fn pid(&self) -> u32 {
        OWN_PID
    }

    fn id(&self) -> &str {
        HOST
    }

    fn pid_space(&self) -> Result<&str, &str> {
        self.pid_space.as_deref().map_err(String::as_str)
    }

    fn uid(&self) -> u32 {
        UID
    }

    fn disposable(&self) -> bool {
        self.disposable
    }

    fn total_memory(&self) -> Option<u64> {
        self.total_memory
    }

    fn cores(&self) -> usize {
        16
    }

    fn var(&self, name: &str) -> Option<String> {
        self.vars.get(name).cloned()
    }

    fn is_alive(&self, pid: u32) -> bool {
        self.alive.contains(&pid)
    }

    fn cgroup_of(&self, _pid: u32) -> Option<String> {
        self.cgroup.clone().filter(|_| self.probe_runs.get())
    }

    fn memory_max(&self, cgroup: &str) -> Option<u64> {
        self.slice_cap
            .filter(|_| cgroup.ends_with(&format!("/{SLICE}")))
    }

    fn run_dirs(&self) -> Vec<PathBuf> {
        self.dirs.clone()
    }

    fn remove_dir(&self, dir: &Path) {
        self.arrive("remove_dir");
        self.removed.borrow_mut().push(dir.to_path_buf());
    }

    fn read(&self, path: &Path) -> std::io::Result<Vec<u8>> {
        self.files
            .get(path)
            .cloned()
            .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound))
    }

    fn prepare(&self, _base: &str, _prefix: &str) -> Result<Prepared, context::Error> {
        self.arrive("prepare");
        if self.unpreparable {
            return Err(context::Error::Pins("no such ref".to_owned()));
        }
        Ok(Prepared {
            dir: PathBuf::from(format!("/tmp/{RUN}")),
            build_args: self.pins()?,
        })
    }

    fn pins(&self) -> Result<Vec<(String, String)>, context::Error> {
        Ok(PINS
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect())
    }

    /// Hands `copy` the staging dir the run's pid names beside `at`, and records it as replacing
    /// `at` when the copy passed.
    fn replace(&self, at: &str, copy: &mut dyn FnMut(&Path) -> bool) -> std::io::Result<bool> {
        let staging = PathBuf::from(format!("{TOP}/{at}.staged-{OWN_PID}"));
        let copied = copy(&staging);
        if copied {
            self.replaced.borrow_mut().push(staging);
        }
        Ok(copied)
    }

    fn docker(&self, args: &[String], _quiet: bool) -> Box<dyn Call> {
        self.calls.borrow_mut().push(args.to_vec());
        let kind = verb(args);
        if kind == "run --detach" {
            self.probe_runs.set(true);
        }
        if args.first().is_some_and(|word| word == "stop") {
            self.probe_runs.set(false);
        }
        let answer = (self.answer)(args);
        if !matches!(answer, Answer::Done(_)) {
            self.arrive(&kind);
        }
        Box::new(FakeCall {
            answer,
            stopped: Rc::clone(&self.stopped),
            ended: false,
        })
    }

    fn signals(&self) -> Vec<i32> {
        let now = self.clock.get();
        let mut arriving = self.arriving.borrow_mut();
        let (arrived, later): (Vec<_>, Vec<_>) = arriving.drain(..).partition(|(at, _)| *at <= now);
        *arriving = later;
        arrived
            .into_iter()
            .map(|(_, signal)| signal)
            .collect::<Vec<_>>()
    }

    /// Moves the clock on, and fails a test whose run waits as long as no run should.
    fn tick(&self) {
        self.clock.set(self.clock.get() + TICK);
        assert!(
            self.clock.get() < FAKE_START + PATIENCE,
            "the run waited {PATIENCE:?} on {:?}",
            self.calls.borrow().last()
        );
    }

    fn now(&self) -> Duration {
        self.clock.get()
    }

    fn say(&self, line: &str) {
        self.said.borrow_mut().push(line.to_owned());
    }

    fn tell(&self, line: &str) {
        self.told.borrow_mut().push(line.to_owned());
    }
}
