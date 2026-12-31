use crate::testing::Made as _;
use std::io::{Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

use bazhen_protocol::latest::{LATEST_MAX_BYTES, Unusable};

use super::*;
use crate::testing::{TempDir, runtime};

/// A server on this computer in GitHub's place, which keeps each request it got.
pub(crate) struct StandIn {
    port: u16,
    got: Arc<Mutex<Vec<String>>>,
}

impl StandIn {
    /// One that gives each request, by its path, to `answers`, with the connection to answer on.
    pub(crate) fn with(answers: impl Fn(&str, &mut TcpStream) + Send + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let got = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&got);
        // It ends with the test's process.
        std::thread::spawn(move || {
            for connection in listener.incoming() {
                let mut connection = connection.unwrap();
                let mut head = Vec::new();
                let mut byte = [0];
                while !head.ends_with(b"\r\n\r\n") && connection.read(&mut byte).unwrap() == 1 {
                    head.extend(byte);
                }
                let head = String::from_utf8(head).unwrap();
                let path = head.split(' ').nth(1).unwrap_or_default().to_owned();
                kept.lock().unwrap().push(head);
                answers(&path, &mut connection);
            }
        });
        Self { port, got }
    }

    /// One that answers each request with `status`, `headers`, each on a line, and `body`.
    pub(crate) fn answering(status: u16, headers: &str, body: &str) -> Self {
        let answer = whole(status, headers, body);
        Self::with(move |_, connection| send(connection, &answer))
    }

    /// Where a daemon asks this server.
    pub(crate) fn source(&self) -> Source {
        Source::here(self.port, Duration::from_secs(1))
    }

    /// The same, waiting far longer for its answer.
    pub(crate) fn patient(&self) -> Source {
        Source::here(self.port, Duration::from_mins(5))
    }

    pub(crate) fn got(&self) -> Vec<String> {
        self.got.lock().unwrap().clone()
    }
}

pub(crate) fn whole(status: u16, headers: &str, body: &str) -> String {
    let length = body.len();
    format!(
        "HTTP/1.1 {status} It\r\n{headers}Content-Length: {length}\r\nConnection: close\r\n\r\n{body}"
    )
}

/// What the other end does with it is the other end's: a curl that has enough hangs up.
pub(crate) fn send(connection: &mut TcpStream, answer: &str) {
    let _ = connection.write_all(answer.as_bytes());
}

/// `latest.json` of `version`.
pub(crate) fn file(version: &str) -> String {
    format!(r#"{{"version":"{version}","date":"2027-02-14","news":["One press."],"holder":"1.0"}}"#)
}

/// What runs the curl of this computer.
pub(crate) fn commands() -> Commands {
    given(&[("PATH", "/usr/bin:/bin")])
}

fn given(env: &[(&str, &str)]) -> Commands {
    let env = env.iter().map(|(name, value)| (name.into(), value.into()));
    Commands::new(env.collect())
}

fn ask(source: &Source, commands: &Commands) -> Result<Latest, Unheard> {
    runtime().block_on(super::ask(source, commands))
}

/// What becomes of a look that `stand_in` answers.
fn asked(stand_in: &StandIn) -> Result<String, Unheard> {
    ask(&stand_in.source(), &commands()).map(|latest| latest.version)
}

/// `home` with a program `curl` in it that does `script`, and the path to it.
fn with_curl(home: &TempDir, script: &str) {
    use std::os::unix::fs::PermissionsExt as _;
    let curl = home.path().join("curl");
    std::fs::write(&curl, format!("#!/bin/sh\n{script}\n")).unwrap();
    std::fs::set_permissions(&curl, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn asks_with_the_address_its_host_and_a_plain_agent_and_nothing_else() {
    let stand_in = StandIn::answering(200, "", &file("0.3.0"));
    let home = TempDir::new("ask-request");
    let own = "header = \"X-Own: 1\"\nuser-agent = \"me\"\ncookie = \"a=b\"\n";
    std::fs::write(home.path().join(".curlrc"), own).unwrap();
    let at = home.path().to_str().unwrap();
    let commands = given(&[("PATH", "/usr/bin:/bin"), ("HOME", at), ("CURL_HOME", at)]);
    let read = ask(&stand_in.source(), &commands).map(|latest| latest.version);
    assert_eq!(read, Ok("0.3.0".to_owned()));
    let port = stand_in.port;
    let request = format!(
        "GET /latest/download/latest.json HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUser-Agent: Bazhen\r\n\r\n"
    );
    assert_eq!(stand_in.got(), [request]);
}

#[test]
fn gives_curl_the_persons_environment_but_what_has_it_write_a_file() {
    let home = TempDir::new("ask-environment");
    with_curl(&home, "/usr/bin/env > \"$HOME/given\"; exit 6");
    let at = home.path().to_str().unwrap();
    let commands = given(&[
        ("PATH", at),
        ("HOME", at),
        ("https_proxy", "http://proxy.example:3128"),
        ("SSL_CERT_FILE", "/own/ca.pem"),
        ("SSLKEYLOGFILE", "/own/keys"),
        ("QLOGDIR", "/own/logs"),
    ]);
    assert_eq!(
        ask(&Source::github(), &commands),
        Err(Unheard::NotReached(6))
    );
    let given = std::fs::read_to_string(home.path().join("given")).unwrap();
    let named = |name: &str| given.lines().any(|line| line.starts_with(name));
    assert_eq!(
        [
            "https_proxy=",
            "SSL_CERT_FILE=",
            "SSLKEYLOGFILE=",
            "QLOGDIR="
        ]
        .map(named),
        [true, true, false, false],
        "{given}"
    );
}

#[test]
fn says_in_its_own_words_why_it_heard_nothing() {
    let page = "x".repeat(LATEST_MAX_BYTES + 1);
    let cases = [
        (
            StandIn::answering(404, "", "Not Found"),
            "GitHub doesn't have the file",
        ),
        (
            StandIn::answering(404, "", &page),
            "GitHub doesn't have the file",
        ),
        (
            StandIn::answering(503, "", &page),
            "GitHub answered with the status 503",
        ),
        (StandIn::answering(200, "", &page), "the file is too big"),
        (
            StandIn::answering(200, "", "<html>"),
            "the file isn't one this Bazhen can read",
        ),
        (
            StandIn::answering(200, "", &file("0.3")),
            "the file names no version this Bazhen can read",
        ),
        (
            // It hangs up before it says anything.
            StandIn::with(|_, _| ()),
            "GitHub couldn't be reached (curl's error 52)",
        ),
        (
            StandIn::with(|_, connection| {
                send(
                    connection,
                    "HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n{",
                );
                let _ = connection.read(&mut [0]);
            }),
            "it took too long",
        ),
    ];
    for (stand_in, why) in cases {
        let said = asked(&stand_in).map_err(|failed| failed.to_string());
        assert_eq!(said, Err(why.to_owned()));
        assert_eq!(stand_in.got().len(), 1, "{why}: asked once");
    }
}

#[test]
fn stops_reading_an_answer_that_never_ends() {
    let endless = StandIn::with(|_, connection| {
        send(connection, "HTTP/1.1 200 OK\r\n\r\n");
        while connection.write_all(&[b' '; 1024]).is_ok() {}
    });
    let said = asked(&endless);
    // By its size, or by the time where curl is too old for that.
    assert!(
        matches!(
            said,
            Err(Unheard::Unusable(Unusable::TooBig) | Unheard::TooSlow)
        ),
        "{said:?}"
    );
}

#[test]
fn says_that_there_is_no_curl() {
    let empty = TempDir::new("ask-no-curl");
    let commands = given(&[("PATH", empty.path().to_str().unwrap())]);
    assert_eq!(ask(&Source::github(), &commands), Err(Unheard::NoCurl));
}

/// A server that sends each request on `times` times, then gives the file.
fn sending_on(times: usize) -> StandIn {
    StandIn::with(move |path, connection| {
        let at: usize = path
            .strip_prefix("/sent-")
            .map_or(0, |n| n.parse().unwrap());
        send(
            connection,
            &if at < times {
                whole(302, &format!("Location: /sent-{}\r\n", at + 1), "")
            } else {
                whole(200, "", &file("0.3.0"))
            },
        );
    })
}

#[test]
fn is_sent_on_three_times_and_no_more() {
    let [three, four] = [3, 4].map(sending_on);
    assert_eq!(
        [asked(&three), asked(&four)],
        [Ok("0.3.0".to_owned()), Err(Unheard::SentOnTooOften)]
    );
    assert_eq!([three.got().len(), four.got().len()], [4, 4]);
}
