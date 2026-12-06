//! The program each terminal of a soak runs, typed into its shell: `bazhen-soak worker <mode>
//! <name> <jsonl> [options]`. Every mode prints numbered marker lines, `#soak <name> <n>`, so a
//! line lost or repeated anywhere between this program and a viewer shows as a gap or a repeat in
//! the numbers, and probes the terminal with CPR and DA, timing the replies from inside the
//! terminal. What it observes goes to its own JSON lines file, never to the terminal:
//!
//! - `{"kind":"start","name":…,"mode":…,"pid":…,"t":…}`
//! - `{"kind":"probe","name":…,"t":…,"ms":<number>|null}`: null when no reply came in time
//! - `{"kind":"marker","name":…,"t":…,"n":…}`: every marker up to n has been written, once a probe
//!   round. Written means the OS took the bytes: they sit in the PTY, read by the holder or about
//!   to be. A worker can't know a viewer has them; the judge allows for that.
//! - `{"kind":"hup","name":…,"t":…}`
//! - `{"kind":"exit","name":…,"t":…,"why":"input-ended"|"input-failed"|"output-failed"}`
//!
//! It signals nothing, and ends when its terminal's input ends or fails, or it is hung up,
//! recording only the first of those.
//!
//! A probe's time is the holder's: in a flood, the bytes queued ahead of the probe are the holder's
//! to drain before it can read it, which is why flood writes are small.

pub mod run;

use std::time::{Duration, Instant};

const ESC: u8 = 0x1b;
/// Cursor position report, then primary device attributes.
pub const PROBE: &str = "\x1b[6n\x1b[c";

/// What a worker prints, round and round.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// An agent's stream, a turn at a time, a marker after each.
    Replay,
    /// Markers as fast as the terminal takes them for a while, then one a tick.
    Flood,
    /// A marker a tick.
    Idle,
    /// A marker a tick, and what is typed, printable only.
    Echo,
}

impl Mode {
    /// Its name on the command line and in the start record.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Replay => "replay",
            Self::Flood => "flood",
            Self::Idle => "idle",
            Self::Echo => "echo",
        }
    }

    fn named(name: &str) -> Option<Self> {
        [Self::Replay, Self::Flood, Self::Idle, Self::Echo]
            .into_iter()
            .find(|mode| mode.name() == name)
    }
}

/// Marker `n` of `name`, as a line of its own.
#[must_use]
pub fn marker(name: &str, n: u64) -> String {
    format!("#soak {name} {n}\r\n")
}

/// The marker numbers of `name` in `text`, in order, from whole marker lines only: one cut short
/// at the end of `text` might yet gain digits. Reads the raw stream, where a terminal's output
/// processing has turned each `\r\n` into `\r\r\n`, as well as rendered lines joined with `\n`.
#[must_use]
pub fn markers_in(text: &str, name: &str) -> Vec<u64> {
    let head = format!("#soak {name} ");
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(&head) {
        rest = rest.get(at + head.len()..).unwrap_or_default();
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        let after = rest.get(digits..).unwrap_or_default();
        let ends = after.trim_start_matches('\r').starts_with('\n');
        if let (true, Some(Ok(n))) = (ends && digits > 0, rest.get(..digits).map(str::parse)) {
            found.push(n);
        }
    }
    found
}

/// Where a turn of the agent's stream starts: a tool call's coloured bullet, `ESC [38;5;<n>m●`.
fn turn_starts_at(stream: &str, at: usize) -> bool {
    let Some(rest) = stream.get(at..).and_then(|r| r.strip_prefix("\x1b[38;5;")) else {
        return false;
    };
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    digits > 0 && rest.get(digits..).is_some_and(|r| r.starts_with("m●"))
}

/// An agent's stream cut into turns, each starting at a tool call. A marker printed between turns
/// is never drawn over: the stream moves the cursor back only within a turn, to repaint its own
/// spinner and box.
#[must_use]
pub fn replay_turns(lines: usize) -> Vec<String> {
    let stream = bazhen_tools::stream::agent_stream(lines);
    let mut cuts: Vec<usize> = stream
        .match_indices('\x1b')
        .map(|(at, _)| at)
        .filter(|at| *at > 0 && turn_starts_at(&stream, *at))
        .collect();
    cuts.push(stream.len());
    let mut from = 0;
    cuts.into_iter()
        .filter_map(|to| {
            let turn = stream.get(from..to).map(str::to_owned);
            from = to;
            turn
        })
        .collect()
}

/// Whether a flood that started `elapsed` ago is in its on phase.
#[must_use]
pub fn flooding(elapsed: Duration, on: Duration, off: Duration) -> bool {
    let period = on + off;
    period.is_zero() || elapsed.as_nanos() % period.as_nanos() < on.as_nanos()
}

/// What an echo terminal prints of what was typed: printable ASCII only, so no typed CR, tab or
/// backspace moves the cursor onto a marker line and breaks it.
#[must_use]
pub fn printable(typed: &[u8]) -> String {
    typed
        .iter()
        .filter(|b| (0x20..=0x7e).contains(*b))
        .map(|b| char::from(*b))
        .collect()
}

/// What the terminal sent, split into probe replies and typed input.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Replies {
    pub cpr: usize,
    pub da: usize,
    /// Everything that isn't a reply, as typed into the terminal.
    pub(crate) typed: Vec<u8>,
    /// The start of a reply still coming, to read again with what follows.
    pub(crate) rest: Vec<u8>,
}

impl Replies {
    /// What the terminal sent next, read on from where these left off: the replies of both, and
    /// what was typed in both.
    #[must_use]
    pub fn then(self, more: &[u8]) -> Self {
        let mut input = self.rest;
        input.extend_from_slice(more);
        let next = take_replies(&input);
        let mut typed = self.typed;
        typed.extend(next.typed);
        Self {
            cpr: self.cpr + next.cpr,
            da: self.da + next.da,
            typed,
            rest: next.rest,
        }
    }
}

/// The length of the reply `bytes` starts with, as CPR (`ESC [ n ; m R`) or DA (`ESC [ ? … c`), or
/// whether it could still become one once more bytes come.
enum Reply {
    Cpr(usize),
    Da(usize),
    Partial,
    None,
}

fn reply(bytes: &[u8]) -> Reply {
    let Some(body) = bytes.strip_prefix(b"\x1b[") else {
        return if bytes == [ESC] {
            Reply::Partial
        } else {
            Reply::None
        };
    };
    let params = body
        .iter()
        .take_while(|b| b.is_ascii_digit() || **b == b';' || **b == b'?')
        .count();
    let (head, tail) = body.split_at(params);
    let row_col = |p: &[u8]| {
        let numbers: Vec<&[u8]> = p.split(|b| *b == b';').collect();
        numbers.len() == 2
            && numbers
                .iter()
                .all(|n| !n.is_empty() && n.iter().all(u8::is_ascii_digit))
    };
    match tail.first() {
        None => Reply::Partial,
        Some(b'R') if row_col(head) => Reply::Cpr(params + 3),
        Some(b'c') if head.first() == Some(&b'?') && !head.iter().skip(1).any(|b| *b == b'?') => {
            Reply::Da(params + 3)
        }
        Some(_) => Reply::None,
    }
}

/// Splits what the terminal sent into probe replies and typed input. Unknown escapes lose their
/// ESC.
#[must_use]
pub fn take_replies(input: &[u8]) -> Replies {
    let mut replies = Replies::default();
    let mut at = 0;
    while let Some(tail) = input.get(at..).filter(|t| !t.is_empty()) {
        if tail.first() != Some(&ESC) {
            let next = tail.iter().position(|b| *b == ESC).unwrap_or(tail.len());
            replies
                .typed
                .extend_from_slice(tail.get(..next).unwrap_or_default());
            at += next;
            continue;
        }
        match reply(tail) {
            Reply::Cpr(len) => {
                replies.cpr += 1;
                at += len;
            }
            Reply::Da(len) => {
                replies.da += 1;
                at += len;
            }
            Reply::Partial => {
                replies.rest = tail.to_vec();
                return replies;
            }
            Reply::None => at += 1,
        }
    }
    replies
}

#[derive(Debug)]
struct Pending {
    id: u64,
    sent: Instant,
    cpr: bool,
    da: bool,
}

/// One probe at a time. A probe is answered once both its replies are read; one whose time runs out
/// first is a probe never answered, and no probe follows it for `quiet`, so a reply that comes late
/// lands with no probe waiting rather than being taken for the next one's.
#[derive(Debug)]
pub struct Prober {
    quiet: Duration,
    pending: Option<Pending>,
    quiet_until: Option<Instant>,
    sent: u64,
}

impl Prober {
    #[must_use]
    pub const fn new(quiet: Duration) -> Self {
        Self {
            quiet,
            pending: None,
            quiet_until: None,
            sent: 0,
        }
    }

    /// Starts a probe at `now` and gives its id; none while one waits, or soon after one expired.
    pub fn send(&mut self, now: Instant) -> Option<u64> {
        if self.pending.is_some() || self.quiet_until.is_some_and(|until| now < until) {
            return None;
        }
        self.sent += 1;
        self.pending = Some(Pending {
            id: self.sent,
            sent: now,
            cpr: false,
            da: false,
        });
        Some(self.sent)
    }

    /// Replies read from the terminal at `now`; the waiting probe's time once it has both.
    pub fn read(&mut self, cpr: usize, da: usize, now: Instant) -> Option<Duration> {
        let pending = self.pending.as_mut()?;
        pending.cpr |= cpr > 0;
        pending.da |= da > 0;
        if !(pending.cpr && pending.da) {
            return None;
        }
        let sent = pending.sent;
        self.pending = None;
        Some(now.saturating_duration_since(sent))
    }

    /// Probe `id`'s time ran out at `now`: whether it was still waiting, and so never answered.
    pub fn expire(&mut self, id: u64, now: Instant) -> bool {
        if self.pending.as_ref().is_none_or(|p| p.id != id) {
            return false;
        }
        self.pending = None;
        self.quiet_until = Some(now + self.quiet);
        true
    }
}

/// How a worker runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    pub mode: Mode,
    pub name: String,
    pub out: std::path::PathBuf,
    pub probe_every: Duration,
    pub probe_timeout: Duration,
    pub marker_every: Duration,
    pub lines_per_second: u64,
    pub flood_on: Duration,
    pub flood_off: Duration,
    /// Reads replies only this long after each probe, to prove a slow reply is reported.
    pub slow_probe: Duration,
}

pub const USAGE: &str = "usage: bazhen-soak worker <replay|flood|idle|echo> <name> <jsonl> \
    [--probe-every ms] [--probe-timeout ms] [--marker-every ms] [--lines-per-second n] \
    [--flood-on ms] [--flood-off ms] [--slow-probe ms]";

/// Each option, its default, and the least it takes.
const COUNTS: [(&str, u64, u64); 7] = [
    ("probe-every", 10_000, 1),
    ("probe-timeout", 1_000, 1),
    ("marker-every", 1_000, 1),
    ("lines-per-second", 50, 1),
    ("flood-on", 60_000, 1),
    ("flood-off", 300_000, 0),
    ("slow-probe", 0, 0),
];

/// A worker's options from its arguments.
///
/// # Errors
///
/// The usage, or what is wrong with a name or a count.
pub fn parse(args: &[String]) -> Result<Options, String> {
    let mut positionals = Vec::new();
    let mut given: Vec<(&str, &str)> = Vec::new();
    let mut words = args.iter();
    while let Some(word) = words.next() {
        let Some(flag) = word.strip_prefix("--") else {
            positionals.push(word.as_str());
            continue;
        };
        let (key, value) = match flag.split_once('=') {
            Some((key, value)) => (key, value),
            None => (flag, words.next().ok_or(USAGE)?.as_str()),
        };
        if !COUNTS.iter().any(|(known, _, _)| *known == key) {
            return Err(USAGE.to_owned());
        }
        given.push((key, value));
    }
    let [mode, name, out] = positionals.as_slice() else {
        return Err(USAGE.to_owned());
    };
    let mode = Mode::named(mode).ok_or(USAGE)?;
    if name.is_empty() || name.chars().any(char::is_whitespace) {
        return Err(format!("a worker's name has no spaces: {name}"));
    }
    let count = |key: &str| -> Result<u64, String> {
        let (_, default, least) = COUNTS.iter().find(|(k, _, _)| *k == key).ok_or(USAGE)?;
        let value = given.iter().rev().find(|(k, _)| *k == key).map(|(_, v)| *v);
        let n = value.map_or(Ok(*default), str::parse::<u64>);
        n.ok()
            .filter(|n| n >= least)
            .ok_or_else(|| format!("--{key} takes a whole number ≥ {least}"))
    };
    let ms = |key: &str| count(key).map(Duration::from_millis);
    Ok(Options {
        mode,
        name: (*name).to_owned(),
        out: (*out).into(),
        probe_every: ms("probe-every")?,
        probe_timeout: ms("probe-timeout")?,
        marker_every: ms("marker-every")?,
        lines_per_second: count("lines-per-second")?,
        flood_on: ms("flood-on")?,
        flood_off: ms("flood-off")?,
        slow_probe: ms("slow-probe")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|a| (*a).to_owned()).collect()
    }

    #[test]
    fn reads_whole_marker_lines_of_its_name_from_the_raw_stream_or_rendered_lines() {
        let raw = "#soak a 1\r\r\n#soak b 9\r\r\ntyped\x1b[6n#soak a 2\r\n#soak a 3\n#soak a 4";
        assert_eq!(markers_in(raw, "a"), [1, 2, 3]);
        assert_eq!(
            markers_in("#soak a \r\n#soak a 5x\r\n", "a"),
            [] as [u64; 0]
        );
        assert_eq!(marker("a", 7), "#soak a 7\r\n");
    }

    #[test]
    fn cuts_the_agent_stream_into_turns_that_each_start_at_a_tool_call_and_join_back() {
        let turns = replay_turns(300);
        assert!(turns.len() > 3, "{}", turns.len());
        assert_eq!(turns.concat(), bazhen_tools::stream::agent_stream(300));
        assert!(
            turns.iter().skip(1).all(|turn| turn_starts_at(turn, 0)),
            "a turn starts elsewhere"
        );
    }

    #[test]
    fn echoes_printable_ascii_only() {
        assert_eq!(printable(b"ab\r\t\x08c~\x7f\xc3\xa9"), "abc~");
    }

    #[test]
    fn counts_cpr_and_da_replies_holding_back_one_cut_short_and_dropping_an_unknown_esc() {
        let got = take_replies(b"x\x1b[12;40Ry\x1b[?62;22cz\x1b[2J\x1b[?6");
        assert_eq!(
            got,
            Replies {
                cpr: 1,
                da: 1,
                typed: b"xyz[2J".to_vec(),
                rest: b"\x1b[?6".to_vec(),
            }
        );
        assert_eq!(take_replies(b"\x1b").rest, b"\x1b");
        let input = b"x\x1b[12;40Ry\x1b[?62;22c";
        let whole = take_replies(input);
        for at in 0..input.len() {
            let (first, second) = input.split_at(at);
            assert_eq!(take_replies(first).then(second), whole, "split at {at}");
        }
        assert_eq!(take_replies(b"\x1b[1R").cpr, 0);
    }

    #[test]
    fn times_a_probe_to_its_second_reply_and_waits_after_one_that_ran_out() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut prober = Prober::new(Duration::from_millis(500));
        assert_eq!(prober.send(at(0)), Some(1));
        assert_eq!(prober.send(at(1)), None, "a second probe while one waits");
        assert_eq!(prober.read(1, 0, at(5)), None);
        assert_eq!(prober.read(0, 1, at(8)), Some(Duration::from_millis(8)));
        assert!(!prober.expire(1, at(1000)), "an answered probe's timer");
        assert_eq!(prober.send(at(1000)), Some(2));
        assert!(prober.expire(2, at(2000)));
        assert_eq!(prober.read(1, 1, at(2001)), None, "a late reply to none");
        assert_eq!(prober.send(at(2400)), None, "quiet after one ran out");
        assert_eq!(prober.send(at(2500)), Some(3));
        assert!(
            !prober.expire(2, at(2600)),
            "an old timer leaves a newer probe"
        );
    }

    #[test]
    fn floods_for_its_on_time_then_rests_for_its_off_time_round_and_round() {
        let ms = Duration::from_millis;
        let phases: Vec<bool> = [0, 9, 10, 29, 30, 39, 40]
            .into_iter()
            .map(|t| flooding(ms(t), ms(10), ms(20)))
            .collect();
        assert_eq!(phases, [true, true, false, false, true, true, false]);
    }

    #[test]
    fn takes_a_mode_a_name_and_a_file_with_the_soaks_rates_by_default() {
        let options = parse(&args(&[
            "flood",
            "f1",
            "/x.jsonl",
            "--flood-off=0",
            "--slow-probe",
            "5",
        ]));
        assert_eq!(
            options,
            Ok(Options {
                mode: Mode::Flood,
                name: "f1".to_owned(),
                out: "/x.jsonl".into(),
                probe_every: Duration::from_secs(10),
                probe_timeout: Duration::from_secs(1),
                marker_every: Duration::from_secs(1),
                lines_per_second: 50,
                flood_on: Duration::from_secs(60),
                flood_off: Duration::ZERO,
                slow_probe: Duration::from_millis(5),
            })
        );
    }

    #[test]
    fn refuses_an_unknown_mode_or_option_a_missing_file_a_spaced_name_and_a_bad_count() {
        for bad in [
            &["stream", "a", "o"][..],
            &["idle", "a"],
            &["idle", "a", "o", "p"],
            &["idle", "a b", "o"],
            &["idle", "a", "o", "--probe-every", "0"],
            &["idle", "a", "o", "--probe-every", "1.5"],
            &["idle", "a", "o", "--probe-every"],
            &["idle", "a", "o", "--fast", "1"],
        ] {
            assert!(parse(&args(bad)).is_err(), "{bad:?}");
        }
    }
}
