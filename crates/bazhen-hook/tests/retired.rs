//! The subcommands an earlier Bazhen's tmux server ran, run as it would, inside an agent's
//! environment, against a stub daemon that answers every hook at once and counts them.

use std::fs;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

const BINARY: &str = env!("CARGO_BIN_EXE_bazhen-hook");
const SCRIPT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/bazhen-hook.sh");
/// A hook reply that says to exit 0, as one the daemon gives an event it takes.
const TAKEN: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Type: application/vnd.bazhen.hook-reply\r\n\
    Bazhen-Exit-Code: 0\r\nBazhen-Offered: \r\nBazhen-Stdout-Bytes: 0\r\nContent-Length: 0\r\n\r\n";

/// A directory of the test's own, removed however the test ends.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Reads one request and answers it `TAKEN`; a read that stalls ends it.
fn answer(conn: &UnixStream) -> std::io::Result<()> {
    conn.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut reader = BufReader::new(conn.try_clone()?);
    let mut length = 0;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line)?;
        if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            length = value.trim().parse().unwrap_or(0);
        }
        if line == "\r\n" || line.is_empty() {
            break;
        }
    }
    reader.read_exact(&mut vec![0; length])?;
    let mut conn = conn;
    conn.write_all(TAKEN)
}

#[test]
fn refuses_the_subcommands_tmux_ran_asking_the_daemon_nothing() {
    // Under /tmp: a socket path must fit in about 104 bytes.
    let dir = Scratch(PathBuf::from(format!(
        "/tmp/bz-hook-retired-{}",
        std::process::id()
    )));
    fs::create_dir_all(&dir.0).unwrap();
    let socket = dir.0.join("bazhen.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let asked = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&asked);
    thread::spawn(move || {
        for conn in listener.incoming().flatten() {
            counted.fetch_add(1, Ordering::SeqCst);
            let _ = answer(&conn);
        }
    });
    for (client, args) in [BINARY, SCRIPT].into_iter().flat_map(|client| {
        [
            &["pane-title", "/tmp/s", "%1"][..],
            &["pane-ready", "/dev/null", "1"][..],
        ]
        .map(|args| (client, args))
    }) {
        let status = Command::new(client)
            .args(args)
            .env("BAZHEN_AGENT_ID", "agent_1")
            .env("BAZHEN_SOCKET", &socket)
            .stdin(Stdio::null())
            .status()
            .unwrap();
        assert_eq!(
            (status.code(), asked.load(Ordering::SeqCst)),
            (Some(1), 0),
            "{client} {args:?}"
        );
    }
}
