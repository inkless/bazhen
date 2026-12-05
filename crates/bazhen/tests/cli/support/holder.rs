//! A holder's socket, as `bazhen terminals attach` finds one beside the daemon's: it answers
//! nothing, and records every byte the CLI sends it, so a test can show the CLI said nothing.

use std::fs::DirBuilder;
use std::io::Read as _;
use std::os::unix::fs::DirBuilderExt as _;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};

use rustix::event::{PollFd, PollFlags, poll};

use super::Res;

#[derive(Debug)]
pub(crate) struct FakeHolder {
    socket: PathBuf,
    heard: Arc<Mutex<Heard>>,
    wake: Option<UnixStream>,
    accepting: Option<JoinHandle<Vec<JoinHandle<()>>>>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Heard {
    /// The connections the CLI made.
    pub(crate) connections: usize,
    /// Every byte the CLI sent on them.
    pub(crate) bytes: Vec<u8>,
}

impl FakeHolder {
    /// A holder of `terminal` under `home`, where the daemon's holders listen.
    pub(crate) fn of(home: &Path, terminal: &str) -> Res<Self> {
        let dir = home.join("run/holders");
        DirBuilder::new().recursive(true).mode(0o700).create(&dir)?;
        let socket = dir.join(format!("{terminal}.sock"));
        let listener = UnixListener::bind(&socket)?;
        let (wake, woken) = UnixStream::pair()?;
        let heard = Arc::default();
        let hearing = Arc::clone(&heard);
        let accepting = thread::spawn(move || accept(&listener, &woken, &hearing));
        Ok(Self {
            socket,
            heard,
            wake: Some(wake),
            accepting: Some(accepting),
        })
    }

    /// Everything the CLI sent the holder, once the CLI has ended: it stops listening, takes the
    /// connections still waiting to be accepted, and reads each to its end.
    pub(crate) fn heard(&mut self) -> Heard {
        self.stop();
        self.heard
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn stop(&mut self) {
        let _ = std::fs::remove_file(&self.socket);
        drop(self.wake.take());
        if let Some(accepting) = self.accepting.take() {
            for reader in accepting.join().unwrap_or_default() {
                let _ = reader.join();
            }
        }
    }
}

impl Drop for FakeHolder {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Accepts until `woken` is written to or closed, then takes what is left in the backlog, and
/// returns each connection's reader.
fn accept(
    listener: &UnixListener,
    woken: &UnixStream,
    heard: &Arc<Mutex<Heard>>,
) -> Vec<JoinHandle<()>> {
    let mut readers = Vec::new();
    loop {
        let mut fds = [
            PollFd::new(listener, PollFlags::IN),
            PollFd::new(woken, PollFlags::IN),
        ];
        match poll(&mut fds, None) {
            Ok(_) => {}
            Err(rustix::io::Errno::INTR) => continue,
            Err(_) => return readers,
        }
        let [_, wake] = &fds;
        if !wake.revents().is_empty() {
            break;
        }
        if let Ok((stream, _)) = listener.accept() {
            readers.push(read(stream, heard));
        }
    }
    if listener.set_nonblocking(true).is_ok() {
        while let Ok((stream, _)) = listener.accept() {
            readers.push(read(stream, heard));
        }
    }
    readers
}

fn read(mut stream: UnixStream, heard: &Arc<Mutex<Heard>>) -> JoinHandle<()> {
    let heard = Arc::clone(heard);
    heard
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .connections += 1;
    thread::spawn(move || {
        let _ = stream.set_nonblocking(false);
        let mut chunk = [0; 4096];
        while let Ok(n @ 1..) = stream.read(&mut chunk) {
            heard
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .bytes
                .extend_from_slice(chunk.get(..n).unwrap_or_default());
        }
    })
}
