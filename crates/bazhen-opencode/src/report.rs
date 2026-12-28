//! What the starter tells the daemon, through the hook client, as the agent's own terminal.

use std::io::{self, ErrorKind, Read as _, Write as _};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::process::{Command, Stdio};
use std::sync::mpsc::Sender;
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use serde_json::json;

use crate::api::{Api, ApiError};
use crate::children;
use crate::mail;
use crate::state::State;

/// How long an answer that says no more is read on before it is seen whether its client has ended.
const QUIET: Duration = Duration::from_secs(2);

/// The hook client, as the shell command that runs it.
#[derive(Clone)]
pub(crate) struct Hook(String);

impl Hook {
    pub(crate) fn new(command: &str) -> Self {
        Self(command.to_owned())
    }

    /// Tells `event` with `said` on its input, and gives back what the daemon answers. Empty when
    /// it answered nothing: the hook client says no more of a daemon that is gone.
    pub(crate) fn tell(&self, event: &str, said: &str) -> io::Result<Vec<u8>> {
        self.ask(event, said, children::pair()?)
    }

    /// The same, its answer read from the first of `ends` and written to the second. Shutting the
    /// first down and closing every other copy of it lets go of the hook client before it answers.
    pub(crate) fn ask(
        &self,
        event: &str,
        said: &str,
        (mut ours, theirs): (UnixStream, UnixStream),
    ) -> io::Result<Vec<u8>> {
        ours.set_read_timeout(Some(QUIET))?;
        let mut client = Command::new("sh");
        client
            .args(["-c", &format!("{} {event}", self.0)])
            .stdin(Stdio::piped())
            .stdout(OwnedFd::from(theirs))
            .stderr(Stdio::null());
        let started = children::start(&mut client);
        // It holds the client's end of the answer, which ends only once every copy is closed.
        drop(client);
        let mut child = started?;
        if let Some(mut to) = child.stdin.take() {
            // One that ends before it reads is waited for all the same.
            let _ = to.write_all(said.as_bytes());
        }
        let mut answer = Vec::new();
        let mut ended = false;
        while let Err(error) = ours.read_to_end(&mut answer) {
            if !matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) {
                return Err(error);
            }
            // A client that has ended said all it had to say, whoever else still holds its end.
            if ended {
                break;
            }
            ended = child.try_wait()?.is_some();
        }
        // On macOS a client that is let go of sees it only once no copy of this end is open.
        drop(ours);
        child.wait()?;
        Ok(answer)
    }
}

/// Tells the daemon that the agent's session is open and its screen comes next. It is told on the
/// side: a daemon that is slow or gone holds no screen up.
pub(crate) fn opened(hook: Hook, session: &str) {
    let said = json!({ "session_id": session }).to_string();
    // A hook that can't be run leaves the agent unreported, which its start's own limit tells.
    thread::spawn(move || hook.tell("SessionStart", &said));
}

/// How long to wait before telling a state again that wasn't answered: twice as long each time.
const AGAIN: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(8)];

/// Tells the daemon the agent's latest state until it is answered.
pub(crate) struct Teller {
    hook: Hook,
    latest: Mutex<State>,
    /// The sessions the server hasn't let have the agent's mode and instructions.
    lacking: Mutex<Vec<String>>,
    /// Where each state goes that is another than the one before, for its permission requests.
    asks: Sender<State>,
    /// Held while the state is read, so an older one is never kept over a newer one.
    reading: Mutex<()>,
    /// The messages opencode took that the daemon wasn't told of yet. Held while a state is told,
    /// so an older one never lands after a newer one.
    took: Mutex<Vec<String>>,
}

impl Teller {
    pub(crate) fn new(hook: Hook, state: State, asks: Sender<State>) -> Self {
        Self {
            hook,
            latest: Mutex::new(state),
            lacking: Mutex::new(Vec::new()),
            asks,
            reading: Mutex::new(()),
            took: Mutex::new(Vec::new()),
        }
    }

    pub(crate) fn latest(&self) -> State {
        let latest = self.latest.lock();
        latest.unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Reads the state anew, once the sessions `started` began a turn, and says whether it is
    /// another than the latest was.
    pub(crate) fn look(&self, api: &Api, started: &[String]) -> Result<bool, ApiError> {
        let _reading = self.reading.lock().unwrap_or_else(PoisonError::into_inner);
        let latest = self.latest();
        let next = latest.next(api, started)?;
        let changed = next != latest;
        if changed {
            let _ = self.asks.send(next.clone());
        }
        *self.latest.lock().unwrap_or_else(PoisonError::into_inner) = next;
        Ok(changed)
    }

    /// Has `state` be the latest, and says whether it is another than that was.
    pub(crate) fn put(&self, state: State) -> bool {
        let mut latest = self.latest.lock().unwrap_or_else(PoisonError::into_inner);
        let changed = *latest != state;
        *latest = state;
        changed
    }

    /// Sets which sessions lack the agent's mode and instructions.
    pub(crate) fn lack(&self, sessions: Vec<String>) {
        *self.lacking.lock().unwrap_or_else(PoisonError::into_inner) = sessions;
    }

    fn said(&self, state: &State, took: &[String]) -> String {
        let lacking = self.lacking.lock().unwrap_or_else(PoisonError::into_inner);
        state.said(&lacking, took)
    }

    /// Tells the latest state, and whichever is the latest by then until one is answered.
    pub(crate) fn tell(&self) {
        let mut took = self.took.lock().unwrap_or_else(PoisonError::into_inner);
        let [mut pause, longest] = AGAIN;
        loop {
            let latest = self.latest();
            let answer = self.hook.tell("State", &self.said(&latest, &took));
            if answer.is_ok_and(|answer| !answer.is_empty()) {
                if took.is_empty() || !latest.is_idle() {
                    took.clear();
                    return;
                }
                // The turn that took them is over, which comes next.
                took.clear();
                continue;
            }
            thread::sleep(pause);
            pause = longest.min(pause * 2);
        }
    }

    /// Holds one request open to the daemon for as long as this program runs, for an agent that
    /// takes no messages: when it ends the daemon may have started anew, and is told the state again.
    pub(crate) fn hold_for_nothing(&self) {
        loop {
            let said = json!({ "session_id": self.latest().session }).to_string();
            // A message it is handed all the same stays the daemon's, which isn't told that it was
            // taken.
            let _ = self.hook.tell("wait once", &said);
            thread::sleep(AGAIN[0]);
            self.tell();
        }
    }

    /// Holds one request open to the daemon for as long as this program runs. The agent's mail
    /// answers it. When it ends with none the daemon may have started anew, and is told the state
    /// again.
    pub(crate) fn hold(&self, api: &Api) {
        loop {
            let said = json!({ "session_id": self.latest().session }).to_string();
            let handed = self.hook.tell("wait once", &said).unwrap_or_default();
            if handed.is_empty() {
                thread::sleep(AGAIN[0]);
                self.tell();
                continue;
            }
            // The agent may have gone over to another session since.
            let session = self.latest().session;
            let took = mail::hand(api, &session, &handed);
            // opencode counts a session at work before it answers its prompt.
            while self.look(api, &[]).is_err() {
                thread::sleep(AGAIN[0]);
            }
            let mut all = self.took.lock().unwrap_or_else(PoisonError::into_inner);
            all.extend(took);
            drop(all);
            self.tell();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;

    use super::*;

    #[test]
    fn has_the_answer_of_a_client_that_ended_though_another_goes_on_with_its_end() {
        let (done, is_done) = channel();
        thread::spawn(move || done.send(Hook::new("sleep 20 & echo").tell("State", "")));
        let answer = is_done.recv_timeout(Duration::from_secs(8));
        assert_eq!(answer.ok().and_then(Result::ok), Some(b"State\n".to_vec()));
    }

    #[test]
    fn waits_for_a_client_that_says_nothing_for_long() {
        let hook = Hook::new("sleep 5; echo");
        assert_eq!(hook.tell("wait", "").unwrap(), b"wait\n");
    }
}
