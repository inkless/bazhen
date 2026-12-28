//! The line to another computer's Bazhen, on a real daemon: opened by the human over the socket,
//! refused to an agent, and not there over HTTP.

use bazhen_protocol::away::{MailGreeting, MailLine};
use bazhen_protocol::ids::HostId;

use crate::support::{Daemon, LINE, LineSocket, Outcome, Res};

/// What the daemon says to an agent's upgrade.
const REFUSAL: &str = "an agent can't open a stream";

/// The id of the other computer's Bazhen.
const OTHER: &str = "host_01900000000070008000000000000001";

/// Greets on a new line as a Bazhen with no agents: the daemon's greeting, and its next line.
fn greeted(daemon: &Daemon) -> Res<(MailLine, MailLine)> {
    let mut line = LineSocket::open(&daemon.local())?;
    line.say(&MailLine {
        greeting: Some(MailGreeting {
            daemon_id: HostId::parse(OTHER).ok_or("no host id")?,
            name: Some("there".to_owned()),
            host: "there.local".to_owned(),
            version: "0.1.0".to_owned(),
        }),
        ..MailLine::new()
    })?;
    let greeting = line.heard()?;
    line.say(&MailLine {
        agents: Some(Vec::new()),
        ..MailLine::new()
    })?;
    Ok((greeting, line.heard()?))
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn opens_the_line_to_the_human_on_the_socket_and_to_no_agent_and_to_nobody_over_http() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let run = || -> Res<_> {
        let (agent, _) = daemon.program(&["sh", "-c", "exec sleep 600"])?;
        let token = daemon.token_of(&agent)?;
        let as_agent = [("bazhen-agent-token", token.as_str())];
        let refused = daemon.socket_outcome(LINE, &as_agent)?;
        let over_http = daemon.http_outcome(LINE)?;
        let (greeting, after) = greeted(&daemon)?;
        Ok((agent, refused, over_http, greeting, after))
    };
    let (agent, refused, over_http, greeting, after) = daemon.explained(run()).unwrap();
    assert_eq!(refused, Outcome::Refused(403, REFUSAL.to_owned()));
    assert_eq!(over_http, Outcome::Refused(404, String::new()));
    assert!(greeting.greeting.is_some(), "{greeting:?}");
    let open = after.agents.unwrap_or_default();
    let open: Vec<&str> = open.iter().map(|agent| agent.id.as_str()).collect();
    assert_eq!(open, [agent]);
}
