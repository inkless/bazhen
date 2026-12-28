//! Another computer's Bazhen, as far as this one can tell: a test that speaks its lines through
//! `bazhen remote mail`, as they come over ssh.

use std::io::{BufRead as _, BufReader, Write as _};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;

use bazhen_protocol::away::{
    AwayAgent, AwayFrom, AwayMessage, AwayMoved, AwayStands, AwayTook, MailGreeting, MailLine,
};
use bazhen_protocol::ids::{AgentId, HostId, MessageId};
use bazhen_protocol::names::AgentName;
use bazhen_protocol::remote::{REMOTE_PREFIX, RemoteRefusal};

use super::{BOUND, Daemon, Res};

/// A line that stands to a computer which calls itself mac, where only bob is open.
#[derive(Debug)]
pub(crate) struct Mac {
    child: Child,
    input: Option<ChildStdin>,
    lines: Receiver<String>,
}

pub(crate) fn bob() -> Res<AwayAgent> {
    Ok(AwayAgent {
        id: AgentId::parse("agent_01900000000070008000000000000011").ok_or("no agent id")?,
        name: Some(AgentName::parse("bob")?),
    })
}

impl Mac {
    pub(crate) fn dials(daemon: &Daemon) -> Res<Self> {
        let mut child = daemon
            .cli_command(&["remote", "mail"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let printed = BufReader::new(child.stdout.take().ok_or("no stdout")?);
        let (tell, lines) = mpsc::channel();
        thread::spawn(move || {
            for line in printed.lines().map_while(Result::ok) {
                if tell.send(line).is_err() {
                    return;
                }
            }
        });
        let mut mac = Self {
            input: child.stdin.take(),
            child,
            lines,
        };
        let id = HostId::parse("host_01900000000070008000000000000001").ok_or("no host id")?;
        mac.say(|line| {
            line.greeting = Some(MailGreeting {
                daemon_id: id,
                name: Some("mac".to_owned()),
                host: "mac.local".to_owned(),
                version: "0.1.0".to_owned(),
            });
        })?;
        let bob = bob()?;
        mac.say(|line| line.agents = Some(vec![bob]))?;
        Ok(mac)
    }

    fn say(&mut self, what: impl FnOnce(&mut MailLine)) -> Res<()> {
        let mut line = MailLine::new();
        what(&mut line);
        let input = self.input.as_mut().ok_or("the line is cut")?;
        writeln!(input, "{}", serde_json::to_string(&line)?)?;
        Ok(())
    }

    /// The next of what the daemon says that `picks` picks.
    fn hears<T>(&self, picks: impl Fn(MailLine) -> Option<T>) -> Res<T> {
        loop {
            let line = self.lines.recv_timeout(BOUND)?;
            let json = line.strip_prefix(REMOTE_PREFIX).ok_or("no prefix")?;
            let line = MailLine::read(json.as_bytes()).map_err(|unread| format!("{unread:?}"))?;
            if let Some(picked) = picks(line) {
                return Ok(picked);
            }
        }
    }

    /// The next message for bob, by its id, and its text.
    pub(crate) fn message(&self) -> Res<(MessageId, String)> {
        let message = self.hears(|line| line.message)?;
        let id = MessageId::parse(&message.id).ok_or("no message id")?;
        Ok((id, message.text))
    }

    /// Says bob's mailbox has `id`.
    pub(crate) fn takes(&mut self, id: &MessageId) -> Res<()> {
        let took = AwayTook {
            id: id.clone(),
            agent: Some(bob()?),
            state: Some(AwayStands::Arrived),
            refused: None,
        };
        self.say(|line| line.took = Some(took))
    }

    /// Says bob is no longer there to take `id`.
    pub(crate) fn refuses(&mut self, id: &MessageId) -> Res<()> {
        let took = AwayTook {
            id: id.clone(),
            agent: None,
            state: None,
            refused: Some(RemoteRefusal {
                code: "agent_gone".to_owned(),
                message: "it closed".to_owned(),
            }),
        };
        self.say(|line| line.took = Some(took))
    }

    pub(crate) fn moves(&mut self, id: &MessageId, is: AwayStands) -> Res<()> {
        let moved = AwayMoved { id: id.clone(), is };
        self.say(|line| line.state = Some(moved))
    }

    /// Sends bob's `text` to the agent `to`, written after bob had `heard`, and waits until it is
    /// taken.
    pub(crate) fn sends(&mut self, id: &str, to: &str, text: &str, heard: &MessageId) -> Res<()> {
        let bob = bob()?;
        let message = AwayMessage {
            id: id.to_owned(),
            from: AwayFrom {
                id: bob.id.to_string(),
                name: bob.name.map(|name| name.as_str().to_owned()),
            },
            to: to.to_owned(),
            text: text.to_owned(),
            heard: Some(heard.to_string()),
        };
        self.say(|line| line.message = Some(message))?;
        let took = self.hears(|line| line.took)?;
        match took.refused {
            Some(why) => Err(format!("{text} wasn't taken: {why:?}").into()),
            None => Ok(()),
        }
    }

    /// Cuts the line, as an ssh that ends does: the command's exit code.
    pub(crate) fn hangs_up(mut self) -> Res<Option<i32>> {
        self.input = None;
        let status = bazhen_test_signal::end_within(&mut self.child, BOUND)?;
        Ok(status.ok_or("bazhen remote mail ran on")?.code())
    }
}

impl Drop for Mac {
    fn drop(&mut self) {
        self.input = None;
        let _ = bazhen_test_signal::end_within(&mut self.child, BOUND);
    }
}
