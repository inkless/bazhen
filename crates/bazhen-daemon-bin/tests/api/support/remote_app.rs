//! `bazhen remote app` as the desktop app on another computer runs it: its line written to the
//! command's input, and the lines the command answers with.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;

use bazhen_protocol::remote::{REMOTE_PREFIX, RemoteGreeting, RemoteLine, RemoteRefusal};

use super::{BOUND, Res};

/// A running command, and every line it has printed.
#[derive(Debug)]
pub(crate) struct RemoteApp {
    child: Child,
    input: Option<ChildStdin>,
    lines: Receiver<String>,
    said: Receiver<String>,
    id: String,
    /// The passes it was given, oldest first.
    pub(crate) passes: Vec<String>,
}

/// An app's id that no other test's is.
pub(crate) fn fresh_id() -> Res<String> {
    let mut bytes = [0; 16];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(format!("{:032x}", u128::from_ne_bytes(bytes)))
}

impl RemoteApp {
    /// Runs `command` for the app `id`, which has said nothing yet.
    pub(crate) fn start(mut command: Command, id: &str) -> Res<Self> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let printed = BufReader::new(child.stdout.take().ok_or("no stdout")?);
        let mut errors = child.stderr.take().ok_or("no stderr")?;
        let (line, lines) = mpsc::channel();
        thread::spawn(move || {
            for printed in printed.lines().map_while(Result::ok) {
                if line.send(printed).is_err() {
                    return;
                }
            }
        });
        let (say, said) = mpsc::channel();
        thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = errors.read_to_end(&mut bytes);
            let _ = say.send(String::from_utf8_lossy(&bytes).into_owned());
        });
        Ok(Self {
            input: child.stdin.take(),
            child,
            lines,
            said,
            id: id.to_owned(),
            passes: Vec::new(),
        })
    }

    /// Asks for a pass.
    pub(crate) fn ask(&mut self) -> Res<()> {
        let line = format!("{{\"v\":1,\"id\":\"{}\",\"name\":\"PC\"}}\n", self.id);
        let input = self.input.as_mut().ok_or("its input is closed")?;
        input.write_all(line.as_bytes())?;
        Ok(())
    }

    /// The next line that is the command's, past what a shell's startup files print.
    fn next(&mut self) -> Res<RemoteLine> {
        loop {
            let line = self
                .lines
                .recv_timeout(BOUND)
                .map_err(|e| format!("bazhen remote app printed no line: {e}"))?;
            if let Some(json) = line.strip_prefix(REMOTE_PREFIX) {
                return Ok(serde_json::from_str(json)?);
            }
        }
    }

    pub(crate) fn greeting(&mut self) -> Res<RemoteGreeting> {
        let line = self.next()?;
        let refused = line.refused;
        line.greeting
            .ok_or_else(|| format!("no greeting: {refused:?}").into())
    }

    /// The next pass, as a request's `authorization` says it.
    pub(crate) fn pass(&mut self) -> Res<String> {
        let line = self.next()?;
        // Said without the line, which could hold one.
        let given = line.pass.ok_or("a line that isn't a pass")?;
        self.passes.push(given.pass.clone());
        Ok(format!("Bearer {}", given.pass))
    }

    pub(crate) fn refusal(&mut self) -> Res<RemoteRefusal> {
        let line = self.next()?;
        line.refused
            .ok_or_else(|| "a line that refuses nothing".into())
    }

    /// The child, for a test that ends or stops it.
    #[cfg(target_os = "linux")]
    pub(crate) fn pid(&self) -> u32 {
        self.child.id()
    }

    /// Closes its input: its exit code, and what it said on stderr.
    pub(crate) fn hang_up(&mut self) -> Res<(Option<i32>, String)> {
        self.input = None;
        self.ended()
    }

    /// Waits for it to end with its input open: its exit code, and what it said on stderr.
    pub(crate) fn ended(&mut self) -> Res<(Option<i32>, String)> {
        let status = bazhen_test_signal::end_within(&mut self.child, BOUND)?
            .ok_or("bazhen remote app ran on")?;
        let said = self.said.recv_timeout(BOUND)?;
        Ok((status.code(), said))
    }
}

impl Drop for RemoteApp {
    fn drop(&mut self) {
        self.input = None;
        let _ = bazhen_test_signal::end_within(&mut self.child, BOUND);
    }
}
