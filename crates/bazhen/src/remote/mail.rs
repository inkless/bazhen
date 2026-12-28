//! `bazhen remote mail`: what another computer's Bazhen runs here over the person's own ssh, so that
//! the agents of both can write to each other. It is a pipe between its input, its output and the
//! daemon's end of that line: it changes nothing that passes, and reads none of it but for its
//! length. The lines are `bazhen_protocol::away`'s, those printed with `REMOTE_PREFIX` before them.
//!
//! It ends as either side does, and tries nothing again: whoever dialled does. An ssh key held to
//! this one command may run it, as nothing it carries opens anything here.

use std::io::{self, BufRead as _, BufReader, ErrorKind, Read};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use bazhen_protocol::away::{MAIL_LINE_MAX_BYTES, MailLine};
use bazhen_protocol::remote::{REMOTE_PREFIX, RemoteRefusal};
use rustix::event::{PollFd, PollFlags, poll};
use rustix::io::Errno;
use rustix::termios::isatty;
use tungstenite::{Message, WebSocket};

use super::{
    COMPUTER, Ending, LAST_WORDS, NOT_RUNNING, Refusal, called, hand, not_opened, nudge,
    would_block,
};
use crate::Exit;
use crate::call::{CALL, Daemon, NotOpened};
use crate::events::{Woke, ready};
use crate::out::Out;

/// The daemon's end of the line.
const LINE: &str = "/v1/computers/line";
/// How long the input may say nothing: whoever dialled says every 15 s that it is there.
const SILENT_FOR: Duration = Duration::from_secs(45);
/// The most lines of the daemon's printed before the input's are looked at again.
const PRINTED_AT_ONCE: usize = 64;

const TERMINAL: &str = "bazhen remote mail carries agents' messages, so it runs for another \
     computer's Bazhen alone, never in a terminal.";
const TOO_LONG: &str = "A line to Bazhen on {computer} is longer than a message can be.";
const NOT_TEXT: &str = "A line to Bazhen on {computer} isn't text.";

/// What the input said, as the thread that reads it hands it on.
enum Heard {
    Line(String),
    Refused(Refusal),
}

pub(crate) fn run(daemon: &Daemon, out: &mut Out) -> Exit {
    if isatty(io::stdin()) || isatty(io::stdout()) {
        return refuse(&Refusal::new("terminal", TERMINAL), out);
    }
    match opened(daemon).and_then(pipe) {
        Ok(exit) => exit,
        Err(refusal) => refuse(&refusal, out),
    }
}

fn opened(daemon: &Daemon) -> Result<WebSocket<UnixStream>, Refusal> {
    let ws = daemon.open(LINE, CALL).map_err(|failed| match failed {
        NotOpened::Unanswered => Refusal {
            exit: Exit::NotRunning,
            ..Refusal::new("not_running", NOT_RUNNING)
        },
        NotOpened::Unsendable(why) => Refusal::new("failed", why),
        NotOpened::Refused { status, said } => not_opened(status, said),
    })?;
    ws.get_ref().set_nonblocking(true).map_err(failed)?;
    Ok(ws)
}

fn failed(err: impl std::fmt::Display) -> Refusal {
    Refusal::new("failed", err.to_string())
}

/// Says `refusal` as the last line.
fn refuse(refusal: &Refusal, out: &mut Out) -> Exit {
    let line = MailLine {
        refused: Some(RemoteRefusal {
            code: refusal.code.to_owned(),
            message: refusal.message.replace(COMPUTER, &called(None)),
        }),
        ..MailLine::new()
    };
    // A refusal that can't be written leaves its exit code.
    if let Ok(json) = serde_json::to_string(&line) {
        out.line(&format!("{REMOTE_PREFIX}{json}"));
    }
    refusal.exit
}

/// Passes lines both ways until either side ends.
fn pipe(ws: WebSocket<UnixStream>) -> Result<Exit, Refusal> {
    // The process ends as this returns, so what reads the input goes on a copy of its own.
    let input = io::stdin().as_fd().try_clone_to_owned().map_err(failed)?;
    let (ending, end) = Ending::new();
    let (tell, told) = mpsc::channel();
    let (wake, woken) = nudge().map_err(failed)?;
    woken.set_nonblocking(true).map_err(failed)?;
    let heard = Arc::clone(&ending);
    let reading = thread::Builder::new().spawn(move || {
        listen(std::fs::File::from(input), SILENT_FOR, &tell, &wake);
        drop((tell, wake));
        // What was read goes to the daemon first, but one that takes nothing doesn't keep this.
        thread::sleep(LAST_WORDS);
        heard.done();
    });
    let talking = thread::Builder::new().spawn(move || {
        let mut out = Out::default();
        match talk(ws, &told, &woken, &mut out) {
            Ok(()) => ending.done(),
            Err(refusal) => ending.refused(refusal.exit, || {
                refuse(&refusal, &mut out);
            }),
        }
    });
    reading.and(talking).map_err(failed)?;
    Ok(end.recv().unwrap_or(Exit::Failed))
}

/// Hands on each line of `input`, with a byte on `wake`, until it ends, says nothing for
/// `silent_for`, or says what is no line, which is the last thing told. However far behind the
/// daemon is, the input is read, so that its end is seen: the other side says only so much before
/// it is answered.
fn listen(input: impl Read + AsFd, silent_for: Duration, tell: &Sender<Heard>, wake: &UnixStream) {
    let mut input = BufReader::with_capacity(64 * 1024, input);
    loop {
        let (heard, last) = match line(&mut input, silent_for) {
            Ok(Some(line)) => (Heard::Line(line), false),
            Ok(None) => return,
            Err(refusal) => (Heard::Refused(refusal), true),
        };
        if !hand(heard, tell, wake) || last {
            return;
        }
    }
}

/// The next line of `input`, without its end; none once it ended or was silent. One cut short by
/// the end is no line.
fn line(
    input: &mut BufReader<impl Read + AsFd>,
    silent_for: Duration,
) -> Result<Option<String>, Refusal> {
    let mut line = Vec::new();
    loop {
        if input.buffer().is_empty() {
            let until = Instant::now() + silent_for;
            match ready(None, Some(input.get_ref().as_fd()), Some(until)) {
                Ok(Woke::Stop | Woke::Stream) => {}
                Ok(Woke::Time) | Err(_) => return Ok(None),
            }
        }
        let held = match input.fill_buf() {
            Ok([]) => return Ok(None),
            Ok(held) => held,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(_) => return Ok(None),
        };
        let end = held.iter().position(|byte| *byte == b'\n');
        let (said, _) = held.split_at(end.unwrap_or(held.len()));
        line.extend_from_slice(said);
        let taken = said.len() + usize::from(end.is_some());
        input.consume(taken);
        if line.len() > MAIL_LINE_MAX_BYTES {
            return Err(Refusal::new("bad_line", TOO_LONG));
        }
        if end.is_some() {
            let line = String::from_utf8(line);
            return line
                .map(Some)
                .map_err(|_| Refusal::new("bad_line", NOT_TEXT));
        }
    }
}

/// Passes on what the daemon says and what `told` says, until either has no more.
fn talk(
    mut ws: WebSocket<UnixStream>,
    told: &Receiver<Heard>,
    mut woken: &UnixStream,
    out: &mut Out,
) -> Result<(), Refusal> {
    loop {
        // What came with the handshake's answer waits in tungstenite, not on the socket: it is read
        // before the socket is waited on.
        let mut printed = 0;
        while printed < PRINTED_AT_ONCE {
            match ws.read() {
                Ok(Message::Text(line)) => {
                    out.line(&format!("{REMOTE_PREFIX}{}", line.as_str()));
                    printed += 1;
                }
                Ok(Message::Close(_)) => return Ok(()),
                Ok(_) => {}
                Err(e) if would_block(&e) => break,
                Err(_) => return Ok(()),
            }
        }
        if out.closed() {
            return Ok(());
        }
        let mut unsent = match ws.flush() {
            Ok(()) => false,
            Err(e) if would_block(&e) => true,
            Err(_) => return Ok(()),
        };
        while !unsent {
            match told.try_recv() {
                Ok(Heard::Line(line)) => match ws.send(Message::text(line)) {
                    Ok(()) => {}
                    Err(e) if would_block(&e) => unsent = true,
                    Err(_) => return Ok(()),
                },
                Ok(Heard::Refused(refusal)) => return Err(refusal),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return Ok(()),
            }
        }
        if printed < PRINTED_AT_ONCE {
            wait(ws.get_ref(), woken, unsent).map_err(failed)?;
            let mut wakes = [0; 64];
            // One that finds nothing found the socket ready instead.
            let _ = woken.read(&mut wakes);
        }
    }
}

/// Waits until `ws` has something to read, or takes more where some is `unsent`; else until more is
/// told too.
fn wait(ws: &UnixStream, woken: &UnixStream, unsent: bool) -> Result<(), Errno> {
    let mut fds = if unsent {
        vec![PollFd::new(ws, PollFlags::IN | PollFlags::OUT)]
    } else {
        vec![
            PollFd::new(ws, PollFlags::IN),
            PollFd::new(woken, PollFlags::IN),
        ]
    };
    loop {
        match poll(&mut fds, None) {
            Ok(_) => return Ok(()),
            Err(Errno::INTR) => {}
            Err(e) => return Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use super::*;

    /// What is told of an input that says `said`, then ends unless it is `held` open.
    fn told(said: &[u8], held: bool) -> Vec<Result<String, &'static str>> {
        let (mut says, input) = UnixStream::pair().unwrap();
        let said = said.to_vec();
        let writing = thread::spawn(move || {
            // One that stops reading at a line too long lets go of the rest.
            let _ = says.write_all(&said);
            held.then_some(says)
        });
        let (tell, told) = mpsc::channel();
        let (wake, _woken) = nudge().unwrap();
        listen(input, Duration::from_millis(100), &tell, &wake);
        drop((tell, writing.join()));
        told.iter()
            .map(|heard| match heard {
                Heard::Line(line) => Ok(line),
                Heard::Refused(refusal) => Err(refusal.code),
            })
            .collect()
    }

    #[test]
    fn hands_on_each_whole_line_as_it_is_and_none_cut_short_by_the_end() {
        let lines = "{\"v\":1}\n\n  not json \u{e9}\r\n{\"v\"";
        let whole = ["{\"v\":1}", "", "  not json \u{e9}\r"].map(|line| Ok(line.to_owned()));
        assert_eq!(told(lines.as_bytes(), false), whole);
    }

    #[test]
    fn ends_with_an_input_that_is_open_and_says_nothing_more() {
        let started = Instant::now();
        assert_eq!(told(b"a\n", true), [Ok("a".to_owned())]);
        assert!(started.elapsed() >= Duration::from_millis(100));
    }

    #[test]
    fn takes_a_line_as_long_as_one_may_be_and_refuses_one_longer_or_no_text_as_the_last() {
        let most = "a".repeat(MAIL_LINE_MAX_BYTES);
        assert_eq!(
            told(format!("{most}\n").as_bytes(), false),
            [Ok(most.clone())]
        );
        let longer = format!("{most}a\nb\n");
        assert_eq!(told(longer.as_bytes(), false), [Err("bad_line")]);
        assert_eq!(told(b"\xff\nb\n", false), [Err("bad_line")]);
    }
}
