//! What reaches the daemon over a real ssh on a Mac, where sshd's own process can be read: a browser
//! through `ssh -L`, a forward to the socket, and a command. `tests/computers/mac-sshd.sh` starts
//! the sshd, as root, on the runner.

use std::process::{Child, Command, Stdio};

use bazhen_daemon::testing::Browser;
use bazhen_protocol::notices::{PairRequest, PairingCodeResponse, PassResponse};
use bazhen_test_signal::Signal;
use bazhen_testkit::port;

use crate::support::{BOUND, Daemon, Ran, Reply, Res, Via, ran, request, wait_until};

/// `ssh` to the sshd the script started, with `options` before the host.
fn ssh(options: &[&str]) -> Res<Command> {
    let config = std::env::var("BZ_SSH_CONFIG")
        .map_err(|_| "no sshd to reach: run tests/computers/mac-sshd.sh on a runner first")?;
    let mut command = Command::new("ssh");
    command.args(["-F", &config]).args(options).arg("here");
    Ok(command)
}

/// Runs `line` in a login's shell to its end.
fn over_ssh(line: &str) -> Res<Ran> {
    ran(ssh(&[])?.arg(line), BOUND, line)
}

/// `ssh -L` from a port of its own to `target`, for as long as this is held.
struct Forward {
    ssh: Child,
    via: Via,
}

impl Forward {
    fn to(target: &str) -> Res<Self> {
        let [here] = port::free()?;
        let forward = format!("127.0.0.1:{here}:{target}");
        let ssh = ssh(&["-N", "-o", "ExitOnForwardFailure=yes", "-L", &forward])?
            .stdin(Stdio::null())
            .spawn()?;
        let via = Via::Tcp(here);
        let forward = Self { ssh, via };
        wait_until("the forward to listen", || {
            Ok(forward.via.connect().is_ok())
        })?;
        Ok(forward)
    }

    /// `method path` from the page at `origin`, which names the daemon's own port, as where the two
    /// ports of a forward are the same.
    fn page(
        &self,
        origin: &str,
        method: &str,
        path: &str,
        more: &[(&str, &str)],
        body: &[u8],
    ) -> Res<Reply> {
        let host = origin.trim_start_matches("http://");
        let headers = [&[("Host", host), ("Origin", origin)], more].concat();
        request(&self.via, method, path, &headers, body)
    }

    /// `POST path`, with a proof of `browser`'s key.
    fn proving(&self, origin: &str, browser: &Browser, path: &str, body: &[u8]) -> Res<Reply> {
        let asked = self.page(origin, "POST", "/v1/pass/challenge", &[], b"")?;
        let nonce = asked.header("dpop-nonce").ok_or("no nonce was given")?;
        let proof = browser.proof(&format!("{origin}{path}"), nonce)?;
        self.page(origin, "POST", path, &[("dpop", &proof)], body)
    }
}

impl Drop for Forward {
    fn drop(&mut self) {
        let _ = bazhen_test_signal::signal(self.ssh.id(), Signal::TERM);
        let _ = bazhen_test_signal::end_within(&mut self.ssh, BOUND);
    }
}

/// `pid`'s parent, uid and program, as `ps` shows them.
fn process(pid: &str) -> Res<(String, u32, String)> {
    let ps = Command::new("ps")
        .args(["-o", "ppid=,uid=,comm=", "-p", pid])
        .output()?;
    let shown = String::from_utf8(ps.stdout)?;
    let mut words = shown.split_whitespace();
    let mut next = || words.next().ok_or_else(|| format!("ps shows no pid {pid}"));
    let (parent, uid) = (next()?.to_owned(), next()?.parse()?);
    Ok((parent, uid, words.collect::<Vec<_>>().join(" ")))
}

/// The pid the daemon's log says a refused caller had, once the log, which is copied here as the
/// daemon writes it, says so.
fn refused_pid(daemon: &Daemon) -> Res<String> {
    let mut pid = String::new();
    wait_until("the log to name the caller refused", || {
        if let Some((_, after)) = daemon.log().rsplit_once("(the caller: pid ")
            && let Some((digits, _)) = after.split_once(')')
        {
            digits.clone_into(&mut pid);
        }
        Ok(!pid.is_empty())
    })?;
    Ok(pid)
}

/// The caller refused is sshd's own process, which runs as the user, under root's.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn asks_a_browser_through_ssh_to_pair_once_and_a_browser_on_this_computer_for_nothing() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let origin = daemon.url();
    let target = origin.trim_start_matches("http://");
    let forward = Forward::to(target).unwrap();
    let state = |more: &[(&str, &str)]| {
        forward
            .page(&origin, "GET", "/v1/state", more, b"")
            .unwrap()
            .status
    };
    assert_eq!(
        [
            state(&[]),
            daemon
                .browser("GET", "/v1/state", &[], None::<&()>)
                .unwrap()
                .status
        ],
        [401, 200],
        "{}",
        daemon.log()
    );

    let caller = refused_pid(&daemon).unwrap();
    let (parent, uid, program) = process(&caller).unwrap();
    let (_, parents_uid, parents_program) = process(&parent).unwrap();
    assert!(
        program.contains("sshd") && parents_program.contains("sshd"),
        "{program} under {parents_program}"
    );
    assert_eq!(
        (uid, parents_uid),
        (rustix::process::geteuid().as_raw(), 0),
        "{program} under {parents_program}"
    );

    let browser = Browser::try_new().unwrap();
    let code: PairingCodeResponse = daemon
        .call("POST", "/v1/pairing/codes", None::<&()>)
        .unwrap()
        .json()
        .unwrap();
    let asked = serde_json::to_vec(&PairRequest {
        code: code.code,
        name: Some("iPad".to_owned()),
    })
    .unwrap();
    let paired = forward
        .proving(&origin, &browser, "/v1/pairing", &asked)
        .unwrap();
    assert_eq!(paired.status, 200, "{}", paired.text());
    let given = forward.proving(&origin, &browser, "/v1/pass", b"").unwrap();
    let pass = format!("Bearer {}", given.json::<PassResponse>().unwrap().pass);
    assert_eq!([state(&[("authorization", &pass)]), state(&[])], [200, 401]);
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn takes_a_command_over_ssh_for_the_humans_and_refuses_a_forward_to_the_socket() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let code = over_ssh(&daemon.cli_line(&["devices", "pair"])).unwrap();
    assert!(
        code.code == Some(0) && code.stdout.contains("pairing code: "),
        "{code:?}"
    );
    let state = format!(
        "curl --silent --output /dev/null --write-out '%{{http_code}}' {}/v1/state",
        daemon.url()
    );
    let read = over_ssh(&state).unwrap();
    assert_eq!((read.code, &*read.stdout), (Some(0), "200"), "{read:?}");

    let forward = Forward::to(&daemon.socket().display().to_string()).unwrap();
    let refused = request(&forward.via, "GET", "/v1/state", &[], b"").unwrap();
    assert_eq!(refused.status, 403, "{}", refused.text());
    assert!(
        refused.text().contains("sshd itself calls"),
        "{}",
        refused.text()
    );
}
