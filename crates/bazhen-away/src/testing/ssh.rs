//! What a computer dials, with a program of the test's own in the place of `ssh`.

use std::os::unix::fs::PermissionsExt as _;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use bazhen_agents::testing::{Runtime, TempDir, try_runtime};
use bazhen_protocol::ids::HostId;
use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::{Computer, Failed, try_eventually};
use crate::{EnvNow, follow};

/// Notes where it is sent, then does what the test says.
const SSH: &str = r#"#!/bin/sh
while [ "$1" != -- ]; do shift; done
echo "$2" >> "$HOME/ran"
echo "$SSH_AUTH_SOCK" >> "$HOME/agent"
. "$HOME/does"
"#;

/// How long the lines may take to end once nothing dials any more.
const ENDS_WITHIN: Duration = Duration::from_secs(8);

/// The id of the agent `bob`, which is open at the other end.
pub const BOB: &str = "agent_01900000000070008000000000000011";

/// An ssh the computer there doesn't let in.
pub const NOT_LET_IN: &str = "echo 'me@mac: Permission denied (publickey).' >&2; exit 255";
/// An ssh that reaches no computer.
pub const UNREACHABLE: &str = "echo 'ssh: connect to host mac: timed out' >&2; exit 255";

/// Greets as the computer `id`, says that `bob` is open there, and reads until its input ends.
pub fn stands(id: &HostId) -> String {
    let greeting = json!({ "v": 1, "greeting": {
        "daemonId": id, "host": "mac.local", "version": "1",
    }});
    let agents = json!({ "v": 1, "agents": [{ "id": BOB, "name": "bob" }] });
    format!(
        "printf '%s\\n' 'Welcome' 'bazhen-remote {greeting}' 'bazhen-remote {agents}'\n\
         cat >> \"$HOME/heard\"\necho over >> \"$HOME/over\"\n"
    )
}

/// A program in the place of `ssh`, in a home of its own, where it notes what it was asked.
#[derive(Debug)]
pub struct Ssh {
    /// That home.
    pub dir: TempDir,
    /// What a computer dials on.
    pub runtime: Runtime,
    /// Where the environment in force says ssh's agent is.
    pub agent: Arc<Mutex<&'static str>>,
}

impl Ssh {
    /// One that does `does`.
    ///
    /// # Errors
    ///
    /// Making its home, or the program.
    pub fn try_new(does: &str) -> Result<Self, Failed> {
        let made = Self {
            dir: TempDir::try_new("away-dials")?,
            runtime: try_runtime()?,
            agent: Arc::default(),
        };
        let ssh = made.dir.path().join("ssh");
        std::fs::write(&ssh, SSH)?;
        std::fs::set_permissions(&ssh, std::fs::Permissions::from_mode(0o755))?;
        made.try_does(does)?;
        Ok(made)
    }

    /// Has it do `does` from now on.
    ///
    /// # Errors
    ///
    /// Writing that down for it.
    pub fn try_does(&self, does: &str) -> Result<(), Failed> {
        Ok(std::fs::write(self.dir.path().join("does"), does)?)
    }

    /// An environment that has it in the place of `ssh`.
    pub fn env(&self) -> EnvNow {
        let home = self.dir.path().display().to_string();
        let agent = Arc::clone(&self.agent);
        Arc::new(move || {
            let agent = *agent.lock().unwrap_or_else(PoisonError::into_inner);
            [
                ("HOME", home.clone()),
                ("PATH", format!("{home}:/usr/bin:/bin")),
                ("SSH_AUTH_SOCK", agent.to_owned()),
            ]
            .map(|(name, value)| (name.into(), value.into()))
            .into()
        })
    }

    /// The lines its file `file` has so far.
    pub fn lines(&self, file: &str) -> Vec<String> {
        let text = std::fs::read_to_string(self.dir.path().join(file)).unwrap_or_default();
        text.lines().map(str::to_owned).collect()
    }

    /// How often it ran.
    pub fn ran(&self) -> usize {
        self.lines("ran").len()
    }

    /// Has `computer` dial by it while `script` runs.
    ///
    /// # Errors
    ///
    /// The dialling ended by itself, or left a line behind.
    pub async fn try_while_dialling(
        &self,
        computer: &Computer,
        script: impl Future<Output = ()>,
    ) -> Result<(), Failed> {
        let (shared, stop) = (computer.shared.clone(), CancellationToken::new());
        tokio::select! {
            () = follow(shared, self.env(), Arc::new(|_| false), stop) => {
                return Err("it stopped dialling".into());
            }
            () = script => {}
        }
        // What it left running is gone only once the runtime has gone on.
        let lines = &computer.shared.lines;
        try_eventually(ENDS_WITHIN, || lines.standing().lines.is_empty()).await
    }
}
