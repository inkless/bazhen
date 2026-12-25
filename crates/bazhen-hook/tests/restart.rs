//! A permission request whose daemon goes away before its answer is whole: each hook client, the
//! binary and the `sh` + `curl` script, asks the next daemon, and prints that one's answer alone.

use std::error::Error;
use std::fs;
use std::io::{Read as _, Write as _};
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

type Result<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

const BINARY: &str = env!("CARGO_BIN_EXE_bazhen-hook");
const SCRIPT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/bazhen-hook.sh");
/// Far past what either client takes, so a client that hangs fails the test rather than the run.
const DEADLINE: Duration = Duration::from_secs(20);

fn reply(answer: &str) -> String {
    let length = answer.len();
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/vnd.bazhen.hook-reply\r\n\
         Bazhen-Exit-Code: 0\r\nBazhen-Offered: \r\nBazhen-Stdout-Bytes: {length}\r\n\
         Content-Length: {length}\r\n\r\n{answer}"
    )
}

/// Reads a whole request, so closing the connection resets nothing.
fn read_request(conn: &mut UnixStream) -> Result<()> {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        let mut byte = [0];
        conn.read_exact(&mut byte)?;
        head.extend_from_slice(&byte);
    }
    let length = String::from_utf8(head)?
        .to_ascii_lowercase()
        .split("\r\n")
        .find_map(|line| line.strip_prefix("content-length:").map(str::to_owned))
        .ok_or("a request without Content-Length")?
        .trim()
        .parse()?;
    conn.read_exact(&mut vec![0; length])?;
    Ok(())
}

/// A directory of the test's own, removed however the test ends.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// What `client PermissionRequest` prints when its first request is dropped unanswered, its second
/// gets an "allow" cut one byte short, its third one cut inside its head, its fourth a 503 and its
/// fifth a whole "deny".
fn printed(client: &str, name: &str) -> Result<String> {
    // Under /tmp: a socket path must fit in about 104 bytes.
    let dir = Scratch(PathBuf::from(format!(
        "/tmp/bz-hook-restart-{}-{name}",
        std::process::id()
    )));
    fs::create_dir_all(&dir.0)?;
    let socket = dir.0.join("bazhen.sock");
    let listener = UnixListener::bind(&socket)?;
    let mut cut = reply("allow");
    cut.pop();
    let late = "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\n\r\n".to_owned();
    let headless = "HTTP/1.1 200 OK\r\nContent-Type: application/vnd".to_owned();
    let answers = [String::new(), cut, headless, late, reply("deny")];
    // Left blocked in accept when a client stops asking, which ends with the test's process.
    thread::spawn(move || -> Result<()> {
        for answer in answers {
            let (mut conn, _) = listener.accept()?;
            read_request(&mut conn)?;
            conn.write_all(answer.as_bytes())?;
        }
        Ok(())
    });

    let mut child = Command::new(client)
        .arg("PermissionRequest")
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("BAZHEN_AGENT_ID", "agent_restart")
        .env("BAZHEN_SOCKET", &socket)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        // A group of its own, so a client still running at the deadline is stopped with its curl.
        .process_group(0)
        .spawn()?;
    child.stdin.take().ok_or("no stdin")?.write_all(b"{}")?;
    if !bazhen_test_signal::ended_within(&child, DEADLINE)? {
        // Unreaped, so it still leads its group. TERM, which the script traps to remove its own
        // temporary directory.
        let stopped =
            bazhen_test_signal::signal_group(child.id(), bazhen_test_signal::Signal::TERM);
        return Err(format!(
            "{client} was still running after {DEADLINE:?}; stopping it: {stopped:?}"
        )
        .into());
    }
    Ok(String::from_utf8(child.wait_with_output()?.stdout)?)
}

#[test]
fn both_clients_print_the_next_daemons_answer_and_nothing_of_one_cut_short() -> Result<()> {
    let printed = [printed(BINARY, "binary")?, printed(SCRIPT, "script")?];
    assert_eq!(printed, ["deny", "deny"]);
    Ok(())
}
