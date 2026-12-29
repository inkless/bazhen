//! Messages between the agents of two Bazhens, over the `ssh` this one's daemon runs by itself.

use std::fs;
use std::io;
use std::net::{Shutdown, TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use bazhen_protocol::computers::ConnectComputerRequest;
use bazhen_protocol::ids::HostId;
use bazhen_protocol::views::ViewResponse;
use bazhen_test_signal::Signal;
use serde_json::Value;

use super::{Other, Res, app, done};
use crate::support::{Daemon, command_lines, fresh_id, wait_until, wait_within};

/// What named the other computer once, and leads nowhere now.
const BEFORE: &str = "[computers.mac]\nssh = \"nowhere\"\n";

/// Past the 15 s that ssh takes to notice a line that carries nothing.
const NOTICED: Duration = Duration::from_secs(40);
/// Past the most between two tries of a computer that is needed.
const TRIED: Duration = Duration::from_secs(90);

/// An agent there: once it is told to whom, it writes to that agent of `pc`'s.
const BOB: &str = "while [ ! -s ~/write-to ]; do sleep 0.1; done; \
    bazhen agents send \"$(cat ~/write-to)\" --on pc 'from there'; exec sleep 600";

/// The daemon here, on a home of its own, and what a phone paired with it shows.
struct Here {
    daemon: Daemon,
    phone: String,
    mac: HostId,
}

impl Here {
    /// Its `ssh` reads the configuration `hosts` alone. It calls itself `name`, another in each test:
    /// the other computer keeps the one before in mind, and lets no second in by its name.
    fn start(name: &str, hosts: &str, mac: &HostId) -> Res<Self> {
        let mut daemon = Daemon::released()?;
        let config = daemon.home.join("ssh_config");
        fs::write(&config, hosts)?;
        fs::set_permissions(&config, fs::Permissions::from_mode(0o600))?;
        let ssh = daemon.home.join("cli/ssh");
        let line = format!("exec /usr/bin/ssh -F '{}' \"$@\"", config.display());
        fs::write(
            &ssh,
            format!("#!/bin/sh\necho ran >> \"$HOME/ssh-ran\"\n{line}\n"),
        )?;
        fs::set_permissions(&ssh, fs::Permissions::from_mode(0o700))?;
        daemon.write_config(&format!("[computer]\nname = \"{name}\"\n{BEFORE}"))?;
        daemon.restart()?;
        let phone = daemon.pair_browser("Phone", &daemon.url())?;
        Ok(Self {
            daemon,
            phone,
            mac: mac.clone(),
        })
    }

    fn presses(&self, what: &str) -> Res<u16> {
        self.presses_for(&self.mac, what)
    }

    fn presses_for(&self, id: &HostId, what: &str) -> Res<u16> {
        let url = self.daemon.url();
        let headers = [("Origin", url.as_str()), ("authorization", &self.phone)];
        let path = format!("/v1/computers/{id}/{what}");
        let body = ConnectComputerRequest {
            ssh: "other".to_owned(),
            name: "Mac".to_owned(),
        };
        let body = (what == "connect").then_some(&body);
        Ok(self.daemon.browser("POST", &path, &headers, body)?.status)
    }

    /// What Settings shows of `field` of the other computer; nothing where it shows none.
    fn shows(&self, field: &str) -> Res<String> {
        let view = self
            .daemon
            .call("GET", "/v1/views/computers", None::<&()>)?;
        let view: ViewResponse = view.json()?;
        let mac = view
            .body
            .lists()
            .get("computers")
            .and_then(|rows| rows.first());
        let shown = mac.and_then(|row| row.get(field)).and_then(Value::as_str);
        Ok(shown.unwrap_or_default().to_owned())
    }

    fn waits_for(&self, within: Duration, field: &str, is: &str) -> Res<()> {
        wait_within(&format!("{field} to be {is}"), within, || {
            Ok(self.shows(field)? == is)
        })
        .map_err(|err| {
            let shown = ["state", "held", "said"].map(|field| self.shows(field));
            format!("{err}: {shown:?}").into()
        })
    }

    fn writes(&self, agent: &str, text: &str) -> Res<(Option<i32>, String)> {
        let ran = self
            .daemon
            .as_agent(agent, &["agents", "send", "bob", "--on", "mac", text])?;
        let words = ran.stdout.split_once(' ').map_or("", |(_, words)| words);
        Ok((ran.code, format!("{}{}", words.trim_end(), ran.stderr)))
    }

    /// The words of the mail `agent` has from another computer.
    fn mail(&self, agent: &str) -> Res<Option<String>> {
        let last = "SELECT words FROM mailbox WHERE agent_session_id = ? AND words IS NOT NULL
             ORDER BY created_event_id DESC LIMIT 1";
        self.daemon.store_row(last, agent)
    }

    fn ssh_ran(&self) -> usize {
        let ran = fs::read_to_string(self.daemon.home.join("ssh-ran"));
        ran.unwrap_or_default().lines().count()
    }
}

/// The other computer with the agent `bob` open on it, and its config put back as this drops.
struct WithBob {
    _other: Other,
    id: HostId,
}

/// Closes `bob`, on a Bazhen started for it where none runs, and puts the config back.
const WITHOUT_BOB: &str = "test ! -e ~/config.before || { \
     bazhen start; bazhen agents close bob --confirm-busy; bazhen stop; \
     mv ~/config.before ~/.config/bazhen/config.toml; }";

impl WithBob {
    fn start() -> Res<Self> {
        // A test that failed half way leaves its own.
        done(WITHOUT_BOB)?;
        done(&format!(
            "rm -f ~/write-to; cat > ~/bob.sh <<'END'\n{BOB}\nEND"
        ))?;
        done(
            "cp ~/.config/bazhen/config.toml ~/config.before; \
             printf '\\n[launchers.bob]\\ntool = \"claude-code\"\\ncommand = [\"sh\", \"%s\"]\\n' \
             ~/bob.sh >> ~/.config/bazhen/config.toml",
        )?;
        let other = Other::start("bazhen start")?;
        done("mkdir -p ~/work; bazhen agents launch bob --dir ~/work --name bob")?;
        // As the desktop app learns it.
        let id = app(&fresh_id()?)?.greeting()?.daemon_id;
        Ok(Self { _other: other, id })
    }
}

impl Drop for WithBob {
    fn drop(&mut self) {
        let _ = done(WITHOUT_BOB);
    }
}

/// The configuration the script made for the host `other`.
fn hosts() -> Res<String> {
    let all = fs::read_to_string(std::env::var("BZ_OTHER_SSH_CONFIG")?)?;
    let first = all.split("\nHost ").next().ok_or("no host")?;
    Ok(format!("{first}\n"))
}

/// The `ssh` processes that run for a line of messages, on both sides: ours, and the command there.
fn lines_left() -> Res<Vec<String>> {
    let mut lines = command_lines()?;
    lines.retain(|line| line.contains("remote mail"));
    Ok(lines)
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn agents_of_two_computers_write_to_each_other_once_the_human_connected_them() {
    bazhen_test_signal::require_sandbox().unwrap();
    let other = WithBob::start().unwrap();
    let mut here = Here::start("pc", &hosts().unwrap(), &other.id).unwrap();
    let ada = here
        .daemon
        .program(&["sh", "-c", "exec sleep 600"])
        .unwrap()
        .0;
    assert_eq!(here.shows("state").unwrap(), "");
    assert_eq!((here.presses("retry").unwrap(), here.ssh_ran()), (409, 0));

    assert_eq!(here.presses("connect").unwrap(), 204);
    here.waits_for(NOTICED, "state", "connected").unwrap();
    wait_until("bob to be known here", || {
        let listed = here.daemon.as_agent(&ada, &["agents", "--on", "mac"])?;
        Ok(listed.stdout.starts_with("bob  agent_"))
    })
    .unwrap();
    let arrived = here.writes(&ada, "hello").unwrap();
    assert_eq!(arrived, (Some(0), "is with bob on mac".to_owned()));
    done(&format!("echo {ada} > ~/write-to")).unwrap();
    wait_until("bob's own message", || {
        Ok(here.mail(&ada)?.as_deref() == Some("from there"))
    })
    .unwrap();

    // The other Bazhen stops and starts again: what was written meanwhile goes by itself.
    done("bazhen stop").unwrap();
    here.waits_for(NOTICED, "held", "not_running").unwrap();
    let (code, said) = here.writes(&ada, "meanwhile").unwrap();
    assert_eq!(code, Some(0), "{said}");
    assert!(said.starts_with("waits here: "), "{said}");
    done("bazhen start").unwrap();
    here.waits_for(TRIED, "state", "connected").unwrap();
    let waiting = "SELECT count(*) FROM away_sent WHERE state = 'waiting' AND id <> ?";
    wait_until("nothing to wait any more", || {
        Ok(here.daemon.store_row::<i64>(waiting, "")? == Some(0))
    })
    .unwrap();

    // Ours stops with the line up: it waits for no ssh, and leaves none.
    let stops = Instant::now();
    here.daemon.signal(Signal::TERM).unwrap();
    assert_eq!(here.daemon.ended().unwrap(), Some(0));
    assert!(
        stops.elapsed() < Duration::from_secs(5),
        "{:?}",
        stops.elapsed()
    );
    wait_within("ssh to end by itself", Duration::from_secs(20), || {
        Ok(lines_left()?.is_empty())
    })
    .unwrap_or_else(|err| panic!("{err}: {:?}", lines_left()));
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn settings_says_why_ssh_gets_nowhere_and_an_agent_is_told_in_bazhens_words() {
    bazhen_test_signal::require_sandbox().unwrap();
    let other = WithBob::start().unwrap();
    let hosts = hosts().unwrap();
    let here = Here::start("laptop", &hosts, &other.id).unwrap();
    let ada = here
        .daemon
        .program(&["sh", "-c", "exec sleep 600"])
        .unwrap()
        .0;
    here.presses("connect").unwrap();
    here.waits_for(NOTICED, "state", "connected").unwrap();
    done("bazhen stop").unwrap();
    here.waits_for(NOTICED, "held", "not_running").unwrap();
    let another = |setting: &str, value: &str| {
        let lines = hosts.lines().map(|line| {
            let is = line.trim_start().starts_with(&format!("{setting} "));
            if is {
                format!("  {setting} {value}")
            } else {
                line.to_owned()
            }
        });
        lines.collect::<Vec<_>>().join("\n") + "\n"
    };
    for (hosts, held, said) in [
        (
            another("IdentityFile", "/dev/null"),
            "not_let_in",
            "Permission denied",
        ),
        (
            another("UserKnownHostsFile", "/dev/null"),
            "host_unknown",
            "Host key verification failed.",
        ),
        (another("Port", "9"), "unreachable", "Connection refused"),
    ] {
        fs::write(here.daemon.home.join("ssh_config"), hosts).unwrap();
        assert_eq!(here.presses("retry").unwrap(), 204);
        here.waits_for(NOTICED, "held", held).unwrap();
        let shown = here.shows("said").unwrap();
        assert!(shown.contains(said), "{shown}");
        if held == "not_let_in" {
            let (code, said) = here.writes(&ada, "hello").unwrap();
            assert_eq!(code, Some(0), "{said}");
            let words = "waits here: ssh can't log in to mac, as none of its keys is let in there. \
                         Only the human can mend that.";
            assert_eq!(said, words);
        }
    }
    assert_eq!(here.presses("disconnect").unwrap(), 204);
    here.waits_for(NOTICED, "state", "").unwrap();
    let told = here.daemon.store_row::<String>(
        "SELECT body FROM mailbox WHERE agent_session_id = ? ORDER BY created_event_id DESC LIMIT 1",
        &ada,
    );
    let told = told.unwrap().unwrap();
    assert!(
        told.contains("was given up: the human turned messages with mac off."),
        "{told}"
    );
}

/// A way to the other computer's sshd that can carry nothing for a while, with nothing closed.
struct Relay {
    port: u16,
    frozen: Arc<AtomicBool>,
}

impl Relay {
    fn to(port: u16) -> Res<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let relay = Self {
            port: listener.local_addr()?.port(),
            frozen: Arc::default(),
        };
        let frozen = Arc::clone(&relay.frozen);
        std::thread::spawn(move || {
            for from in listener.incoming().flatten() {
                let Ok(to) = TcpStream::connect(("127.0.0.1", port)) else {
                    continue;
                };
                let ways = [(from.try_clone(), to.try_clone()), (Ok(to), Ok(from))];
                for (from, to) in ways {
                    let frozen = Arc::clone(&frozen);
                    std::thread::spawn(move || carry(&from?, &to?, &frozen));
                }
            }
        });
        Ok(relay)
    }
}

fn carry(mut from: &TcpStream, mut to: &TcpStream, frozen: &AtomicBool) -> io::Result<()> {
    let mut bytes = [0; 4096];
    loop {
        let read = io::Read::read(&mut from, &mut bytes)?;
        while frozen.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(50));
        }
        if read == 0 {
            return to.shutdown(Shutdown::Write);
        }
        io::Write::write_all(&mut to, bytes.get(..read).unwrap_or_default())?;
    }
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_line_that_carries_nothing_is_given_up_and_what_waits_goes_once_it_can() {
    bazhen_test_signal::require_sandbox().unwrap();
    let other = WithBob::start().unwrap();
    let relay = Relay::to(2222).unwrap();
    let hosts = hosts().unwrap().replace(
        "Port 2222",
        &format!("Port {}\n  HostKeyAlias [127.0.0.1]:2222", relay.port),
    );
    let here = Here::start("desk", &hosts, &other.id).unwrap();
    let ada = here
        .daemon
        .program(&["sh", "-c", "exec sleep 600"])
        .unwrap()
        .0;
    here.presses("connect").unwrap();
    here.waits_for(NOTICED, "state", "connected").unwrap();
    relay.frozen.store(true, Ordering::Relaxed);
    here.waits_for(NOTICED, "held", "unreachable").unwrap();
    let (code, said) = here.writes(&ada, "hello").unwrap();
    assert_eq!(code, Some(0), "{said}");
    assert!(said.starts_with("waits here: "), "{said}");
    relay.frozen.store(false, Ordering::Relaxed);
    here.waits_for(TRIED, "state", "connected").unwrap();
    let state = "SELECT state FROM away_sent WHERE from_agent_id = ?";
    wait_until("the message to arrive", || {
        let state = here.daemon.store_row::<String>(state, &ada)?;
        Ok(state.is_some_and(|state| state != "waiting"))
    })
    .unwrap();
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn another_bazhen_than_the_one_the_human_turned_on_is_refused_as_it_answers() {
    bazhen_test_signal::require_sandbox().unwrap();
    let other = WithBob::start().unwrap();
    let here = Here::start("studio", &hosts().unwrap(), &other.id).unwrap();
    let ada = here
        .daemon
        .program(&["sh", "-c", "exec sleep 600"])
        .unwrap()
        .0;
    let gone = HostId::parse("host_01900000000070008000000000000009").unwrap();
    assert_eq!(here.presses_for(&gone, "connect").unwrap(), 204);
    here.waits_for(NOTICED, "held", "another_computer").unwrap();
    let (code, said) = here.writes(&ada, "for the one before").unwrap();
    assert_eq!(code, Some(1), "{said}");
    assert_eq!(here.presses_for(&gone, "disconnect").unwrap(), 204);
    assert_eq!(here.presses("connect").unwrap(), 204);
    here.waits_for(NOTICED, "state", "connected").unwrap();
}
