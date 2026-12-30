//! `bazhen remote app`: what the desktop app on another computer runs here over the person's own
//! ssh. It says which daemon this is and where it listens, then, once the app has said who it is,
//! hands on the passes the daemon gives, until its input ends, as it does with the ssh login. The
//! lines are `bazhen_protocol::remote`'s.
//!
//! One thread reads the input and one talks to the daemon and writes. The first to be done ends the
//! process, so neither a write nobody takes nor a daemon that is away keeps it past its input. A
//! refusal gets a moment to be said, and its exit code, though the input ends meanwhile.

pub(crate) mod mail;

use std::io::{self, BufRead, ErrorKind, Read as _, Write as _};
use std::num::NonZeroU32;
use std::os::fd::AsFd as _;
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use bazhen_protocol::edge::edge;
use bazhen_protocol::ids::HostId;
use bazhen_protocol::notices::PassResponse;
use bazhen_protocol::remote::{
    ComputerPassRequest, Older, REMOTE_PREFIX, REMOTE_VERSION, REMOTE_VERSION_UNSAID,
    RemoteGreeting, RemoteLine, RemoteRefusal, spoken,
};
use bazhen_protocol::wire;
use rustix::termios::isatty;
use serde::Deserialize;
use tungstenite::protocol::frame::coding::CloseCode;
use tungstenite::{Message, WebSocket};

use crate::Exit;
use crate::call::{CALL, Daemon, Failed, NotOpened};
use crate::events::{Woke, next, ready};
use crate::out::Out;

/// Where the daemon gives the passes.
const PASSES: &str = "/v1/pass/computer";
/// The longest line of the app's, far past what one holds.
const LINE_MAX: u64 = 4096;
/// The longest wait before a daemon that is away is tried again.
const LAST_RETRY: Duration = Duration::from_secs(2);
/// How often a daemon too busy to say who it is gets asked before the app was told anything, and
/// the pause between, as the daemon asks for. Nobody reads the input yet, so it is short.
const GREETING_TRIES: u32 = 3;
const GREETING_PAUSE: Duration = Duration::from_secs(1);
/// What the daemon answers while it has too much to do.
const BUSY: u16 = 503;
/// The longest a refusal takes to be written once the input has ended.
const LAST_WORDS: Duration = Duration::from_secs(1);

/// Why the command goes no further.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Refusal {
    code: &'static str,
    message: String,
    exit: Exit,
}

impl Refusal {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            exit: Exit::Failed,
        }
    }
}

/// Stands for the computer's name in a refusal's words, which the person reads on another one.
const COMPUTER: &str = "{computer}";
const HELD_KEY: &str = "The ssh key is held to one command on {computer}, so it gets no pass from \
     Bazhen. Use a key that may run any command.";
const TERMINAL: &str = "bazhen remote app gives out passes, so it runs for Bazhen's desktop app \
     alone, never in a terminal.";
const NOT_RUNNING: &str =
    "Bazhen isn't running on {computer}. Start it with bazhen start on {computer}.";
const REVOKED: &str = "This app was removed in Bazhen's settings on {computer}. Add {computer} \
     again to go on.";
const OLDER_BAZHEN: &str =
    "Bazhen on {computer} is older than this app. Update Bazhen on {computer}.";
const OLDER_APP: &str = "This app is older than Bazhen on {computer}. Update the app.";
const BAD_LINE: &str = "Bazhen on {computer} can't read what this app said.";
const ANOTHER_APP: &str = "One run of bazhen remote app gives passes to one app alone.";
const CHANGED: &str =
    "Bazhen on {computer} isn't the one this app connected to any more. Connect again.";
const NOT_RESTARTED: &str = "Bazhen on {computer} was updated and still runs as it was. Run bazhen \
     restart on {computer}. Agents keep running.";
const OLDER_COMMAND: &str = "The bazhen that ssh finds on {computer} is older than the Bazhen \
     that runs there. Update it, or have ssh find the newer one.";
const GAVE_NONE: &str = "Bazhen on {computer} failed to give a pass. Its log says why.";

/// The versions of the two that are Bazhen here: this command and the daemon, which are of two
/// builds where Bazhen was updated and not started again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Sides {
    command: u32,
    daemon: u32,
}

impl Sides {
    /// The version both speak, which the greeting says.
    fn greets(self) -> Result<u32, Refusal> {
        spoken(self.command, self.daemon).map_err(|older| {
            Refusal::new(
                "failed",
                match older {
                    Older::Ours => OLDER_COMMAND,
                    Older::Theirs => NOT_RESTARTED,
                },
            )
        })
    }

    /// The version both speak with an app that says `app`, who may be one behind the older of the
    /// two and too old for the other.
    fn with(self, app: u32) -> Result<u32, Refusal> {
        let (older, newer) = (self.command.min(self.daemon), self.command.max(self.daemon));
        spoken(newer, app)
            .and_then(|_| spoken(older, app))
            .map_err(|older| {
                Refusal::new(
                    "version",
                    match older {
                        Older::Ours => OLDER_BAZHEN,
                        Older::Theirs => OLDER_APP,
                    },
                )
            })
    }
}

/// What the person calls this computer, as the greeting has it, or else its host name.
fn called(name: Option<&str>) -> String {
    name.map_or_else(
        || {
            let host = rustix::system::uname();
            host.nodename().to_string_lossy().into_owned()
        },
        str::to_owned,
    )
}

/// This computer as [`called`] has it, by the name its daemon goes by now.
pub(crate) fn computer(daemon: &Daemon) -> String {
    let health: Option<Health> = daemon.get("/v1/health", CALL).ok();
    called(health.and_then(|health| health.computer_name).as_deref())
}

pub(crate) fn run(daemon: &Daemon, out: &mut Out) -> Exit {
    match greeted(daemon, out) {
        Ok(here) => serve(daemon, here),
        Err(refusal) => refuse(&refusal, None, out),
    }
}

/// Says who and where the daemon is, unless this isn't the app's to run here.
fn greeted(daemon: &Daemon, out: &mut Out) -> Result<Here, Refusal> {
    // sshd sets it where the key, or its own settings, run a command other than the one asked for.
    if std::env::var_os("SSH_ORIGINAL_COMMAND").is_some() {
        return Err(Refusal::new("held_key", HELD_KEY));
    }
    if isatty(io::stdin()) || isatty(io::stdout()) {
        return Err(Refusal::new("terminal", TERMINAL));
    }
    let mut tried = 1;
    let greeting = loop {
        match greeting(daemon) {
            Err(NoGreeting::Busy(_)) if tried < GREETING_TRIES => {
                tried += 1;
                thread::sleep(GREETING_PAUSE);
            }
            greeting => break greeting,
        }
    };
    let here = greeting.map_err(|failed| match failed {
        NoGreeting::Away => Refusal {
            exit: Exit::NotRunning,
            ..Refusal::new("not_running", NOT_RUNNING)
        },
        NoGreeting::Busy(why) | NoGreeting::Refused(why) => why,
    })?;
    say(
        &RemoteLine {
            v: here.sides.greets()?,
            greeting: Some(here.greeting.clone()),
            ..EMPTY
        },
        out,
    )?;
    Ok(here)
}

const EMPTY: RemoteLine = RemoteLine {
    v: REMOTE_VERSION,
    greeting: None,
    pass: None,
    refused: None,
};

fn say(line: &RemoteLine, out: &mut Out) -> Result<(), Refusal> {
    let json = serde_json::to_string(line).map_err(|e| Refusal::new("failed", e.to_string()))?;
    out.line(&format!("{REMOTE_PREFIX}{json}"));
    Ok(())
}

/// Says `refusal`, naming this computer as `name`, the greeting's, has it.
fn refuse(refusal: &Refusal, name: Option<&str>, out: &mut Out) -> Exit {
    let line = RemoteLine {
        refused: Some(RemoteRefusal {
            code: refusal.code.to_owned(),
            message: refusal.message.replace(COMPUTER, &called(name)),
        }),
        ..EMPTY
    };
    // A refusal that can't be written leaves its exit code.
    let _ = say(&line, out);
    refusal.exit
}

/// What the greeting takes of `/v1/health`, so a daemon of another build still gives it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Health {
    app_version: String,
    v: Option<NonZeroU32>,
    page: Option<String>,
    daemon_id: Option<HostId>,
    computer_name: Option<String>,
}

/// The Bazhen here, as its daemon says it.
struct Here {
    greeting: RemoteGreeting,
    sides: Sides,
}

/// Why the daemon gave no greeting.
enum NoGreeting {
    Away,
    /// It has too much to do for now, in these words.
    Busy(Refusal),
    Refused(Refusal),
}

fn greeting(daemon: &Daemon) -> Result<Here, NoGreeting> {
    let refused = |why: String| NoGreeting::Refused(Refusal::new("failed", why));
    let health: Health = daemon.get("/v1/health", CALL).map_err(|e| match e {
        Failed::NotRunning => NoGreeting::Away,
        Failed::Refused(why) | Failed::NoRoute(why) | Failed::Unsendable(why) => refused(why),
        Failed::Rejected(rejection) => {
            let said = rejection.said().unwrap_or_else(|| rejection.to_string());
            if rejection.status == BUSY {
                NoGreeting::Busy(Refusal::new("failed", said))
            } else {
                refused(said)
            }
        }
    })?;
    let port = health.page.as_deref().and_then(port_of);
    let (Some(daemon_id), Some(port)) = (health.daemon_id, port) else {
        return Err(refused(NOT_RESTARTED.to_owned()));
    };
    Ok(Here {
        greeting: RemoteGreeting {
            daemon_id,
            port,
            version: health.app_version,
            name: health.computer_name,
        },
        sides: Sides {
            command: REMOTE_VERSION,
            daemon: health.v.map_or(REMOTE_VERSION_UNSAID, NonZeroU32::get),
        },
    })
}

/// The port of an address as health gives it, `http://127.0.0.1:7900`.
fn port_of(page: &str) -> Option<u16> {
    page.rsplit_once(':')?.1.parse().ok()
}

/// What wakes the talk as a line is told, and what is woken. Writing to it never waits, as nobody
/// reads it while the daemon is away.
fn nudge() -> io::Result<(UnixStream, UnixStream)> {
    let (wake, woken) = UnixStream::pair()?;
    wake.set_nonblocking(true)?;
    Ok((wake, woken))
}

/// What the app said, as the thread that reads it hands it on.
enum Heard {
    Asks(Asks),
    Refused(Refusal),
}

/// The app's line, and the version it is answered in.
struct Asks {
    v: u32,
    app: ComputerPassRequest,
}

/// How the command ends, as the first of the two threads to be done says. An app that ends the
/// input as it reads a refusal would else be told that all went well.
struct Ending {
    how: OnceLock<Exit>,
    tell: Sender<Exit>,
}

impl Ending {
    fn new() -> (Arc<Self>, Receiver<Exit>) {
        let (tell, told) = mpsc::channel();
        let how = OnceLock::new();
        (Arc::new(Self { how, tell }), told)
    }

    /// The input has ended, or nobody reads what is printed.
    fn done(&self) {
        let exit = *self.how.get_or_init(|| Exit::Done);
        if exit != Exit::Done {
            thread::sleep(LAST_WORDS);
        }
        let _ = self.tell.send(exit);
    }

    /// Ends with `exit` once `say` has said why; says nothing where the command is done.
    fn refused(&self, exit: Exit, say: impl FnOnce()) {
        if self.how.set(exit).is_ok() {
            say();
            let _ = self.tell.send(exit);
        }
    }
}

fn serve(daemon: &Daemon, here: Here) -> Exit {
    let (ending, end) = Ending::new();
    let (tell, told) = mpsc::channel();
    let (wake, woken) = match nudge() {
        Ok(pair) => pair,
        Err(e) => {
            return refuse(
                &Refusal::new("failed", e.to_string()),
                None,
                &mut Out::default(),
            );
        }
    };
    let input = Arc::clone(&ending);
    let sides = here.sides;
    let reading = thread::Builder::new().spawn(move || {
        listen(io::stdin().lock(), sides, &tell, &wake);
        input.done();
    });
    let mut app = App {
        daemon: daemon.clone(),
        here,
        told,
        woken,
        out: Out::default(),
    };
    let talking = thread::Builder::new().spawn(move || match app.talk() {
        Ok(()) => ending.done(),
        Err(refusal) => ending.refused(refusal.exit, || {
            refuse(&refusal, app.here.greeting.name.as_deref(), &mut app.out);
        }),
    });
    if let Err(e) = reading.and(talking) {
        return refuse(
            &Refusal::new("failed", e.to_string()),
            None,
            &mut Out::default(),
        );
    }
    // The threads are left as they are: the process ends as this returns.
    end.recv().unwrap_or(Exit::Failed)
}

/// Tells `heard`, with a byte on `wake`, and says whether anyone is there to be told. A `wake` that
/// is full needs no more: whoever reads it takes all that is told.
fn hand<T>(heard: T, tell: &Sender<T>, mut wake: &UnixStream) -> bool {
    tell.send(heard).is_ok()
        && match wake.write_all(&[0]) {
            Ok(()) => true,
            Err(e) => e.kind() == ErrorKind::WouldBlock,
        }
}

/// Hands on each line of `input` that asks for a pass, until the input ends or a line is refused,
/// which is the last thing told.
fn listen(mut input: impl BufRead, sides: Sides, tell: &Sender<Heard>, wake: &UnixStream) {
    let mut asking: Option<String> = None;
    loop {
        let mut line = Vec::new();
        match input.by_ref().take(LINE_MAX).read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        let heard = match read(&line, sides) {
            Ok(None) => continue,
            Ok(Some(asks)) if asking.as_ref().is_some_and(|id| *id != asks.app.id) => {
                Heard::Refused(Refusal::new("bad_line", ANOTHER_APP))
            }
            Ok(Some(asks)) => {
                asking = Some(asks.app.id.clone());
                Heard::Asks(asks)
            }
            Err(refusal) => Heard::Refused(refusal),
        };
        let last = matches!(heard, Heard::Refused(_));
        if !hand(heard, tell, wake) {
            return;
        }
        if last {
            // The end of the input, which ends the process, would cut the refusal short.
            loop {
                thread::park();
            }
        }
    }
}

/// What every line of the app's says, whatever its version.
#[derive(Deserialize)]
struct Versioned {
    v: NonZeroU32,
    id: Option<serde::de::IgnoredAny>,
}

/// The pass a line of the app's asks for; none for an empty one, or one of a kind this build
/// doesn't know. What it says is never quoted: whoever knows the app's id may ask as that app.
fn read(line: &[u8], sides: Sides) -> Result<Option<Asks>, Refusal> {
    if line.trim_ascii().is_empty() {
        return Ok(None);
    }
    let bad = || Refusal::new("bad_line", BAD_LINE);
    let Versioned { v, id } = wire::from_slice(line).map_err(|_| bad())?;
    let v = sides.with(v.get())?;
    if id.is_none() {
        return Ok(None);
    }
    edge::<ComputerPassRequest>(line)
        .map(|app| Some(Asks { v, app }))
        .map_err(|_| bad())
}

/// How the daemon's stream of passes ended, where the command goes on.
enum Lost {
    /// The daemon is away, was never there, or has too much to do for now.
    Away,
    /// Nobody reads what is printed.
    Unread,
}

/// The app's side of the talk with the daemon.
struct App {
    daemon: Daemon,
    /// What the app was told, which must still hold of a daemon that comes back.
    here: Here,
    told: Receiver<Heard>,
    /// Readable once something is told.
    woken: UnixStream,
    out: Out,
}

impl App {
    /// Hands on passes until nobody reads them or the app is refused.
    fn talk(&mut self) -> Result<(), Refusal> {
        let Ok(first) = self.told.recv() else {
            return Ok(());
        };
        let mut asks = asked(first)?;
        let mut retry = Duration::ZERO;
        loop {
            match self.passes(&mut asks, &mut retry)? {
                Lost::Unread => return Ok(()),
                Lost::Away => {}
            }
            retry = next(retry).min(LAST_RETRY);
            match told_within(&self.told, retry) {
                Ok(None) => {}
                Ok(Some(heard)) => asks = asked(heard)?,
                Err(Gone) => return Ok(()),
            }
        }
    }

    /// Opens the daemon's stream, asks on it as `asks`, and hands on what it gives until it is
    /// lost. A pass given has the next `retry` begin anew.
    fn passes(&mut self, asks: &mut Asks, retry: &mut Duration) -> Result<Lost, Refusal> {
        match greeting(&self.daemon) {
            Ok(now) if self.is_still(&now) => {}
            Ok(_) => return Err(Refusal::new("changed", CHANGED)),
            Err(NoGreeting::Away | NoGreeting::Busy(_)) => return Ok(Lost::Away),
            Err(NoGreeting::Refused(why)) => return Err(why),
        }
        let mut ws = match self.daemon.open(PASSES, CALL) {
            Ok(ws) => ws,
            Err(NotOpened::Unanswered | NotOpened::Refused { status: BUSY, .. }) => {
                return Ok(Lost::Away);
            }
            Err(NotOpened::Unsendable(why)) => return Err(Refusal::new("failed", why)),
            Err(NotOpened::Refused { status, said }) => return Err(not_opened(status, said)),
        };
        if ws.get_ref().set_nonblocking(true).is_err() || !ask(&mut ws, &asks.app) {
            return Ok(Lost::Away);
        }
        // A pass that came with the handshake's answer waits in tungstenite, not on the socket: it
        // is read before the socket is waited on.
        loop {
            let (passes, ended) = given(&mut ws)?;
            for pass in passes {
                *retry = Duration::ZERO;
                let line = RemoteLine {
                    v: asks.v,
                    pass: Some(pass),
                    ..EMPTY
                };
                say(&line, &mut self.out)?;
            }
            if self.out.closed() {
                return Ok(Lost::Unread);
            }
            if ended {
                return Ok(Lost::Away);
            }
            let woke = ready(Some(ws.get_ref()), Some(self.woken.as_fd()), None);
            match woke.map_err(|_| Refusal::new("failed", "waiting for the daemon failed"))? {
                Woke::Stream | Woke::Time => {}
                Woke::Stop => {
                    let mut wakes = [0; 64];
                    let read = self.woken.read(&mut wakes);
                    let mut again = false;
                    for heard in self.told.try_iter() {
                        *asks = asked(heard)?;
                        again = true;
                    }
                    if again && !ask(&mut ws, &asks.app) {
                        return Ok(Lost::Away);
                    }
                    if !matches!(read, Ok(1..)) {
                        // The input has ended, and the process with it.
                        return Ok(Lost::Unread);
                    }
                }
            }
        }
    }

    /// Whether the daemon that says `now` is the one the app was told of, where it was and of the
    /// version it was, which the greeting settled on. Its build and its computer's name may have
    /// changed.
    fn is_still(&self, now: &Here) -> bool {
        let of = |here: &Here| (here.greeting.port, here.sides);
        now.greeting.daemon_id == self.here.greeting.daemon_id && of(now) == of(&self.here)
    }
}

/// The input has ended, so nothing more is told.
#[derive(Debug, PartialEq, Eq)]
struct Gone;

/// Waits all of `pause`, and answers the last that was told meanwhile, or the refusal it ended on:
/// however much is told, it is one ask and cuts no pause short.
fn told_within(told: &Receiver<Heard>, pause: Duration) -> Result<Option<Heard>, Gone> {
    let until = Instant::now() + pause;
    let mut last = None;
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok(last);
        }
        match told.recv_timeout(left) {
            Ok(heard @ Heard::Refused(_)) => return Ok(Some(heard)),
            Ok(heard) => last = Some(heard),
            Err(RecvTimeoutError::Timeout) => return Ok(last),
            Err(RecvTimeoutError::Disconnected) => return Err(Gone),
        }
    }
}

fn asked(heard: Heard) -> Result<Asks, Refusal> {
    match heard {
        Heard::Asks(asks) => Ok(asks),
        Heard::Refused(refusal) => Err(refusal),
    }
}

/// Why the daemon opened no stream of passes.
fn not_opened(status: u16, said: Option<String>) -> Refusal {
    match (status, said) {
        // A daemon of before the command was, which took the place of the one that greeted.
        (404, _) => Refusal::new("changed", NOT_RESTARTED),
        (403, Some(said)) => Refusal::new("not_allowed", said),
        (_, Some(said)) => Refusal::new("failed", said),
        (_, None) => Refusal::new(
            "failed",
            format!("Bazhen on {COMPUTER} answered HTTP {status}."),
        ),
    }
}

fn would_block(err: &tungstenite::Error) -> bool {
    matches!(err, tungstenite::Error::Io(e) if e.kind() == ErrorKind::WouldBlock)
}

/// Asks for a pass on `ws`, and says whether it could.
fn ask(ws: &mut WebSocket<UnixStream>, asks: &ComputerPassRequest) -> bool {
    let Ok(frame) = serde_json::to_string(asks) else {
        return false;
    };
    // What can't be sent yet goes out with a later flush.
    ws.send(Message::text(frame))
        .map_or_else(|e| would_block(&e), |()| true)
}

/// The passes the daemon has sent so far, and whether the stream has ended.
fn given(ws: &mut WebSocket<UnixStream>) -> Result<(Vec<PassResponse>, bool), Refusal> {
    let mut passes = Vec::new();
    loop {
        match ws.read() {
            Ok(Message::Text(text)) => {
                let pass = wire::from_slice(text.as_bytes());
                passes.push(pass.map_err(|_| Refusal::new("changed", NOT_RESTARTED))?);
            }
            Ok(Message::Close(close)) => {
                return match close.map(|close| close.code) {
                    Some(CloseCode::Policy) => Err(Refusal::new("revoked", REVOKED)),
                    Some(CloseCode::Invalid) => Err(Refusal::new("bad_line", BAD_LINE)),
                    Some(CloseCode::Error) => Err(Refusal::new("failed", GAVE_NONE)),
                    _ => Ok((passes, true)),
                };
            }
            Ok(_) => {}
            Err(e) if would_block(&e) => break,
            Err(_) => return Ok((passes, true)),
        }
    }
    // A pong the read queued goes out now, or with the next read.
    let ended = ws.flush().is_err_and(|e| !would_block(&e));
    Ok((passes, ended))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "0123456789abcdef0123456789abcdef";

    const NOW: Sides = Sides {
        command: 1,
        daemon: 1,
    };

    fn code(line: &str) -> Result<bool, (&'static str, String)> {
        read(line.as_bytes(), NOW)
            .map(|asks| asks.is_some())
            .map_err(|refusal| (refusal.code, refusal.message))
    }

    /// What a command and a daemon of these versions greet in, or why they don't.
    fn greets(command: u32, daemon: u32) -> Result<u32, (&'static str, String)> {
        let sides = Sides { command, daemon };
        sides
            .greets()
            .map_err(|refusal| (refusal.code, refusal.message))
    }

    /// What they answer an app in that says `app`, or why they don't.
    fn answers(command: u32, daemon: u32, app: u32) -> Result<u32, (&'static str, String)> {
        let line = format!(r#"{{"v":{app},"id":"{ID}","name":"PC"}}"#);
        read(line.as_bytes(), Sides { command, daemon })
            .map(|asks| asks.unwrap().v)
            .map_err(|refusal| (refusal.code, refusal.message))
    }

    #[test]
    fn greets_in_the_lower_version_of_command_and_daemon_unless_they_are_two_apart() {
        let failed = |why: &str| Err(("failed", why.to_owned()));
        assert_eq!(
            [3, 4, 5, 6, 7].map(|daemon| greets(5, daemon)),
            [
                failed(NOT_RESTARTED),
                Ok(4),
                Ok(5),
                Ok(5),
                failed(OLDER_COMMAND)
            ]
        );
    }

    #[test]
    fn answers_in_a_version_that_app_command_and_daemon_all_speak_or_says_which_side_is_older() {
        let older_app = || Err(("version", OLDER_APP.to_owned()));
        let older_bazhen = || Err(("version", OLDER_BAZHEN.to_owned()));
        assert_eq!(
            [3, 4, 5, 6, 7].map(|app| answers(5, 5, app)),
            [older_app(), Ok(4), Ok(5), Ok(5), older_bazhen()]
        );
        // The greeting says 2, which an app of 1 finds one apart, but one of the two knows no 1.
        for (command, daemon) in [(3, 2), (2, 3)] {
            assert_eq!(
                [1, 2, 3, 4].map(|app| answers(command, daemon, app)),
                [older_app(), Ok(2), Ok(2), older_bazhen()],
                "command {command}, daemon {daemon}"
            );
        }
    }

    #[test]
    fn reads_the_apps_line_with_fields_it_doesnt_know_and_skips_a_kind_it_doesnt() {
        let asks = format!(r#"{{"v":1,"id":"{ID}","name":"PC","new":{{"a":1}}}}"#);
        assert_eq!(code(&asks), Ok(true));
        for skipped in ["\n", "  \n", r#"{"v":1,"new":{"a":1}}"#] {
            assert_eq!(code(skipped), Ok(false), "{skipped:?}");
        }
    }

    #[test]
    fn says_which_side_is_older_for_a_line_of_a_version_it_doesnt_know() {
        let version = |v: u32| code(&format!(r#"{{"v":{v},"who":"{ID}"}}"#));
        assert_eq!(version(3), Err(("version", OLDER_BAZHEN.to_owned())));
        // One apart, and of a kind this build doesn't know.
        assert_eq!(version(2), Ok(false));
    }

    #[test]
    fn refuses_a_line_it_cant_read_without_quoting_it() {
        for bad in [
            "s3cret".to_owned(),
            r#"["s3cret"]"#.to_owned(),
            format!(r#"{{"id":"{ID}","name":"PC"}}"#),
            format!(r#"{{"v":0,"id":"{ID}","name":"PC"}}"#),
            format!(r#"{{"v":-1,"id":"{ID}","name":"PC"}}"#),
            format!(r#"{{"v":1.5,"id":"{ID}","name":"PC"}}"#),
            format!(r#"{{"v":"1","id":"{ID}","name":"PC"}}"#),
            r#"{"v":1,"id":"s3cret","name":"PC"}"#.to_owned(),
            format!(r#"{{"v":1,"id":"{ID}"}}"#),
            format!(r#"{{"v":1,"id":"{ID}","name":""}}"#),
        ] {
            assert_eq!(code(&bad), Err(("bad_line", BAD_LINE.to_owned())), "{bad}");
        }
    }

    #[test]
    fn ends_with_a_refusal_whose_line_the_input_ended_on_and_says_none_after_the_input() {
        let (ending, end) = Ending::new();
        let input = Arc::clone(&ending);
        ending.refused(Exit::Failed, || {
            // The app has read the line, and ends the input, before the command goes on.
            thread::spawn(move || input.done());
            assert_eq!(
                end.recv_timeout(Duration::from_millis(100)),
                Err(RecvTimeoutError::Timeout)
            );
        });
        assert_eq!(end.recv(), Ok(Exit::Failed));

        let (ending, end) = Ending::new();
        ending.done();
        ending.refused(Exit::Failed, || panic!("said after the input ended"));
        ending.done();
        assert_eq!([end.recv(), end.recv()], [Ok(Exit::Done); 2]);
    }

    #[test]
    fn hears_its_input_to_the_end_though_nobody_takes_a_nudge() {
        let lines = format!("{{\"v\":1,\"id\":\"{ID}\",\"name\":\"PC\"}}\n").repeat(5000);
        let (tell, told) = mpsc::channel();
        let (wake, _woken) = nudge().unwrap();
        let (end, ended) = mpsc::channel();
        thread::spawn(move || {
            listen(lines.as_bytes(), NOW, &tell, &wake);
            let _ = end.send(());
        });
        assert_eq!(ended.recv_timeout(Duration::from_secs(5)), Ok(()));
        assert_eq!(told.iter().count(), 5000);
    }

    #[test]
    fn takes_all_that_is_told_in_a_pause_as_one_ask_and_nothing_once_it_is_over() {
        let (tell, told) = mpsc::channel();
        let tells = || {
            for name in ["PC", "Desk"] {
                let line = format!(r#"{{"v":1,"id":"{ID}","name":"{name}"}}"#);
                let asks = read(line.as_bytes(), NOW).unwrap().unwrap();
                tell.send(Heard::Asks(asks)).unwrap();
            }
        };
        let within = |pause| {
            told_within(&told, pause).map(|heard| heard.map(|heard| asked(heard).unwrap().app.name))
        };
        tells();
        let started = Instant::now();
        assert_eq!(
            within(Duration::from_millis(100)),
            Ok(Some("Desk".to_owned()))
        );
        assert!(started.elapsed() >= Duration::from_millis(100));
        // Else asks that never let up would keep the daemon from being tried again.
        tells();
        assert_eq!(within(Duration::ZERO), Ok(None));
    }

    #[test]
    fn reads_the_port_of_the_daemons_page() {
        assert_eq!(
            ["http://127.0.0.1:7900", "http://127.0.0.1", ""].map(port_of),
            [Some(7900), None, None]
        );
    }
}
