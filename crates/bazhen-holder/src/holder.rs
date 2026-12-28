//! The holder's loop: one `poll` over the `SIGCHLD` wake-ups and the PTY master. It reads the
//! child's output into an `Output`, sees the child's exit, and publishes it once the output that
//! came before the exit has been read.

use std::io;
use std::os::fd::BorrowedFd;
use std::time::{Duration, Instant};

use bazhen_cgroup::ChildCgroup;
use bazhen_holder_proto::body::{self, ExitStatus, Generation};
use rustix::event::PollFlags;
use rustix::process::Pid;

use crate::child::{ChildProcess, Reaper, SignalRefused};
use crate::input::{InputFull, InputQueue};
use crate::paste::{self, PasteRefused, Readings};
use crate::pty::{Pty, WindowSize};
use crate::read_buffer::ReadBuffer;
use crate::session::{self, Listed, Listing};

/// How long, after the child's exit is seen, the holder waits for the end of the output (EIO or 0)
/// before it publishes the exit without it, as it must while another process holds the terminal
/// open. Output still to read holds the exit back past it, up to `EXIT_DRAIN_MOST`: the child's
/// output is read before its exit however slowly the holder reads.
pub const EXIT_DRAIN: Duration = Duration::from_millis(100);

/// The most a drain reads before it publishes the exit, though the master has more to read. The
/// child's own output still unread at its exit is no more than its PTY buffers (12 KiB on Linux: 8
/// KiB queued and 4 KiB in the line discipline) and comes first, so past this much the rest is
/// another process's, which holds the terminal and writes on: the exit doesn't wait for that to
/// stop.
pub const EXIT_DRAIN_MOST: usize = 1 << 20;

/// What a read of the master is cut into, and the most read in one turn: enough that a flood
/// moves, little enough that one flooding child can't hold the loop, and a quarter of the ring,
/// so a turn's reading can't lap a subscriber that the turn before left caught up.
const READ_CHUNK: usize = 64 << 10;
const MAX_READ_PER_TURN: usize = 256 << 10;
/// How long into a turn the master is read before the turn moves on, a chunk at most past it.
/// Every chunk goes through the terminal's engine, so a turn's byte budget costs as long as the
/// engine takes over it: one turn of a flood, for a debug build on a busy host, can take seconds,
/// and a client waits two or three turns for its `hello`. Bounded by time too, a turn of a flood
/// costs about a chunk however slow the engine or short the CPU, and a flood moves as fast as
/// before, since the rest of a turn costs next to nothing.
const READ_FOR: Duration = Duration::from_millis(5);

/// Where the child's output goes, in order.
pub trait Output {
    fn write(&mut self, bytes: &[u8]);

    /// What the terminal answers the output written so far, to go to the child.
    fn take_replies(&mut self) -> Vec<u8> {
        Vec::new()
    }
}

/// An `Output` that keeps nothing.
#[derive(Debug, Default)]
pub struct Discard;

impl Output for Discard {
    fn write(&mut self, _bytes: &[u8]) {}
}

/// A child's end, as `holder/1` reports it: which generation, and how.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exit {
    pub generation: Generation,
    pub status: ExitStatus,
}

/// One terminal: its PTY, its child and where the child's output goes.
///
/// The `Pty` must outlive any unwind that drops the rest: closing the master hangs the terminal
/// up, and the kernel then sends `SIGHUP` to the child, its session's leader. An unwind boundary
/// inside the loop, such as the engine's, keeps the `Holder`, and so the master, outside it.
///
/// Once the master reads EIO or 0 it leaves the poll set for good: a process that opens the
/// terminal again afterwards isn't read, and blocks once the PTY's buffer fills.
#[derive(Debug)]
pub struct Holder<O: Output> {
    pty: Pty,
    reaper: Reaper,
    cgroup: ChildCgroup,
    child: ChildProcess,
    /// Children of earlier generations whose sessions are being ended (`respawn`).
    retiring: Vec<ChildProcess>,
    generation: Generation,
    output: O,
    chunk: ReadBuffer,
    master_open: bool,
    draining_until: Option<Instant>,
    /// Whether the last read of the master found nothing to read.
    master_quiet: bool,
    /// What the drain has read since the child's exit was seen.
    drained: usize,
    exit: Option<Exit>,
    input: InputQueue,
    /// What lists the processes, once in a step for all its sessions' passes.
    list: fn() -> io::Result<Vec<Listed>>,
}

/// Why `input` was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputRefused {
    /// The child's exit is published: nothing more reaches the terminal.
    Exited,
    Full(InputFull),
}

impl<O: Output> Holder<O> {
    /// Takes over a child just spawned, and sees its exit at once if it has already exited.
    pub fn new(
        pty: Pty,
        reaper: Reaper,
        child: ChildProcess,
        generation: Generation,
        output: O,
    ) -> Self {
        let mut holder = Self {
            pty,
            reaper,
            cgroup: ChildCgroup::none(),
            child,
            retiring: Vec::new(),
            generation,
            output,
            chunk: ReadBuffer::new(READ_CHUNK),
            master_open: true,
            draining_until: None,
            master_quiet: false,
            drained: 0,
            exit: None,
            input: InputQueue::default(),
            list: session::list,
        };
        holder.step(Instant::now());
        holder
    }

    /// The child's exit, once it has been seen and its output drained.
    pub fn exit(&self) -> Option<&Exit> {
        self.exit.as_ref()
    }

    pub const fn output(&self) -> &O {
        &self.output
    }

    pub const fn output_mut(&mut self) -> &mut O {
        &mut self.output
    }

    pub const fn generation(&self) -> Generation {
        self.generation
    }

    pub const fn child_pid(&self) -> Pid {
        self.child.pid()
    }

    /// What tells the holder its children exit, which a child must be spawned after.
    pub const fn reaper(&self) -> &Reaper {
        &self.reaper
    }

    /// Where a child is spawned to run, which a contained holder's first child already runs in.
    #[must_use]
    pub fn in_cgroup(mut self, cgroup: ChildCgroup) -> Self {
        self.cgroup = cgroup;
        self
    }

    pub const fn cgroup(&self) -> &ChildCgroup {
        &self.cgroup
    }

    /// Replaces the child, whose exit is published, with `child` of `generation`, on `pty`. The old
    /// PTY is closed, so nothing left of the old session writes into the new generation's output
    /// or reads its input, and no terminal mode the old program set reaches the new one. What is
    /// left of the old child's session is ended as a close ends it, alongside the new child.
    pub fn respawn(&mut self, pty: Pty, child: ChildProcess, generation: Generation) {
        let now = Instant::now();
        self.pty = pty;
        let old = std::mem::replace(&mut self.child, child);
        self.generation = generation;
        self.master_open = true;
        self.draining_until = None;
        self.master_quiet = false;
        self.drained = 0;
        self.exit = None;
        self.input.clear();
        self.step(now);
        self.retire_later(old, now);
    }

    /// Ends `child`, which no terminal will hold, and its session, as a respawn ends the old
    /// generation's: for a child just spawned that the respawn couldn't go ahead with.
    pub fn retire(&mut self, child: ChildProcess) {
        self.retire_later(child, Instant::now());
    }

    /// Starts ending `child`'s session at the next turn, whose deadline is now: its passes list
    /// every process, so they wait for the loop rather than hold up the respawn that retired it.
    fn retire_later(&mut self, mut child: ChildProcess, now: Instant) {
        child.close(now);
        self.retiring.push(child);
    }

    /// Readable once the child may have exited.
    pub fn wakeups(&self) -> BorrowedFd<'_> {
        self.reaper.fd()
    }

    /// Whether the child's exit has been seen, published or not.
    pub fn child_exited(&self) -> bool {
        self.child.exit().is_some()
    }

    /// Whether every session the holder started has been ended, or given up on: what a close
    /// waits for.
    pub fn ended(&self) -> bool {
        self.child.ended() && self.retiring.is_empty()
    }

    /// The master, while it may still have output to read.
    pub fn master(&self) -> Option<BorrowedFd<'_>> {
        self.master_open.then(|| self.pty.master())
    }

    /// What `poll` should wait for on the master: output, and room for input while any waits.
    pub fn master_interest(&self) -> PollFlags {
        if self.input.is_empty() {
            PollFlags::IN
        } else {
            PollFlags::IN | PollFlags::OUT
        }
    }

    /// Queues input for the child, whole or not at all.
    ///
    /// # Errors
    ///
    /// `Exited` once the child's exit is published or nothing holds the terminal open to read it,
    /// `Full` when the queue can't take it.
    pub fn offer_input(&mut self, bytes: &[u8]) -> Result<(), InputRefused> {
        if self.exit.is_some() || !self.master_open {
            return Err(InputRefused::Exited);
        }
        self.input.offer(bytes).map_err(InputRefused::Full)
    }

    /// Queues `text` as a paste of generation `generation`, only if the program would read it as
    /// text now (`paste::ready`), marked as `paste::typed` says from `brackets` and the program's
    /// bracketed-paste mode, `bracketed`. Nothing comes between the checks and the queueing, and a
    /// refusal queues none of it.
    ///
    /// # Errors
    ///
    /// The first of, in order: another generation, the child exited, not ready, the mode unknown
    /// for an unmarked paste.
    pub fn paste(
        &mut self,
        generation: Generation,
        text: &str,
        brackets: bool,
        bracketed: Option<bool>,
    ) -> Result<(), PasteRefused> {
        if generation != self.generation {
            return Err(PasteRefused::Stale);
        }
        if self.child_exited() || self.exit.is_some() || !self.master_open {
            return Err(PasteRefused::Exited);
        }
        let (name, device) = self.pty.slave();
        paste::ready(&Readings {
            queued: self.input.len(),
            line: paste::line_state(name, device).ok(),
            foreground: self.pty.foreground_group(),
            child: self.child.pid(),
        })
        .map_err(PasteRefused::NotReady)?;
        let bytes =
            paste::typed(text, brackets, bracketed).map_err(|_| PasteRefused::ModeUnknown)?;
        self.input.offer(&bytes).map_err(|_| PasteRefused::Full)
    }

    /// Writes queued input to the master as far as it takes it. A master that refuses it for good
    /// has no reader left, so the input is dropped.
    pub fn flush_input(&mut self) {
        if self.input.is_empty() || !self.master_open {
            return;
        }
        if let Err(error) = self.input.write_to(self.pty.master()) {
            tracing::warn!(%error, queued = self.input.len(), "input can't reach the child; dropped");
            self.input.clear();
        }
    }

    /// Sets the terminal's size, which sends `SIGWINCH` to its foreground group.
    ///
    /// # Errors
    ///
    /// When the system refuses the size.
    pub fn resize(&self, size: WindowSize) -> io::Result<()> {
        self.pty.set_size(size)
    }

    /// The terminal's foreground process group (`Pty::foreground_group`).
    pub fn foreground_group(&self) -> Option<Pid> {
        self.pty.foreground_group()
    }

    /// Sends `signal` to the child's process group (`ChildProcess::signal`), if it is of
    /// `generation`, or whatever its generation when none is named.
    ///
    /// # Errors
    ///
    /// `Stale` for another generation, then `Exited` once the child has exited, `Failed` when
    /// the system refuses.
    pub fn signal(
        &self,
        generation: Option<Generation>,
        signal: body::Signal,
    ) -> Result<(), SignalRefused> {
        if generation.is_some_and(|named| named != self.generation) {
            return Err(SignalRefused::Stale);
        }
        self.child.signal(signal)
    }

    /// Starts ending the child and its session (`ChildProcess::close`); the sessions of earlier
    /// generations are already being ended.
    pub fn close(&mut self, now: Instant) {
        self.child.close(now);
    }

    /// Does what a `poll` found to do: reads the master if it was ready, or while a drain must know
    /// whether any output is left, reaps, and publishes.
    pub fn after_poll(&mut self, master_ready: bool, now: Instant) {
        self.reaper.clear();
        if self.master_open && (master_ready || self.draining_until.is_some()) {
            self.read_master(now);
        }
        self.step(now);
    }

    /// When the process side next needs a turn with nothing ready: the end of an exit's drain, or
    /// the next pass of a session being ended.
    pub fn deadline(&self) -> Option<Instant> {
        [self.draining_until, self.child.close_deadline()]
            .into_iter()
            .chain(self.retiring.iter().map(ChildProcess::close_deadline))
            .flatten()
            .min()
    }

    /// Reads the master in the turn that began at `began`: a chunk at least, so a turn always
    /// moves the output on.
    fn read_master(&mut self, began: Instant) {
        let until = began.checked_add(READ_FOR).unwrap_or(began);
        let mut read = 0;
        while read < MAX_READ_PER_TURN {
            match rustix::io::read(self.pty.master(), &mut *self.chunk) {
                Ok(0) => {
                    self.master_closed();
                    return;
                }
                Ok(n) => {
                    read += n;
                    self.master_quiet = false;
                    if self.draining_until.is_some() {
                        self.drained = self.drained.saturating_add(n);
                    }
                    self.output.write(self.chunk.get(..n).unwrap_or_default());
                    self.reply();
                    if Instant::now() >= until {
                        return;
                    }
                }
                Err(rustix::io::Errno::INTR) => {}
                Err(rustix::io::Errno::AGAIN) => {
                    self.master_quiet = true;
                    return;
                }
                // EIO once nothing holds the slave open (Linux): the output is over, the
                // terminal isn't.
                Err(_) => {
                    self.master_closed();
                    return;
                }
            }
        }
    }

    /// Queues what the terminal answers the output just written, or says of a theme just set,
    /// whether or not anyone is connected: a program that asks waits for the answer. Once the
    /// child's exit is published, nothing more reaches the terminal, answers included.
    pub fn reply(&mut self) {
        let replies = self.output.take_replies();
        if !replies.is_empty() && self.exit.is_none() {
            self.input.offer_replies(&replies);
        }
    }

    /// The master's output is over: nothing holds the terminal open, so nothing will read input
    /// either, and what is queued is dropped.
    fn master_closed(&mut self) {
        self.master_open = false;
        if !self.input.is_empty() {
            tracing::warn!(
                queued = self.input.len(),
                "input no reader is left for; dropped"
            );
        }
        self.input.clear();
    }

    /// Sees the child's exit, starts its drain, publishes the exit once the drain is over, and
    /// moves on the sessions being ended.
    fn step(&mut self, now: Instant) {
        if self.exit.is_none()
            && self.draining_until.is_none()
            && let Some(status) = self.child.poll_exit().map(describe)
        {
            tracing::info!(status, "child exit seen");
            self.draining_until = Some(now + EXIT_DRAIN);
            self.drained = 0;
        }
        if let Some(until) = self.draining_until
            && self.drain_over(until, now)
            && let Some(status) = self.child.exit()
        {
            tracing::info!(status = %describe(status), "child exited");
            self.exit = Some(Exit {
                generation: self.generation,
                status: status.clone(),
            });
            self.draining_until = None;
            self.input.clear();
        }
        let mut listing = Listing::by(self.list);
        self.child.close_step(now, &mut listing);
        for old in &mut self.retiring {
            old.poll_exit();
            old.close_step(now, &mut listing);
        }
        self.retiring.retain(|old| !old.ended());
    }

    /// Whether the drain ending at `until` has read what the child wrote before it exited: the
    /// output has ended; the deadline has passed and the master has nothing to read; or the drain
    /// has read more than the PTY could have held when the child exited.
    fn drain_over(&self, until: Instant, now: Instant) -> bool {
        !self.master_open || (now >= until && self.master_quiet) || self.drained >= EXIT_DRAIN_MOST
    }
}

/// Whether a `poll` found anything ready. An interrupting signal is a turn with nothing ready,
/// never an error: `SIGCHLD` interrupts `poll` whenever a child exits.
pub(crate) fn readiness(polled: rustix::io::Result<usize>) -> io::Result<bool> {
    match polled {
        Ok(ready) => Ok(ready > 0),
        Err(rustix::io::Errno::INTR) => Ok(false),
        Err(e) => Err(e.into()),
    }
}

/// `exited 0`, `signalled SIGTERM` or `unknown`, for the log.
pub fn describe(status: &ExitStatus) -> String {
    match status {
        ExitStatus::Exited { code } => format!("exited {}", code.get()),
        ExitStatus::Signalled { signal } => format!("signalled {signal}"),
        ExitStatus::Unknown => "unknown".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use bazhen_holder_proto::body::{Argv, Env, NonEmpty, ProcessSpec};
    use rustix::event::{PollFd, Timespec, poll};

    use super::*;
    use crate::child::CLOSE_GRACE;
    use crate::pty::{self, WindowSize};

    const DEADLINE: Duration = Duration::from_secs(5);

    fn spec(argv: &[&str]) -> ProcessSpec {
        let mut env = BTreeMap::new();
        env.insert("PATH".to_owned(), std::env::var("PATH").unwrap());
        ProcessSpec {
            argv: Argv::new(argv.iter().map(|&a| a.to_owned()).collect()).unwrap(),
            cwd: NonEmpty::new("/").unwrap(),
            env: Env::new(env).unwrap(),
            generation: Generation::new(3).unwrap(),
            theme: None,
            palette: None,
        }
    }

    fn holder(argv: &[&str]) -> Holder<Discard> {
        holder_with(argv, Discard)
    }

    fn holder_with<O: Output>(argv: &[&str], output: O) -> Holder<O> {
        let process = spec(argv);
        let reaper = Reaper::new().unwrap();
        let (pty, slave) = Pty::open(WindowSize::clamped(80, 24)).unwrap();
        let child = pty::spawn(slave, &process, &reaper, &ChildCgroup::none()).unwrap();
        Holder::new(pty, reaper, child, process.generation, output)
    }

    /// Waits for the next thing to do, but no later than `until`, and does it, with nothing but
    /// the child to serve: the holder's own loop is `Server::run`.
    fn turn<O: Output>(holder: &mut Holder<O>, until: Instant) {
        let wake = holder.deadline().map_or(until, |at| at.min(until));
        let timeout = Timespec::try_from(wake.saturating_duration_since(Instant::now())).unwrap();
        let master_ready = {
            // A master nothing holds open any more reports `POLLHUP` whatever is asked, so it
            // leaves the set rather than wake every turn.
            let mut fds: Vec<PollFd<'_>> = [Some(holder.wakeups()), holder.master()]
                .into_iter()
                .flatten()
                .map(|fd| PollFd::from_borrowed_fd(fd, PollFlags::IN))
                .collect();
            readiness(poll(&mut fds, Some(&timeout))).unwrap()
                && fds.get(1).is_some_and(|fd| !fd.revents().is_empty())
        };
        holder.after_poll(master_ready, Instant::now());
    }

    /// Turns until the exit is published, and says whether that was before the drain's deadline:
    /// in the same step as the reap, or on a turn the deadline hadn't reached.
    fn published_before_the_drain_was_over(holder: &mut Holder<Discard>) -> bool {
        let give_up = Instant::now() + DEADLINE;
        let mut draining_until = holder.draining_until;
        while holder.exit().is_none() {
            assert!(Instant::now() < give_up, "the exit was never published");
            turn(holder, give_up);
            if holder.exit().is_none() {
                draining_until = holder.draining_until;
            }
        }
        draining_until.is_none_or(|until| Instant::now() < until)
    }

    #[test]
    fn the_exit_is_published_once_the_output_ends_without_waiting_out_the_drain() {
        let mut holder = holder(&["sh", "-c", "echo bye; exit 6"]);
        assert!(published_before_the_drain_was_over(&mut holder));
        let exit = holder.exit().unwrap();
        assert_eq!(exit.generation.get(), 3);
        assert_eq!(describe(&exit.status), "exited 6");
    }

    /// Linux only in effect: macOS revokes the terminal when its session leader exits, so the
    /// output always ends with the leader there, and only the case above can happen.
    #[test]
    fn the_exit_waits_out_the_drain_while_something_still_holds_the_terminal() {
        let mut holder = holder(&["sh", "-c", "read _; exit 0"]);
        let name = rustix::pty::ptsname(holder.pty.master(), Vec::new()).unwrap();
        let held = pty::open_terminal(&name).unwrap();
        rustix::io::write(holder.pty.master(), b"\n").unwrap();
        let early = published_before_the_drain_was_over(&mut holder);
        drop(held);
        if std::env::consts::OS == "linux" {
            assert!(
                !early,
                "the exit was published while the terminal was still held"
            );
        }
        assert_eq!(describe(&holder.exit().unwrap().status), "exited 0");
    }

    /// An `Output` that counts what it is written, and takes a turn's whole reading time over each
    /// write: a turn reads one chunk of the master and leaves the rest, however fast the host.
    #[cfg(target_os = "linux")]
    #[derive(Debug, Default)]
    struct Slow {
        bytes: usize,
    }

    #[cfg(target_os = "linux")]
    impl Output for Slow {
        fn write(&mut self, bytes: &[u8]) {
            self.bytes += bytes.len();
            std::thread::sleep(READ_FOR);
        }
    }

    /// A child that exits on a newline, seen to have exited, and its terminal's slave, which the
    /// test holds open, not blocking.
    #[cfg(target_os = "linux")]
    fn exited_with_its_terminal_held() -> (Holder<Slow>, std::fs::File) {
        let holder = holder_with(&["sh", "-c", "read _"], Slow::default());
        let name = rustix::pty::ptsname(holder.pty.master(), Vec::new()).unwrap();
        let held = pty::open_terminal(&name).unwrap();
        rustix::fs::fcntl_setfl(&held, rustix::fs::OFlags::NONBLOCK).unwrap();
        rustix::io::write(holder.pty.master(), b"\n").unwrap();
        let give_up = Instant::now() + DEADLINE;
        while rustix::process::waitid(
            rustix::process::WaitId::Pid(holder.child_pid()),
            rustix::process::WaitIdOptions::EXITED
                | rustix::process::WaitIdOptions::NOHANG
                | rustix::process::WaitIdOptions::NOWAIT,
        )
        .unwrap()
        .is_none()
        {
            assert!(Instant::now() < give_up, "the child never exited");
            std::thread::sleep(Duration::from_millis(10));
        }
        (holder, held)
    }

    /// Writes zeros to `held` until the terminal has no room or `most` are written: how many.
    #[cfg(target_os = "linux")]
    fn fill(held: &std::fs::File, most: usize) -> usize {
        let chunk = [0; 4096];
        let mut written = 0;
        while written < most {
            match rustix::io::write(held, chunk.get(..most - written).unwrap_or(&chunk)) {
                Ok(n) => written += n,
                Err(rustix::io::Errno::AGAIN) => break,
                Err(e) => panic!("writing the terminal: {e}"),
            }
        }
        written
    }

    /// Linux, as the drain test above: macOS revokes the terminal when its leader exits. Output
    /// still to read holds the exit back past the drain's deadline, as the child's own does when a
    /// slow holder reads it past the deadline, though the master was found with nothing to read
    /// earlier in the drain; once it has all been read, the exit is published while the terminal
    /// is still held. The terminal is filled again before every turn, so it is never found with
    /// nothing to read until its writer is done.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_exit_waits_for_output_still_to_read_past_the_drains_deadline() {
        let (mut holder, held) = exited_with_its_terminal_held();
        holder.after_poll(true, Instant::now());
        let until = holder.draining_until.expect("the exit wasn't seen");
        loop {
            let read = holder.output().bytes;
            holder.after_poll(true, Instant::now());
            if holder.output().bytes == read {
                break;
            }
        }
        assert!(
            Instant::now() < until,
            "the master was found with nothing to read only past the deadline"
        );
        let mut left: usize = 512 << 10;
        let give_up = Instant::now() + DEADLINE;
        while left > 0 {
            assert!(Instant::now() < give_up, "the output was never read");
            left -= fill(&held, left);
            turn(&mut holder, give_up);
            assert!(
                holder.exit().is_none(),
                "the exit was published with output still to read"
            );
        }
        assert!(
            Instant::now() >= until,
            "all of it was read before the deadline"
        );
        turn_until(&mut holder, "the exit", |h| h.exit().is_some());
        let at_exit = holder.output().bytes;
        drop(held);
        turn_until(&mut holder, "the end of the output", |h| !h.master_open);
        assert_eq!(
            holder.output().bytes - at_exit,
            0,
            "bytes read after the exit was published"
        );
    }

    /// Linux, as the drain test above: macOS revokes the terminal when its leader exits.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_exit_is_published_once_the_drain_has_read_its_most_while_another_writes_on() {
        let (mut holder, held) = exited_with_its_terminal_held();
        fill(&held, usize::MAX);
        holder.after_poll(true, Instant::now());
        let began = holder.output().bytes;
        assert!(holder.draining_until.is_some(), "the exit wasn't seen");
        // A chunk a turn, and a turn at least `READ_FOR`: a few seconds, more on a loaded host.
        let give_up = Instant::now() + DEADLINE * 6;
        while holder.exit().is_none() {
            assert!(Instant::now() < give_up, "the exit was never published");
            fill(&held, usize::MAX);
            turn(&mut holder, give_up);
        }
        let drained = holder.output().bytes - began;
        assert!(
            (EXIT_DRAIN_MOST..EXIT_DRAIN_MOST + READ_CHUNK).contains(&drained),
            "{drained} read in the drain"
        );
    }

    /// Turns until `done`, failing past the deadline.
    fn turn_until<O: Output>(
        holder: &mut Holder<O>,
        what: &str,
        done: impl Fn(&Holder<O>) -> bool,
    ) {
        let give_up = Instant::now() + DEADLINE;
        while !done(holder) {
            assert!(Instant::now() < give_up, "{what} never happened");
            turn(holder, give_up);
        }
    }

    /// A stale signal is SIGKILL and the current one SIGTERM, so a stale one sent would be the
    /// exit told.
    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn a_signal_for_another_generation_is_refused_before_one_to_an_exited_child() {
        bazhen_test_signal::require_sandbox().unwrap();
        let mut holder = holder(&["sh", "-c", "exec sleep 20"]);
        let named = |n| Some(Generation::new(n).unwrap());
        for stale in [named(2), named(4)] {
            let sent = holder.signal(stale, body::Signal::Sigkill);
            assert_eq!(sent, Err(SignalRefused::Stale));
        }
        holder.signal(named(3), body::Signal::Sigterm).unwrap();
        turn_until(&mut holder, "the exit", |h| h.exit().is_some());
        assert_eq!(
            describe(&holder.exit().unwrap().status),
            "signalled SIGTERM"
        );
        let after = [named(2), named(3)].map(|g| holder.signal(g, body::Signal::Sigkill));
        assert_eq!(
            after,
            [Err(SignalRefused::Stale), Err(SignalRefused::Exited)]
        );
    }

    /// Linux: the master reads `EIO` once no one holds the terminal open, whoever still runs.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn input_is_refused_once_nothing_holds_the_terminal_though_the_child_runs_on() {
        bazhen_test_signal::require_sandbox().unwrap();
        let mut holder = holder(&["sh", "-c", "exec </dev/null >/dev/null 2>&1; sleep 1"]);
        turn_until(&mut holder, "the end of the output", |h| !h.master_open);
        assert!(holder.exit().is_none(), "the child's exit came first");
        assert!(matches!(
            holder.offer_input(b"x"),
            Err(InputRefused::Exited)
        ));
        turn_until(&mut holder, "the exit", |h| h.exit().is_some());
    }

    /// Linux, as the drain test above: macOS revokes the terminal when its leader exits.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn a_query_written_after_the_exit_is_published_is_not_answered() {
        bazhen_test_signal::require_sandbox().unwrap();
        let process = spec(&["sh", "-c", "read _; exit 0"]);
        let reaper = Reaper::new().unwrap();
        let (pty, slave) = Pty::open(WindowSize::clamped(80, 24)).unwrap();
        let child = pty::spawn(slave, &process, &reaper, &ChildCgroup::none()).unwrap();
        let size = bazhen_holder_engine::Size { cols: 80, rows: 24 };
        let history = bazhen_holder_engine::HistoryRows(100);
        let screen = crate::engine::Screen::new(
            crate::ring::Ring::new(1 << 16),
            crate::engine::Walled::new(crate::engine::engine, size, history, None),
        );
        let mut holder = Holder::new(pty, reaper, child, process.generation, screen);
        let name = rustix::pty::ptsname(holder.pty.master(), Vec::new()).unwrap();
        let held = pty::open_terminal(&name).unwrap();
        let mut raw = rustix::termios::tcgetattr(&held).unwrap();
        raw.make_raw();
        rustix::termios::tcsetattr(&held, rustix::termios::OptionalActions::Now, &raw).unwrap();
        rustix::io::write(holder.pty.master(), b"\n").unwrap();
        turn_until(&mut holder, "the exit", |h| h.exit().is_some());
        rustix::io::write(&held, b"\x1b[c").unwrap();
        turn(&mut holder, Instant::now() + DEADLINE);
        holder.flush_input();
        rustix::fs::fcntl_setfl(&held, rustix::fs::OFlags::NONBLOCK).unwrap();
        let mut answer = [0; 64];
        assert_eq!(
            rustix::io::read(&held, &mut answer),
            Err(rustix::io::Errno::AGAIN),
            "the terminal answered after the exit was published"
        );
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn a_retired_child_has_its_session_ended_at_the_next_turn() {
        bazhen_test_signal::require_sandbox().unwrap();
        let mut holder = holder(&["sh", "-c", "read _"]);
        let (_pty, slave) = Pty::open(WindowSize::clamped(80, 24)).unwrap();
        let retired = pty::spawn(
            slave,
            &spec(&["sleep", "30"]),
            &holder.reaper,
            &ChildCgroup::none(),
        )
        .unwrap();
        holder.retire(retired);
        assert!(holder.deadline().is_some(), "no turn is due to end it");
        turn_until(&mut holder, "the retired child's end", |h| {
            h.retiring.is_empty()
        });
        rustix::io::write(holder.pty.master(), b"\n").unwrap();
        turn_until(&mut holder, "the exit", |h| h.exit().is_some());
    }

    /// This system's processes, each listing counted.
    fn counted() -> io::Result<Vec<Listed>> {
        session::listings::count_one();
        session::list()
    }

    /// Reads `master` until its terminal has written `armed`.
    fn wait_armed(master: BorrowedFd<'_>) {
        let give_up = Instant::now() + DEADLINE;
        let mut output = Vec::new();
        let mut chunk = [0u8; 256];
        while !output.windows(5).any(|seen| seen == b"armed") {
            let left = give_up.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "the shell never armed its trap");
            let mut fds = [PollFd::from_borrowed_fd(master, PollFlags::IN)];
            readiness(poll(&mut fds, Some(&Timespec::try_from(left).unwrap()))).unwrap();
            match rustix::io::read(master, &mut chunk) {
                Ok(n) => output.extend_from_slice(chunk.get(..n).unwrap_or_default()),
                Err(rustix::io::Errno::AGAIN | rustix::io::Errno::INTR) => {}
                Err(e) => panic!("reading the terminal: {e}"),
            }
        }
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn a_step_lists_the_processes_once_for_every_session_it_ends() {
        bazhen_test_signal::require_sandbox().unwrap();
        // A hangup that lands before the trap is set ends the shell, and the ending of a session
        // whose leader has exited looks every `SWEEP_EVERY`, listing each time. Each reads its
        // terminal, so one a failing test leaves ends as the holder's drop closes its master.
        let ignores_the_hangup = ["sh", "-c", "trap '' HUP; echo armed; read _"];
        let mut holder = holder(&ignores_the_hangup);
        holder.list = counted;
        let mut ptys = Vec::new();
        let mut olds = Vec::new();
        for _ in 0..2 {
            let (pty, slave) = Pty::open(WindowSize::clamped(80, 24)).unwrap();
            olds.push(
                pty::spawn(
                    slave,
                    &spec(&ignores_the_hangup),
                    &holder.reaper,
                    &ChildCgroup::none(),
                )
                .unwrap(),
            );
            ptys.push(pty);
        }
        wait_armed(holder.pty.master());
        for pty in &ptys {
            wait_armed(pty.master());
        }
        for old in olds {
            holder.retire(old);
        }
        let now = Instant::now();
        holder.close(now);
        holder.step(now);
        assert_eq!(session::listings::made(), 1, "three sessions hung up");
        holder.step(now + CLOSE_GRACE / 2);
        assert_eq!(
            session::listings::made(),
            1,
            "a step no session has a pass due in"
        );
        holder.step(now + CLOSE_GRACE);
        assert_eq!(session::listings::made(), 2, "three sessions killed");
        turn_until(&mut holder, "every session's end", Holder::ended);
    }

    #[test]
    fn a_signal_that_interrupts_the_poll_is_a_turn_with_nothing_ready() {
        assert!(!readiness(Err(rustix::io::Errno::INTR)).unwrap());
        assert!(!readiness(Ok(0)).unwrap());
        assert!(readiness(Ok(1)).unwrap());
        assert!(readiness(Err(rustix::io::Errno::BADF)).is_err());
    }

    /// An `Output` that counts its writes and, after each, waits for the child to have written
    /// more, so a turn that reads on always finds more to read.
    #[derive(Debug)]
    struct Waiting {
        master: rustix::fd::OwnedFd,
        writes: usize,
    }

    impl Waiting {
        fn until_more(&self) {
            let mut fds = [PollFd::new(&self.master, PollFlags::IN)];
            let wait = Timespec::try_from(DEADLINE).unwrap();
            assert!(
                readiness(poll(&mut fds, Some(&wait))).unwrap(),
                "the flood stopped"
            );
        }
    }

    impl Output for Waiting {
        fn write(&mut self, _bytes: &[u8]) {
            self.writes += 1;
            self.until_more();
        }
    }

    /// The turn's time, and not only its bytes, bounds how much of a flood one turn reads, so a
    /// slow engine or a starved CPU makes a turn longer by a chunk, not by the byte budget. Each
    /// turn is given when it began: one long begun reads a chunk, one not yet begun the budget.
    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn a_turn_reads_a_flood_only_until_its_time_is_up() {
        bazhen_test_signal::require_sandbox().unwrap();
        let long_ago = Instant::now();
        let process = spec(&["sh", "-c", "yes | head -c 16777216"]);
        let reaper = Reaper::new().unwrap();
        let (pty, slave) = Pty::open(WindowSize::clamped(80, 24)).unwrap();
        let master = pty.master().try_clone_to_owned().unwrap();
        let child = pty::spawn(slave, &process, &reaper, &ChildCgroup::none()).unwrap();
        let mut holder = Holder::new(
            pty,
            reaper,
            child,
            process.generation,
            Waiting { master, writes: 0 },
        );
        std::thread::sleep(Duration::from_secs(1).saturating_sub(long_ago.elapsed()));
        holder.output().until_more();
        holder.after_poll(true, long_ago);
        let late = holder.output().writes;
        holder.after_poll(true, Instant::now() + Duration::from_secs(3600));
        let early = holder.output().writes - late;
        assert_eq!(
            (late, early > 1),
            (1, true),
            "chunks read by a turn long begun, and whether one not yet begun read more"
        );
    }
}
