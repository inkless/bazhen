//! A `Host` that reaches no process: what it starts, probes and finds is what a test sets.

use std::ffi::OsString;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use bazhen_holder_proto::Request;
use bazhen_host_guard::holder::{HolderProcess, StartError, StartHolderOptions};
use bazhen_host_guard::scope::{CapsRefused, Containment, TerminalCaps};
use bazhen_pid::listener::Listener;

use crate::host::{Boxed, Host, Leader, Named, Started, Unnamed, kernel_listener};

/// The pid and start of every holder it starts, as `fake_hello` names them, and its mark.
pub(crate) const PID: i32 = 4242;
pub(crate) const START: u64 = 1_700_000_000;
pub(crate) const MARK: u64 = 170_000_000_042;

#[derive(Debug)]
pub(crate) struct FakeHost {
    pub(crate) started: Mutex<Vec<StartHolderOptions>>,
    pub(crate) probes: AtomicUsize,
    pub(crate) containment: Option<Result<Containment, CapsRefused>>,
    /// Whether the holder still runs, or None for a process the host cannot read.
    pub(crate) running: Option<bool>,
    pub(crate) rebinds: bool,
    pub(crate) rebound: Mutex<Vec<HolderProcess>>,
    /// Whether a kill is taken as sent.
    pub(crate) kills: bool,
    pub(crate) killed: Mutex<Vec<HolderProcess>>,
    pub(crate) leader: Option<Leader>,
    /// What a mark is read as, of any holder.
    pub(crate) mark: Option<u64>,
    /// The requests every fake holder of the test was asked, shared with them.
    pub(crate) asked: Arc<Mutex<Vec<Request>>>,
    /// How many requests had been asked as each mark was read.
    pub(crate) asked_at_mark: Mutex<Vec<usize>>,
    /// What naming a socket's listener comes to, or `None` to ask this machine's kernel of the test's
    /// own sockets.
    pub(crate) listener: Option<Result<Listener, Unnamed>>,
    /// The doubt `listener` comes with, where it is set.
    pub(crate) doubt: Option<String>,
    /// How many times a socket's listener was asked for.
    pub(crate) listeners_asked: AtomicUsize,
}

impl Default for FakeHost {
    fn default() -> Self {
        Self {
            started: Mutex::default(),
            probes: AtomicUsize::default(),
            containment: None,
            running: Some(false),
            rebinds: false,
            rebound: Mutex::default(),
            kills: true,
            killed: Mutex::default(),
            leader: None,
            mark: Some(MARK),
            asked: Arc::default(),
            asked_at_mark: Mutex::default(),
            listener: None,
            doubt: None,
            listeners_asked: AtomicUsize::default(),
        }
    }
}

impl Host for FakeHost {
    fn start(&self, options: StartHolderOptions) -> Boxed<Result<Started, StartError>> {
        self.started.lock().unwrap().push(options);
        let holder = HolderProcess {
            pid: rustix::process::Pid::from_raw(PID).unwrap(),
            start: START,
            mark: Some(MARK),
        };
        Box::pin(std::future::ready(Ok(Started {
            holder,
            handle: None,
        })))
    }

    fn probe(&self, _: TerminalCaps) -> Boxed<Result<Containment, CapsRefused>> {
        self.probes.fetch_add(1, Ordering::Relaxed);
        Box::pin(std::future::ready(self.containment.clone().unwrap()))
    }

    fn rebind(&self, holder: HolderProcess) -> Boxed<Result<bool, bazhen_host_guard::Error>> {
        self.rebound.lock().unwrap().push(holder);
        Box::pin(std::future::ready(Ok(self.rebinds)))
    }

    fn kill(&self, holder: HolderProcess) -> Result<bool, bazhen_host_guard::Error> {
        self.killed.lock().unwrap().push(holder);
        Ok(self.kills)
    }

    fn running(&self, _: HolderProcess) -> Option<bool> {
        self.running
    }

    fn leader(&self, _: rustix::process::Pid) -> Option<Leader> {
        self.leader.clone()
    }

    fn in_scope(&self, _: rustix::process::Pid) -> Option<bool> {
        Some(true)
    }

    fn mark(&self, _: HolderProcess) -> Option<u64> {
        let asked = self.asked.lock().unwrap().len();
        self.asked_at_mark.lock().unwrap().push(asked);
        self.mark
    }

    fn listener(
        &self,
        socket: &Path,
        candidates: &[rustix::process::Pid],
    ) -> Result<Named, Unnamed> {
        self.listeners_asked.fetch_add(1, Ordering::Relaxed);
        match &self.listener {
            Some(listener) => listener.clone().map(|listener| Named {
                listener,
                doubt: self.doubt.clone(),
            }),
            None => kernel_listener(socket, candidates),
        }
    }

    fn process(&self, _: rustix::process::Pid) -> Option<(u64, Vec<OsString>)> {
        Some((
            START,
            vec!["/opt/bz/holder/0123456789abcdef/bazhen-holder".into()],
        ))
    }
}
