//! `bazhen-hook shell-report [<time>]`: what a Bazhen shell's integration runs as the shell starts
//! a line, with the line on stdin, never as an argument, which `ps` would show. It reads the line,
//! hands it to a fork of itself in a process group of its own, and exits at once, so the shell
//! waits on nothing and its `$!` stays the user's. The fork sends the line to the daemon with the
//! shell's token and waits for its answer, since the daemon reads who sent a report and refuses
//! one whose sender has exited. It exits once answered, or within `DEADLINE` whatever the daemon
//! does, so that one started before every line can't pile up. Outside a Bazhen shell with the
//! integration on, or on any failure, it sends nothing and exits 0.
//!
//! A fork, never the hook run again by its path: a restart renames its own build over that path,
//! so what runs by it may be another build, or, on Linux, nothing.
//!
//! `<time>` is when the shell started the line, as `$EPOCHREALTIME` gives it; without one, now.
//! The daemon keeps a line only if it started later than the line it has.
//!
//! `bazhen-hook shell-prompt [--brackets] [--shell <pid>]`, which the integration runs once, as the
//! shell draws its first prompt, tells the daemon its line editor is reading, so a restart can type
//! a line back. It too hands the work to a fork of itself and exits. The shell runs it before its
//! editor takes the terminal, so the fork first waits, up to `EDITOR_DEADLINE`, for the terminal to
//! leave canonical mode, as every line editor puts it: a line typed before then would be echoed by
//! the terminal as well as by the editor, and a long one cut at the terminal's line limit. It stops
//! waiting once the shell `--shell` names is gone. `--brackets` says the editor reads a paste
//! marked with the bracketed-paste sequences whether or not it has asked for bracketed paste yet,
//! so the daemon marks it itself.
//!
//! `bazhen-hook shell-prompt --no-retype`, run instead at a shell that won't take a line typed
//! back, tells the daemon so at once, on a route of its own, so a line held for the shell is
//! dropped then rather than once its time to report a prompt runs out. Nothing is to be typed, so
//! its fork doesn't wait.

use std::env;
use std::fmt::Write as _;
use std::fs::File;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bazhen_client::Error;
use bazhen_client::framing::{split_head, status};
use rustix::event::{PollFd, PollFlags, Timespec};
use rustix::io::Errno;
use rustix::process::Pid;
use rustix::termios::{LocalModes, tcgetattr};

use crate::fork::{Forked, detach};
use crate::trace::step;
use crate::{is_late, is_token, post};

/// The most bytes of a line the daemon keeps, as `COMMAND_LINE_MAX_BYTES` in
/// `packages/protocol/src/shells.ts`. A longer line is sent as null, never cut short.
pub const MAX_LINE: usize = 2048;

/// The longest the hook waits for the line on stdin, which the shell waits on.
const LINE_DEADLINE: Duration = Duration::from_secs(1);

/// The longest the fork may take to have its report answered, however the daemon answers or
/// doesn't: well past the 2 s the daemon may take to read who sent it.
const DEADLINE: Duration = Duration::from_secs(5);

/// How long the fork waits to post again after a 503, which the daemon answers when it couldn't
/// read who sent the report in time, or after a connection the daemon didn't take.
const LATE_PAUSE: Duration = Duration::from_millis(100);

/// How long the fork goes on posting while the daemon takes no connection: long enough for a
/// restart to put its socket back, short enough that a fork for each line typed while the daemon
/// is down doesn't stay for its whole `DEADLINE`.
const UNREACHABLE_FOR: Duration = Duration::from_secs(1);

/// The longest `shell-prompt` waits for the shell's line editor to take the terminal: a prompt that
/// takes longer to draw gets no line typed back, which the daemon logs.
const EDITOR_DEADLINE: Duration = Duration::from_secs(10);

/// How often `shell-prompt` looks at the terminal's mode while it waits.
const EDITOR_POLL: Duration = Duration::from_millis(5);

/// The largest integer a JSON number carries exactly to the daemon.
const MAX_SAFE_INTEGER: u64 = (1 << 53) - 1;

/// The shell's terminal, its token and the daemon's socket, from the shell's environment.
fn reporter() -> Option<(String, String, String)> {
    let terminal = env::var("BAZHEN_TERMINAL_ID")
        .ok()
        .filter(|t| is_token(t))?;
    let token = env::var("BAZHEN_SHELL_TOKEN").ok()?;
    let socket = env::var("BAZHEN_SOCKET").ok()?;
    Some((terminal, token, socket))
}

/// What `shell-prompt` was asked to report.
#[derive(Debug, PartialEq)]
pub enum PromptArgs {
    /// The shell's editor is about to read: whether to ask for the paste to be marked, and the
    /// shell's pid.
    Reading { brackets: bool, shell: Option<Pid> },
    /// The shell won't take a line typed back.
    NoRetype,
}

/// `--no-retype` alone, or `[--brackets] [--shell <pid>]` in either order; anything else, or a
/// pid of 1 or less, is refused.
pub fn prompt_args(args: &[String]) -> Option<PromptArgs> {
    if matches!(args, [only] if only == "--no-retype") {
        return Some(PromptArgs::NoRetype);
    }
    let mut brackets = false;
    let mut shell = None;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--brackets" => brackets = true,
            "--shell" => {
                let pid: i32 = args.next()?.parse().ok()?;
                shell = Some(Pid::from_raw((pid > 1).then_some(pid)?)?);
            }
            _ => return None,
        }
    }
    Some(PromptArgs::Reading { brackets, shell })
}

pub(crate) fn run_prompt(args: impl Iterator<Item = String>) -> Option<i32> {
    step("shell-prompt started");
    let args: Vec<String> = args.collect();
    let asked = prompt_args(&args)?;
    let (terminal, token, socket) = reporter()?;
    let (brackets, shell) = match &asked {
        PromptArgs::NoRetype => (false, None),
        PromptArgs::Reading { brackets, shell } => (*brackets, *shell),
    };
    let body = prompt_body(&token, brackets)?;
    if detach()? == Forked::Parent {
        return Some(0);
    }
    let path = prompt_path(&terminal, &asked);
    if asked == PromptArgs::NoRetype {
        send(socket, path, body);
        return Some(0);
    }
    // Without a terminal to read, the editor can't be told ready: no report, and no line typed.
    let tty = File::open("/dev/tty").ok()?;
    // A session led from outside this PID namespace names no number to find the shell in.
    let session = bazhen_pid::session(None).ok()??;
    let canonical = || {
        // A shell gone is one whose editor will never read: the wait ends, and its terminal with
        // it. A terminal its runtime closes as the shell exits ends the wait as well.
        if let Some(shell) = shell {
            in_session(shell, session, |pid| bazhen_pid::session(Some(pid)).ok()?).then_some(())?;
        }
        tcgetattr(&tty)
            .ok()
            .map(|t| t.local_modes.contains(LocalModes::ICANON))
    };
    if !editor_reading(canonical, EDITOR_DEADLINE, EDITOR_POLL) {
        return Some(0);
    }
    drop(tty);
    send(socket, path, body);
    Some(0)
}

/// Where a first-prompt report for `terminal` goes. A decline has a route of its own, so a daemon
/// that predates it answers 404 rather than read it as a prompt and type the line.
pub fn prompt_path(terminal: &str, asked: &PromptArgs) -> String {
    match asked {
        PromptArgs::Reading { .. } => format!("/v1/shells/{terminal}/prompt"),
        PromptArgs::NoRetype => format!("/v1/shells/{terminal}/decline"),
    }
}

/// Posts `body` to `path` until the daemon answers it, within `DEADLINE`. Kept, refused or never
/// answered, the shell has nothing to do about it.
fn send(socket: String, path: String, body: Vec<u8>) {
    within(DEADLINE, move || {
        answered(
            |left| {
                step("posting");
                let answer = post(&socket, &path, &body, left);
                match &answer {
                    Ok(response) => {
                        let code = split_head(response).and_then(|(head, _)| status(head));
                        step(format_args!("answered {code:?}"));
                    }
                    Err(err) => step(format_args!("not answered: {err}")),
                }
                answer
            },
            thread::sleep,
            Instant::now,
            DEADLINE,
        );
    });
}

/// Posts with `post` until the daemon answers anything but 503, the post fails once the daemon took
/// it, or `deadline` has passed by `now`, pausing `LATE_PAUSE` after each 503. A connection that
/// failed is tried again the same way only within `UNREACHABLE_FOR` of the first post. A post that
/// failed after the daemon took it isn't sent again: the daemon may have kept it. `post` sends
/// within the time it is given.
fn answered(
    mut post: impl FnMut(Duration) -> Result<Vec<u8>, Error>,
    mut sleep: impl FnMut(Duration),
    now: impl Fn() -> Instant,
    deadline: Duration,
) {
    let started = now();
    let by = started + deadline;
    while let Some(left) = by.checked_duration_since(now()).filter(|d| !d.is_zero()) {
        match post(left) {
            Ok(response) if is_late(&response) => sleep(LATE_PAUSE),
            Err(Error::Unreachable { .. }) if now() < started + UNREACHABLE_FOR => {
                sleep(LATE_PAUSE);
            }
            _ => return,
        }
    }
}

/// Whether `shell` is still a process in the terminal's session `session`, as `sid_of` reads a
/// pid's session: false for one gone, and for its pid taken since by a process elsewhere.
fn in_session(shell: Pid, session: Pid, sid_of: impl Fn(Pid) -> Option<Pid>) -> bool {
    sid_of(shell) == Some(session)
}

/// Whether the terminal left canonical mode within `deadline`, looking every `poll`. `canonical`
/// says whether it is in canonical mode, or None when its mode can't be read, which ends the wait.
fn editor_reading(
    mut canonical: impl FnMut() -> Option<bool>,
    deadline: Duration,
    poll: Duration,
) -> bool {
    let started = Instant::now();
    loop {
        match canonical() {
            Some(false) => return true,
            None => return false,
            Some(true) if started.elapsed() >= deadline => return false,
            Some(true) => thread::sleep(poll),
        }
    }
}

/// The prompt report's JSON, for a token that needs no escaping.
pub fn prompt_body(token: &str, brackets: bool) -> Option<Vec<u8>> {
    let marked = if brackets { ",\"brackets\":true" } else { "" };
    is_token(token).then(|| format!("{{\"token\":\"{token}\"{marked}}}").into_bytes())
}

pub(crate) fn run(args: impl Iterator<Item = String>) -> Option<i32> {
    let args: Vec<String> = args.collect();
    let at = match args.first() {
        Some(time) => micros(time)?,
        None => now()?,
    };
    step("shell-report started");
    let line = read_line()?;
    step("read the line");
    let (terminal, token, socket) = reporter()?;
    let body = report_body(&line, at, &token)?;
    if detach()? == Forked::Parent {
        return Some(0);
    }
    send(socket, format!("/v1/shells/{terminal}/report"), body);
    Some(0)
}

/// The line on stdin, up to one byte more than is kept, or None if it doesn't come within
/// `LINE_DEADLINE`. Read on this thread, never on one of its own: the fork that follows needs a
/// process with one thread, and a thread just joined can still be counted.
fn read_line() -> Option<Vec<u8>> {
    let by = Instant::now() + LINE_DEADLINE;
    let stdin = rustix::stdio::stdin();
    let mut line = Vec::new();
    let mut chunk = [0; 4096];
    while line.len() <= MAX_LINE {
        let left = Timespec::try_from(by.checked_duration_since(Instant::now())?).ok()?;
        match rustix::event::poll(&mut [PollFd::new(&stdin, PollFlags::IN)], Some(&left)) {
            Err(Errno::INTR) => continue,
            Ok(0) | Err(_) => return None,
            Ok(_) => {}
        }
        let wanted = (MAX_LINE + 1 - line.len()).min(chunk.len());
        match rustix::io::read(stdin, chunk.get_mut(..wanted)?) {
            Ok(0) => return Some(line),
            Ok(read) => line.extend_from_slice(chunk.get(..read)?),
            Err(Errno::INTR | Errno::AGAIN) => {}
            Err(_) => return None,
        }
    }
    Some(line)
}

/// Runs `work` on a thread of its own and returns once it is done or `deadline` has passed,
/// whichever is first. The process exits when the command returns, ending `work` if it still runs.
fn within(deadline: Duration, work: impl FnOnce() + Send + 'static) {
    let (done, finished) = mpsc::channel();
    thread::spawn(move || {
        work();
        let _ = done.send(());
    });
    let _ = finished.recv_timeout(deadline);
}

/// The report's JSON, for a token that needs no escaping. A line that isn't UTF-8, or is longer
/// than the daemon keeps, goes as null, so the daemon drops the line it had rather than keep it.
pub fn report_body(line: &[u8], at: u64, token: &str) -> Option<Vec<u8>> {
    if !is_token(token) || at > MAX_SAFE_INTEGER {
        return None;
    }
    let command = match std::str::from_utf8(line) {
        Ok(text) if line.len() <= MAX_LINE => json_string(text),
        _ => "null".to_owned(),
    };
    Some(format!("{{\"token\":\"{token}\",\"at\":{at},\"command\":{command}}}").into_bytes())
}

fn json_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c.is_control() && u32::from(c) < 0x80 => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Microseconds since the epoch from `$EPOCHREALTIME`: whole seconds, then `.` or `,` (the
/// locale's) and a fraction of any length, which zsh and bash give at different precisions.
pub fn micros(time: &str) -> Option<u64> {
    let (seconds, fraction) = time.split_once(['.', ',']).unwrap_or((time, ""));
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if seconds.is_empty() || !digits(seconds) || !digits(fraction) {
        return None;
    }
    let mut micros: u64 = seconds.parse().ok()?;
    let mut fraction = fraction.bytes();
    for _ in 0..6 {
        let digit = fraction.next().map_or(0, |b| u64::from(b - b'0'));
        micros = micros.checked_mul(10)?.checked_add(digit)?;
    }
    (micros <= MAX_SAFE_INTEGER).then_some(micros)
}

fn now() -> Option<u64> {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
    u64::try_from(since.as_micros()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use serde_json::Value;
    use std::cell::Cell;

    fn decoded(body: &[u8]) -> Value {
        serde_json::from_slice(body).expect("the body is JSON")
    }

    #[test]
    fn carries_the_line_exactly_as_typed() {
        let line = r#"echo "$HOME" 'a  b' \x | grep -v "\\" "#;
        let body = report_body(line.as_bytes(), 7, "tok-_1").expect("a body");
        assert_eq!(
            decoded(&body),
            serde_json::json!({ "token": "tok-_1", "at": 7, "command": line })
        );
    }

    #[test]
    fn escapes_control_characters_so_the_daemon_sees_and_refuses_them() {
        let body = report_body(b"make\nrm -rf ~\r\x1b[D\x7f", 1, "t").expect("a body");
        let text = String::from_utf8(body.clone()).expect("UTF-8");
        assert!(!text.bytes().any(|b| b < 0x20 || b == 0x7f), "{text:?}");
        assert_eq!(decoded(&body)["command"], "make\nrm -rf ~\r\x1b[D\x7f");
    }

    #[test]
    fn sends_a_line_too_long_to_keep_or_not_utf8_as_null() {
        let longest = "x".repeat(MAX_LINE);
        let commands = [
            decoded(&report_body(longest.as_bytes(), 1, "t").expect("a body"))["command"].clone(),
            decoded(&report_body(format!("{longest}x").as_bytes(), 1, "t").expect("a body"))
                ["command"]
                .clone(),
            decoded(&report_body(b"echo \xff", 1, "t").expect("a body"))["command"].clone(),
        ];
        assert_eq!(commands, [Value::from(longest), Value::Null, Value::Null]);
    }

    #[test]
    fn sends_nothing_for_a_token_that_would_need_escaping() {
        assert_eq!(report_body(b"make", 1, "a\"b"), None);
        assert_eq!(report_body(b"make", 1, ""), None);
    }

    #[test]
    fn reports_a_prompt_with_the_token_alone() {
        let body = prompt_body("tok-_1", false).expect("a body");
        let marked = prompt_body("tok-_1", true).expect("a body");
        assert_eq!(
            [decoded(&body), decoded(&marked)],
            [
                serde_json::json!({ "token": "tok-_1" }),
                serde_json::json!({ "token": "tok-_1", "brackets": true })
            ]
        );
        assert_eq!(prompt_body("a\"b", false), None);
        assert_eq!(prompt_body("", true), None);
    }

    #[test]
    fn says_a_shell_wont_take_a_line_back_on_a_route_of_its_own() {
        let reading = PromptArgs::Reading {
            brackets: true,
            shell: None,
        };
        assert_eq!(
            [
                prompt_path("term_1", &PromptArgs::NoRetype),
                prompt_path("term_1", &reading)
            ],
            ["/v1/shells/term_1/decline", "/v1/shells/term_1/prompt"]
        );
    }

    #[test]
    fn takes_no_retype_only_alone() {
        let args = |a: &[&str]| prompt_args(&a.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>());
        assert_eq!(args(&["--no-retype"]), Some(PromptArgs::NoRetype));
        for refused in [
            &["--no-retype", "--brackets"][..],
            &["--brackets", "--no-retype"],
            &["--no-retype", "--shell", "4242"],
            &["--shell", "4242", "--no-retype"],
            &["--no-retype", "--no-retype"],
        ] {
            assert_eq!(args(refused), None, "{refused:?}");
        }
    }

    #[test]
    fn reports_a_prompt_once_the_terminal_leaves_canonical_mode() {
        let mut looks = 0;
        let reading = editor_reading(
            || {
                looks += 1;
                Some(looks < 4)
            },
            Duration::from_secs(30),
            Duration::ZERO,
        );
        assert_eq!((reading, looks), (true, 4));
    }

    #[test]
    fn reports_no_prompt_for_a_terminal_still_canonical_at_the_deadline_or_unreadable() {
        let started = std::time::Instant::now();
        let canonical = editor_reading(|| Some(true), Duration::from_millis(50), Duration::ZERO);
        let unreadable = editor_reading(|| None, Duration::from_secs(30), Duration::ZERO);
        assert_eq!((canonical, unreadable), (false, false));
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "{:?}",
            started.elapsed()
        );
    }

    #[test]
    fn takes_prompt_flags_in_either_order_and_refuses_a_pid_that_names_no_shell() {
        let args = |a: &[&str]| prompt_args(&a.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>());
        let shell = Pid::from_raw(4242);
        assert_eq!(
            [
                args(&[]),
                args(&["--brackets", "--shell", "4242"]),
                args(&["--shell", "4242"])
            ],
            [
                Some(PromptArgs::Reading {
                    brackets: false,
                    shell: None
                }),
                Some(PromptArgs::Reading {
                    brackets: true,
                    shell
                }),
                Some(PromptArgs::Reading {
                    brackets: false,
                    shell
                }),
            ]
        );
        for refused in [
            &["--shell"][..],
            &["--shell", "1"],
            &["--shell", "0"],
            &["--shell", "-1"],
            &["--shell", "x"],
            &["--other"],
        ] {
            assert_eq!(args(refused), None, "{refused:?}");
        }
    }

    #[test]
    fn waits_on_a_shell_only_while_it_is_in_the_terminals_session() {
        let pid = |raw| Pid::from_raw(raw).expect("a pid");
        let (shell, session, elsewhere) = (pid(4242), pid(4000), pid(5000));
        let sid = |of: Option<Pid>| move |_| of;
        assert_eq!(
            [
                in_session(shell, session, sid(Some(session))),
                in_session(shell, session, sid(Some(elsewhere))),
                in_session(shell, session, sid(None)),
            ],
            [true, false, false]
        );
    }

    #[test]
    fn reads_epochrealtime_at_any_precision_in_microseconds() {
        assert_eq!(micros("1794743826.284789"), Some(1_794_743_826_284_789));
        assert_eq!(micros("1794743822.3171467781"), Some(1_794_743_822_317_146));
        assert_eq!(micros("12,5"), Some(12_500_000));
        assert_eq!(micros("12"), Some(12_000_000));
    }

    #[test]
    fn refuses_a_time_that_is_not_epochrealtime() {
        for time in [
            "",
            ".5",
            "1.2.3",
            "-1",
            "1e5",
            " 1",
            "1.-5",
            "99999999999999999999",
        ] {
            assert_eq!(micros(time), None, "{time:?}");
        }
    }

    #[test]
    fn refuses_a_time_past_what_json_carries_exactly() {
        assert_eq!(micros("9007199254.740991"), Some(MAX_SAFE_INTEGER));
        assert_eq!(micros("9007199254.740992"), None);
    }

    fn status(code: u16) -> Vec<u8> {
        format!("HTTP/1.1 {code} X\r\nContent-Length: 0\r\n\r\n").into_bytes()
    }

    /// The time each post `answered` sends is given, and the pauses between them, for `answers`
    /// in turn and then 503 for as long as it keeps asking. Its clock moves only as it pauses.
    fn posts(
        answers: Vec<Result<Vec<u8>, Error>>,
        deadline: Duration,
    ) -> (Vec<Duration>, Vec<Duration>) {
        let mut answers = answers.into_iter();
        let clock = Cell::new(Instant::now());
        let mut given = Vec::new();
        let mut paused = Vec::new();
        answered(
            |left| {
                given.push(left);
                answers.next().unwrap_or_else(|| Ok(status(503)))
            },
            |pause| {
                paused.push(pause);
                clock.set(clock.get() + pause);
            },
            || clock.get(),
            deadline,
        );
        (given, paused)
    }

    #[test]
    fn posts_again_after_a_503_and_stops_at_the_answer_that_follows() {
        let deadline = Duration::from_secs(30);
        let (answered_at_once, _) = posts(vec![Ok(status(204))], deadline);
        let (given, paused) = posts(
            vec![Ok(status(503)), Ok(status(503)), Ok(status(403))],
            deadline,
        );
        assert_eq!(
            (answered_at_once.len(), given.len(), paused),
            (1, 3, vec![LATE_PAUSE, LATE_PAUSE])
        );
    }

    #[test]
    fn stops_at_once_when_the_post_fails_after_the_daemon_took_it() {
        for failed in [
            Error::Truncated,
            Error::Broken(std::io::ErrorKind::BrokenPipe.into()),
        ] {
            let (given, paused) = posts(vec![Err(failed)], Duration::from_secs(30));
            assert_eq!((given.len(), paused), (1, vec![]));
        }
    }

    fn unreachable() -> Error {
        Error::Unreachable {
            socket: "bazhen.sock".to_owned(),
            source: std::io::ErrorKind::ConnectionRefused.into(),
        }
    }

    #[test]
    fn posts_again_after_a_connection_that_failed_and_stops_at_the_answer() {
        let (given, paused) = posts(
            vec![Err(unreachable()), Err(unreachable()), Ok(status(204))],
            Duration::from_secs(30),
        );
        assert_eq!((given.len(), paused), (3, vec![LATE_PAUSE, LATE_PAUSE]));
    }

    #[test]
    fn stops_posting_once_the_daemon_has_taken_no_connection_for_a_while() {
        let never = (0..100).map(|_| Err(unreachable())).collect();
        let (given, paused) = posts(never, Duration::from_secs(30));
        assert_eq!(
            (paused.iter().sum::<Duration>(), given.len()),
            (UNREACHABLE_FOR, paused.len() + 1)
        );
    }

    #[test]
    fn stops_posting_at_its_deadline_on_a_daemon_that_keeps_answering_503() {
        let (given, _) = posts(vec![], LATE_PAUSE * 3);
        assert_eq!(given, [LATE_PAUSE * 3, LATE_PAUSE * 2, LATE_PAUSE]);
    }

    #[test]
    fn gives_up_at_its_deadline_on_work_that_never_finishes() {
        let started = std::time::Instant::now();
        within(Duration::from_millis(100), || {
            thread::sleep(Duration::from_secs(30));
        });
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "{:?}",
            started.elapsed()
        );
    }

    #[test]
    fn returns_as_soon_as_its_work_is_done() {
        let started = std::time::Instant::now();
        within(Duration::from_secs(30), || {});
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "{:?}",
            started.elapsed()
        );
    }

    proptest! {
        #[test]
        fn any_line_short_enough_to_keep_arrives_whole(
            chars in proptest::collection::vec(any::<char>(), 0..200)
        ) {
            let line: String = chars.into_iter().collect();
            let body = report_body(line.as_bytes(), 1, "t").expect("a body");
            prop_assert_eq!(&decoded(&body)["command"], &Value::from(line));
        }
    }
}
