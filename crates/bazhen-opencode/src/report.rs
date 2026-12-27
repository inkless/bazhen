//! What the starter tells the daemon, through the hook client, as the agent's own terminal.

use std::io::{self, Read as _, Write as _};
use std::process::{Command, Stdio};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use serde_json::json;

use crate::state::State;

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
        let mut child = Command::new("sh")
            .args(["-c", &format!("{} {event}", self.0)])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        if let Some(mut to) = child.stdin.take() {
            // One that ends before it reads is waited for all the same.
            let _ = to.write_all(said.as_bytes());
        }
        let mut answer = Vec::new();
        if let Some(mut from) = child.stdout.take() {
            from.read_to_end(&mut answer)?;
        }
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
    /// Held while one is told, so an older state never lands after a newer one.
    turn: Mutex<()>,
}

impl Teller {
    pub(crate) fn new(hook: Hook, state: State) -> Self {
        Self {
            hook,
            latest: Mutex::new(state),
            lacking: Mutex::new(Vec::new()),
            turn: Mutex::new(()),
        }
    }

    pub(crate) fn latest(&self) -> State {
        let latest = self.latest.lock();
        latest.unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub(crate) fn set(&self, state: State) {
        *self.latest.lock().unwrap_or_else(PoisonError::into_inner) = state;
    }

    /// Sets which sessions lack the agent's mode and instructions.
    pub(crate) fn lack(&self, sessions: Vec<String>) {
        *self.lacking.lock().unwrap_or_else(PoisonError::into_inner) = sessions;
    }

    fn said(&self) -> String {
        let lacking = self.lacking.lock().unwrap_or_else(PoisonError::into_inner);
        self.latest().said(&lacking)
    }

    /// Tells the latest state, and whichever is the latest by then until one is answered.
    pub(crate) fn tell(&self) {
        let _turn = self.turn.lock().unwrap_or_else(PoisonError::into_inner);
        let [mut pause, longest] = AGAIN;
        loop {
            let answer = self.hook.tell("State", &self.said());
            if answer.is_ok_and(|answer| !answer.is_empty()) {
                return;
            }
            thread::sleep(pause);
            pause = longest.min(pause * 2);
        }
    }

    /// Holds one request open to the daemon for as long as this program runs. When it ends the
    /// daemon may have started anew, and is told the state again.
    pub(crate) fn hold(&self) {
        loop {
            let said = json!({ "session_id": self.latest().session }).to_string();
            // However it ends, the same follows.
            let _ = self.hook.tell("wait once", &said);
            thread::sleep(AGAIN[0]);
            self.tell();
        }
    }
}
