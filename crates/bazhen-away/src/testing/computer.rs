//! A computer with two agents, and what it kept of the messages to and from another.

use std::sync::Arc;
use std::time::Duration;

use axum::Extension;
use axum::body::Bytes;
use axum::extract::State;
use bazhen_agents::testing::{Daemon, Promised, TempDir, pull};
use bazhen_answers::PathId;
use bazhen_protocol::daemon::{HealthResponse, HealthStatus};
use bazhen_protocol::ids::{AgentId, HostId, MessageId};
use bazhen_protocol::mail::MessageSender;
use bazhen_protocol::names::ComputerName;
use bazhen_store::{AwaySent, MailChange};
use serde_json::{Value, json};

use super::Failed;
use crate::{AwayShared, Lines};

/// How long another process may hold the store before a test's own look at it fails.
const BUSY_FOR: Duration = Duration::from_secs(8);

/// The two agents of `bazhen-agents`' own tests, and the lines to other computers over them. It
/// lends all that those tests ask of theirs.
#[derive(Debug)]
pub struct Computer {
    /// What the messages between computers share. It holds the agents' own.
    pub shared: AwayShared,
    agents: Daemon,
}

impl std::ops::Deref for Computer {
    type Target = Daemon;

    fn deref(&self) -> &Daemon {
        &self.agents
    }
}

/// What a daemon of version 1 says of itself.
fn health() -> HealthResponse {
    HealthResponse {
        status: HealthStatus::Ok,
        app_version: "1".to_owned(),
        protocol_id: String::new(),
        v: None,
        runtimes: Vec::new(),
        page: None,
        daemon_id: None,
        computer_name: None,
        build: None,
        store: None,
    }
}

fn over(agents: &Daemon, host: Arc<str>) -> AwayShared {
    AwayShared {
        for_agents: agents.shared.clone(),
        lines: Lines::default(),
        host,
        health: Arc::new(health()),
        closes_within: Duration::from_secs(135),
    }
}

impl Computer {
    /// The computer whose host is `host`, over `agents`.
    pub fn on(agents: Daemon, host: Arc<str>) -> Self {
        Self {
            shared: over(&agents, host),
            agents,
        }
    }

    /// A computer whose host is `<host>.local`, with two agents, `<host>-to` and `<host>-peer`.
    ///
    /// # Errors
    ///
    /// Making the daemon, or naming its agents.
    pub fn try_named(host: &str) -> Result<Self, Failed> {
        let agents = Daemon::try_on(
            TempDir::try_in_memory("mail")?,
            pull(),
            100,
            &[],
            &|_, dir, live| Ok(Promised::of_none(dir, live)),
        )?;
        let computer = Self::on(agents, Arc::from(format!("{host}.local")));
        for (agent, called) in [(&computer.to, "to"), (&computer.peer, "peer")] {
            computer.try_db()?.execute(
                "UPDATE agent_sessions SET name = ? WHERE id = ?",
                [&format!("{host}-{called}"), agent.as_str()],
            )?;
        }
        Ok(computer)
    }

    /// Ends the daemon and starts it again: its lines are gone, and its host is the same.
    ///
    /// # Errors
    ///
    /// As [`Daemon::try_restart`].
    pub fn try_restart(&mut self) -> Result<(), Failed> {
        self.agents.try_restart()?;
        self.shared = over(&self.agents, Arc::clone(&self.shared.host));
        Ok(())
    }

    /// The store's file, opened beside the daemon.
    ///
    /// # Errors
    ///
    /// Opening it.
    pub fn try_db(&self) -> Result<rusqlite::Connection, Failed> {
        let db = rusqlite::Connection::open(self.config().with_file_name("bazhen.db"))?;
        db.busy_timeout(BUSY_FOR)?;
        Ok(db)
    }

    /// Has its human connect the computer `id` as `called`, which `ssh` reaches at `at`.
    ///
    /// # Errors
    ///
    /// A name that is none, or a store that doesn't connect it.
    pub fn try_connect(&self, called: &str, id: &HostId, at: &str) -> Result<(), Failed> {
        let link = bazhen_store::ComputerLink {
            id: id.clone(),
            name: ComputerName::parse(called)?,
            destination: at.to_owned(),
        };
        let host = Arc::clone(&self.shared.host);
        let connected = self
            .shared
            .store
            .run(move |s| s.write_durable(|w| w.connect_computer(&link, &host)));
        match self.runtime.block_on(connected)?? {
            bazhen_store::Connected::Yes => Ok(()),
            other => Err(format!("it isn't connected: {other:?}").into()),
        }
    }

    /// `body` from `caller`, the human as `None`, to `to` on the computer `on`, under `key`, as the
    /// route answers: the status and the JSON.
    ///
    /// # Errors
    ///
    /// An answer that can't be read, or is no JSON.
    pub async fn try_send_on(
        &self,
        caller: Option<AgentId>,
        key: &str,
        (to, on): (&str, &str),
        body: &str,
    ) -> Result<(u16, Value), Failed> {
        let request = json!({ "idempotencyKey": key, "body": body, "on": on });
        let response = crate::send_message(
            State(self.shared.clone()),
            PathId(to.to_owned()),
            Extension(bazhen_access::testing::caller(caller)),
            Bytes::from(request.to_string()),
        )
        .await;
        let status = response.status().as_u16();
        let body = axum::body::to_bytes(response.into_body(), 1 << 20).await?;
        Ok((status, serde_json::from_slice(&body)?))
    }

    /// The message `id`, sent from here to another computer, as it is kept here.
    ///
    /// # Errors
    ///
    /// Reading the store, or no such message.
    pub fn try_sent(&self, id: &MessageId) -> Result<AwaySent, Failed> {
        let reader = self.shared.store.reader()?;
        let sent = reader.reads().away_sent(id)?;
        sent.ok_or_else(|| format!("no message {id} was sent from here").into())
    }

    /// The words of each message `agent` was sent, in the order they came.
    ///
    /// # Errors
    ///
    /// Reading the store.
    pub fn try_words(&self, agent: &AgentId) -> Result<Vec<String>, Failed> {
        let db = self.try_db()?;
        let mut words = db.prepare(
            "SELECT coalesce(words, body) FROM mailbox WHERE agent_session_id = ?
             ORDER BY created_event_id",
        )?;
        let read = words.query_map([agent.as_str()], |row| row.get(0))?;
        Ok(read.collect::<rusqlite::Result<_>>()?)
    }

    /// The one message `agent` has: its id here, who sent it, and what the agent reads.
    ///
    /// # Errors
    ///
    /// Reading the store, or another number of messages than one.
    pub fn try_only(&self, agent: &AgentId) -> Result<(MessageId, MessageSender, String), Failed> {
        let reader = self.shared.store.reader()?;
        let mut messages = reader.reads().agent_messages(agent.as_str(), 9)?;
        let (Some(message), true) = (messages.pop(), messages.is_empty()) else {
            return Err(format!("{agent} hasn't one message").into());
        };
        let mail = reader.reads().message(message.id.as_str())?;
        let mail = mail.ok_or("the message is listed and not there")?;
        Ok((message.id, message.sender, mail.body))
    }

    /// Moves the mail `id` as its agent's hooks do.
    ///
    /// # Errors
    ///
    /// A store that doesn't take one of the changes.
    pub async fn try_steps(&self, id: &MessageId, changes: Vec<MailChange>) -> Result<(), Failed> {
        let id = id.clone();
        let moved = self.shared.store.run(move |store| {
            store.write(|w| {
                changes
                    .into_iter()
                    .try_for_each(|change| w.mail_step(&id, change).map(drop))
            })
        });
        moved.await??;
        Ok(())
    }

    /// The id other computers know it by.
    ///
    /// # Errors
    ///
    /// Reading the store.
    pub fn try_host_id(&self) -> Result<HostId, Failed> {
        Ok(self.shared.store.reader()?.reads().host_id()?)
    }

    /// Whether a line stands to it whose other end has said who is open there.
    pub fn greeted(&self) -> bool {
        let standing = self.shared.lines.standing();
        standing.lines.values().any(|up| up.agents.is_some())
    }
}
