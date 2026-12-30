//! The launcher's own commands: the one that says where a server elsewhere can be reached now, and
//! the one that opens the way there.

use std::collections::VecDeque;
use std::io::{ErrorKind, Read};
use std::net::SocketAddr;
use std::os::unix::process::CommandExt as _;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::children;
use crate::plain::{is_plain, one_line};
use crate::server::{each_line, loopback};

/// The most the command may print: one small object.
const PRINTED_MAX: usize = 64 << 10;

/// The longest name of a box.
const BOX_MAX: usize = 200;

/// The most of one line of the command's words that is shown.
pub(crate) const LINE_MAX: usize = 300;

/// How many of the command's last words are told as the reason it failed.
const WHY_LINES: usize = 3;

/// How many of the command's lines wait to be shown. One that writes faster waits itself.
const WAITING: usize = 64;

/// How long the command may run before the person is told that it still does.
const LATE: Duration = Duration::from_secs(20);

/// How often an end of the command is looked for.
const PAUSE: Duration = Duration::from_millis(20);

/// How long what it printed is waited for once it has ended. A process it left behind may hold its
/// output open for as long as that runs, so the end of the output isn't waited for.
const PRINTED: Duration = Duration::from_secs(2);

/// How long nothing more must come after a whole object.
const QUIET: Duration = Duration::from_millis(100);

/// Where the server is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub at: SocketAddr,
    /// What names the computer it is on, where the command says it.
    pub on: Option<String>,
}

/// What the command says while it runs.
pub(crate) enum Word<'a> {
    /// A line of its own.
    Said(&'a str),
    /// It has run for long.
    Late,
}

/// Where `printed`, all that a launcher's command printed, says the server is: one JSON object and
/// nothing else, whose `url` is plain HTTP on this machine's loopback, with `box`, where it has one,
/// a line of text. Its other fields are the command's own.
pub fn found_in(printed: &[u8]) -> Option<Found> {
    let said = bazhen_json::from_slice(printed).ok()?;
    let (_, at) = loopback(said.get("url")?.as_str()?)?;
    let on = match said.get("box") {
        None | Some(Value::Null) => None,
        Some(Value::String(name)) if is_plain(name, BOX_MAX) => Some(name.clone()),
        Some(_) => return None,
    };
    Some(Found { at, on })
}

/// Why a launcher's command didn't lead to a server.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Unfound {
    /// It failed, and these are its own last words.
    Said(String),
    /// It couldn't be run, said nothing or not what it has to; this says which.
    Other(String),
}

impl<T: Into<String>> From<T> for Unfound {
    fn from(why: T) -> Self {
        Self::Other(why.into())
    }
}

/// Runs `server` and waits until it ends, however long that takes: nothing here may end it. With
/// `apart` it can't read from the terminal, which opencode's screen has by then.
///
/// Gives back where the server is, or why that isn't known.
pub(crate) fn find(
    server: &[String],
    apart: bool,
    tell: &mut dyn FnMut(Word<'_>),
) -> Result<Found, Unfound> {
    find_within(server, apart, LATE, tell)
}

/// What a person is told where a launcher's command failed with these last `words`.
pub(crate) fn said_by_it(words: &str) -> String {
    format!("its command said: {words}")
}

/// Opens the way to a server with `command`, which may start the computer it is on, and waits until
/// it ends, however long that takes. The way is open once it has ended well: what it printed isn't
/// read, and what it left behind may hold it open.
///
/// # Errors
///
/// Why it isn't, for a person: the command's last words, where it had some.
pub fn connect(command: &[String], tell: &mut dyn FnMut(&str)) -> Result<(), String> {
    let mut said = |word: Word<'_>| {
        if let Word::Said(line) = word {
            tell(line);
        }
    };
    match run(command, false, LATE, &mut said) {
        Ok(_) => Ok(()),
        Err(Unfound::Said(words)) => Err(said_by_it(&words)),
        Err(Unfound::Other(why)) => Err(why),
    }
}

fn find_within(
    server: &[String],
    apart: bool,
    late: Duration,
    tell: &mut dyn FnMut(Word<'_>),
) -> Result<Found, Unfound> {
    let printed = run(server, apart, late, tell)?;
    found_in(&whole(&printed)).ok_or_else(|| {
        "its command did not print one JSON object whose `url` is http://127.0.0.1:<port> or \
         http://[::1]:<port>"
            .into()
    })
}

/// Runs `command` until it ends, and gives what it printed, or why it failed.
fn run(
    command: &[String],
    apart: bool,
    late: Duration,
    tell: &mut dyn FnMut(Word<'_>),
) -> Result<mpsc::Receiver<Vec<u8>>, Unfound> {
    let (program, words) = command.split_first().ok_or("its command is empty")?;
    let mut command = Command::new(program);
    command
        .args(words)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if apart {
        command.process_group(0);
    }
    let mut child = children::start(&mut command)
        .map_err(|error| format!("its command could not be started: {error}"))?;
    let (Some(out), Some(err)) = (child.stdout.take(), child.stderr.take()) else {
        return Err("its command could not be read".into());
    };
    let (printed, said) = (chunks(out), words_of(err));
    let began = Instant::now();
    let mut told_late = false;
    let mut last = VecDeque::new();
    let ended = loop {
        let ended = child
            .try_wait()
            .map_err(|error| format!("its command could not be waited for: {error}"))?;
        // Once it has ended, what it said is in the pipe already. One it left behind may go on.
        let by = Instant::now() + if ended.is_some() { QUIET } else { PAUSE };
        while let Some(left) = by.checked_duration_since(Instant::now()) {
            let line = match said.recv_timeout(left) {
                Ok(line) => line,
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => {
                    if ended.is_none() {
                        thread::sleep(left);
                    }
                    break;
                }
            };
            let line = one_line(&line, LINE_MAX);
            if line.is_empty() {
                continue;
            }
            tell(Word::Said(&line));
            last.push_back(line);
            if last.len() > WHY_LINES {
                last.pop_front();
            }
        }
        if let Some(ended) = ended {
            break ended;
        }
        if !told_late && began.elapsed() >= late {
            told_late = true;
            tell(Word::Late);
        }
    };
    if !ended.success() && !last.is_empty() {
        return Err(Unfound::Said(one_line(
            &Vec::from(last).join(" "),
            LINE_MAX,
        )));
    }
    if !ended.success() {
        return Err(why(ended, &whole(&printed)));
    }
    Ok(printed)
}

/// Why a command failed that said nothing to a person: what it `printed` may tell.
fn why(ended: ExitStatus, printed: &[u8]) -> Unfound {
    let printed = one_line(&String::from_utf8_lossy(printed), LINE_MAX);
    if printed.trim().is_empty() {
        return format!("its command failed and said nothing ({ended})").into();
    }
    Unfound::Said(printed)
}

/// The lines the command says, no more of them held than [`WAITING`].
fn words_of(from: impl Read + Send + 'static) -> mpsc::Receiver<String> {
    let (tell, told) = mpsc::sync_channel(WAITING);
    each_line(from, move |line| {
        // With no one to tell, the pipe is still read.
        let _ = tell.send(line);
    });
    told
}

/// What `from` gives, read to its end on a thread of its own. No more than one byte over
/// [`PRINTED_MAX`] is handed on, which no object is taken from.
fn chunks(mut from: impl Read + Send + 'static) -> mpsc::Receiver<Vec<u8>> {
    let (tell, told) = mpsc::channel();
    thread::spawn(move || {
        let mut chunk = vec![0; 8 << 10];
        let mut left = PRINTED_MAX + 1;
        loop {
            match from.read(&mut chunk) {
                Ok(0) => return,
                Ok(n) => {
                    let kept = n.min(left);
                    left -= kept;
                    if kept > 0 {
                        // With no one to tell, the pipe is still read.
                        let _ = tell.send(chunk.get(..kept).unwrap_or_default().to_vec());
                    }
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(_) => return,
            }
        }
    });
    told
}

/// All that a command which has ended printed, or nothing where that was too much.
fn whole(printed: &mpsc::Receiver<Vec<u8>>) -> Vec<u8> {
    let by = Instant::now() + PRINTED;
    let mut all = Vec::new();
    while let Some(left) = by.checked_duration_since(Instant::now()) {
        match printed.recv_timeout(QUIET.min(left)) {
            Ok(chunk) => all.extend(chunk),
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) if found_in(&all).is_some() => break,
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
    if all.len() > PRINTED_MAX {
        all.clear();
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What `script` leads to, and what it said meanwhile.
    fn asked(script: &str) -> (Result<Found, Unfound>, Vec<String>) {
        let server = ["sh", "-c", script].map(str::to_owned);
        let mut told = Vec::new();
        let found = find_within(&server, false, Duration::from_millis(300), &mut |word| {
            told.push(match word {
                Word::Said(line) => line.to_owned(),
                Word::Late => "(late)".to_owned(),
            });
        });
        (found, told)
    }

    fn at(port: u16, on: Option<&str>) -> Found {
        Found {
            at: SocketAddr::from(([127, 0, 0, 1], port)),
            on: on.map(str::to_owned),
        }
    }

    #[test]
    fn takes_one_object_on_one_line_or_several_with_a_loopback_url() {
        let lines =
            b"{\n  \"port\": 1,\n  \"url\": \"http://127.0.0.1:4096\",\n  \"box\": \"b 1\"\n}\n";
        assert_eq!(found_in(lines), Some(at(4096, Some("b 1"))));
        let bare = br#"{"url":"http://127.0.0.1:4096","box":null}"#;
        assert_eq!(found_in(bare), Some(at(4096, None)));
    }

    #[test]
    fn takes_nothing_from_words_another_address_or_a_box_that_is_no_line_of_text() {
        for refused in [
            r#"ready {"url":"http://127.0.0.1:1"}"#,
            r#"{"url":"http://127.0.0.1:1"} ready"#,
            r#"{"url":"http://127.0.0.1:1"}{"url":"http://127.0.0.1:2"}"#,
            r#"{"url":"http://192.0.2.1:1"}"#,
            r#"{"url":"https://127.0.0.1:1"}"#,
            r#"{"url":"http://user@127.0.0.1:1"}"#,
            r#"{"box":"b"}"#,
            r#"{"url":"http://127.0.0.1:1","box":7}"#,
            r#"{"url":"http://127.0.0.1:1","box":""}"#,
            r#"{"url":"http://127.0.0.1:1","box":"a\nb"}"#,
            r#"["http://127.0.0.1:1"]"#,
            "",
        ] {
            assert_eq!(found_in(refused.as_bytes()), None, "{refused}");
        }
    }

    /// How a command that opens the way ended, and what it said.
    fn connected(script: &str) -> (Result<(), String>, Vec<String>) {
        let command = ["sh", "-c", script].map(str::to_owned);
        let mut told = Vec::new();
        let ended = connect(&command, &mut |line| told.push(line.to_owned()));
        (ended, told)
    }

    #[test]
    fn has_the_way_open_once_the_command_that_opens_it_ended_well_whatever_it_printed() {
        let began = Instant::now();
        let said = "starting the box".to_owned();
        assert_eq!(
            connected("echo starting the box >&2; echo ready; sleep 8 & exit 0"),
            (Ok(()), vec![said])
        );
        assert!(began.elapsed() < Duration::from_secs(5), "it waited");
    }

    #[test]
    fn says_why_the_command_that_opens_the_way_failed() {
        assert_eq!(
            connected("echo out of boxes >&2; exit 1").0,
            Err("its command said: out of boxes".to_owned())
        );
        assert_eq!(
            connected("exit 3").0,
            Err("its command failed and said nothing (exit status: 3)".to_owned())
        );
        let none = connect(&["/nowhere/at-all".to_owned()], &mut |_| {});
        let why = none.unwrap_err();
        assert!(
            why.starts_with("its command could not be started: "),
            "{why}"
        );
    }

    #[test]
    fn shows_what_the_command_says_and_takes_what_it_prints() {
        let (found, told) = asked(
            r#"printf 'signing \033[31min\n\n' >&2; echo '{"url":"http://127.0.0.1:5","box":"b"}'"#,
        );
        assert_eq!(found, Ok(at(5, Some("b"))));
        assert_eq!(told, ["signing [31min"]);
    }

    #[test]
    fn gives_the_commands_last_words_as_the_reason_it_failed() {
        let (found, _) = asked("for n in 1 2 3 4; do echo word $n >&2; done; exit 3");
        assert_eq!(found, Err(Unfound::Said("word 2 word 3 word 4".to_owned())));
        let (found, _) = asked("echo; exit 3");
        assert_eq!(
            found,
            Err("its command failed and said nothing (exit status: 3)".into())
        );
        let none = find(&["/nowhere/at-all".to_owned()], false, &mut |_| {});
        let Err(Unfound::Other(why)) = none else {
            panic!("not told as Bazhen's own words: {none:?}");
        };
        assert!(
            why.starts_with("its command could not be started: "),
            "{why}"
        );
    }

    #[test]
    fn gives_what_a_command_printed_as_the_reason_where_it_said_nothing_else() {
        let printed = r#"printf '{"error":"ran\033[31m out"}\n'"#;
        let (found, told) = asked(&format!("{printed}; exit 1"));
        assert_eq!(
            found,
            Err(Unfound::Said(r#"{"error":"ran [31m out"}"#.to_owned()))
        );
        assert_eq!(told, [""; 0]);
        let (found, _) = asked(&format!("{printed}; echo asleep >&2; exit 1"));
        assert_eq!(found, Err(Unfound::Said("asleep".to_owned())));
    }

    #[test]
    fn says_which_addresses_it_takes() {
        let (found, _) = asked(r#"echo '{"url":"http://localhost:5"}'"#);
        let Err(Unfound::Other(why)) = found else {
            panic!("not told as Bazhen's own words: {found:?}");
        };
        assert!(why.contains("http://127.0.0.1:<port>"), "{why}");
    }

    #[test]
    fn waits_for_no_process_the_command_left_that_goes_on_printing() {
        let began = Instant::now();
        let (found, _) = asked(
            r#"echo '{"url":"http://127.0.0.1:5"}'; (n=0; while [ $n -lt 160 ]; do n=$((n+1)); printf ' '; sleep 0.05; done) & exit 0"#,
        );
        assert_eq!(found, Ok(at(5, None)));
        assert!(began.elapsed() < Duration::from_secs(5), "it waited");
    }

    #[test]
    fn holds_few_of_the_lines_a_command_says_faster_than_they_are_shown() {
        /// Gives lines without end, and counts what was taken.
        struct Endless(std::sync::Arc<std::sync::atomic::AtomicUsize>);
        impl Read for Endless {
            fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
                into.fill(b'\n');
                self.0
                    .fetch_add(into.len(), std::sync::atomic::Ordering::Relaxed);
                Ok(into.len())
            }
        }
        let taken = std::sync::Arc::default();
        let said = words_of(Endless(std::sync::Arc::clone(&taken)));
        assert_eq!(said.recv(), Ok(String::new()));
        thread::sleep(Duration::from_millis(200));
        let taken = taken.load(std::sync::atomic::Ordering::Relaxed);
        assert!(taken < 100_000, "it took {taken} lines");
    }

    #[test]
    fn waits_for_no_process_the_command_left_with_its_output_open() {
        let began = Instant::now();
        let (found, _) = asked(r#"echo '{"url":"http://127.0.0.1:5"}'; sleep 8 & exit 0"#);
        assert_eq!(found, Ok(at(5, None)));
        assert!(began.elapsed() < Duration::from_secs(6), "it waited");
    }

    #[test]
    fn waits_for_no_process_the_command_left_that_goes_on_talking() {
        let began = Instant::now();
        let (found, _) = asked(
            r#"echo '{"url":"http://127.0.0.1:5"}'; (n=0; while [ $n -lt 90000 ]; do n=$((n+1)); echo a >&2; done; sleep 8) & exit 0"#,
        );
        assert_eq!(found, Ok(at(5, None)));
        assert!(began.elapsed() < Duration::from_secs(6), "it waited");
    }

    #[test]
    fn says_that_a_command_is_late_once_and_still_takes_its_answer() {
        let (found, told) = asked(r#"sleep 1; echo '{"url":"http://127.0.0.1:5"}'"#);
        assert_eq!(found, Ok(at(5, None)));
        assert_eq!(told, ["(late)"]);
    }

    #[test]
    fn takes_nothing_from_a_command_that_prints_too_much() {
        let (found, _) =
            asked(r#"echo '{"url":"http://127.0.0.1:5"}'; head -c 70000 /dev/zero | tr '\0' ' '"#);
        assert!(found.is_err(), "{found:?}");
    }
}
