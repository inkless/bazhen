//! Where a terminal's holder incarnation is, as the daemon records it beside the terminal: its
//! `locator`, a JSON object of strings, with the keys the TypeScript daemon wrote too and the
//! daemon's peer reader takes (`holderPid`, `childPid`).

use std::path::PathBuf;

use bazhen_holder::{process, start_time};
use bazhen_holder_proto::body::{Generation, HelloReply, Pid, StartTime};
use bazhen_host_guard::holder::{HolderProcess, START_SKEW_S};
use bazhen_protocol::ids::TerminalId;
use serde_json::Value;

const SOCKET: &str = "socket";
const HOLDER_PID: &str = "holderPid";
const HOLDER_START: &str = "holderStart";
const CHILD_PID: &str = "childPid";
const CHILD_START: &str = "childStart";
const GENERATION: &str = "generation";
const HOLDER_MARK: &str = "holderMark";

/// The holder that runs a terminal, and the process it runs for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HolderLocator {
    pub socket: PathBuf,
    pub holder_pid: Pid,
    pub holder_start: StartTime,
    pub child_pid: Pid,
    pub child_start: StartTime,
    /// `None` for a locator that records none, on which no verb acts.
    pub generation: Option<Generation>,
    /// The holder's mark, as host-guard checks a holder by: `None` where none was read and
    /// proven the holder's own, and the holder is checked by its start alone.
    pub holder_mark: Option<u64>,
}

/// One holder incarnation of a terminal: what the runtime gives back from `create`, and acts on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HolderRef {
    pub terminal_id: TerminalId,
    pub locator: HolderLocator,
}

/// A locator that names no holder: not a JSON object, or a key missing or not a whole number as
/// the daemon writes one.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("refusing the holder locator: {why}")]
pub struct LocatorError {
    pub why: String,
}

impl HolderLocator {
    /// The locator of the holder that said `hello`, at `socket`, with `holder_mark`.
    pub fn of(socket: PathBuf, hello: &HelloReply, holder_mark: Option<u64>) -> Self {
        Self {
            socket,
            holder_pid: hello.holder_pid,
            holder_start: hello.holder_start,
            child_pid: hello.child_pid,
            child_start: hello.child_start,
            generation: Some(hello.generation),
            holder_mark,
        }
    }

    /// The JSON the daemon records, every value a string, in the TypeScript daemon's order, then
    /// the holder's mark where there is one.
    ///
    /// # Errors
    ///
    /// When the socket's path isn't UTF-8, as no holder's is.
    pub fn encode(&self) -> Result<String, LocatorError> {
        let socket = self.socket.to_str().ok_or_else(|| LocatorError {
            why: format!("its socket {} isn't UTF-8", self.socket.display()),
        })?;
        let mut fields = vec![
            (SOCKET, socket.to_owned()),
            (HOLDER_PID, self.holder_pid.get().to_string()),
            (HOLDER_START, self.holder_start.get().to_string()),
            (CHILD_PID, self.child_pid.get().to_string()),
            (CHILD_START, self.child_start.get().to_string()),
        ];
        if let Some(generation) = self.generation {
            fields.push((GENERATION, generation.get().to_string()));
        }
        if let Some(mark) = self.holder_mark {
            fields.push((HOLDER_MARK, mark.to_string()));
        }
        let body: Vec<String> = fields
            .into_iter()
            .map(|(key, value)| format!("{}:{}", Value::from(key), Value::from(value)))
            .collect();
        Ok(format!("{{{}}}", body.join(",")))
    }

    /// The locator `encode` wrote. One with no `generation` reads as unnumbered, and one with no
    /// `holderMark`, as a daemon that read none wrote, as unmarked.
    ///
    /// # Errors
    ///
    /// When it isn't a JSON object of strings naming a socket, a holder and its child.
    pub fn decode(text: &str) -> Result<Self, LocatorError> {
        let refuse = |why: String| LocatorError { why };
        let fields = match bazhen_json::from_slice(text.as_bytes()) {
            Ok(Value::Object(fields)) => fields,
            Ok(_) => return Err(refuse("it isn't a JSON object".to_owned())),
            Err(e) => return Err(refuse(e.to_string())),
        };
        let text_of = |key: &str| match fields.get(key) {
            Some(Value::String(value)) => Ok(Some(value.as_str())),
            None => Ok(None),
            Some(_) => Err(refuse(format!("its {key} isn't a string"))),
        };
        let number = |key: &str| -> Result<Option<u64>, LocatorError> {
            let Some(value) = text_of(key)? else {
                return Ok(None);
            };
            // Compared as text with what a holder says, so only the digits the daemon writes.
            match value.parse::<u64>() {
                Ok(n) if n.to_string() == value => Ok(Some(n)),
                _ => Err(refuse(format!("its {key} {value:?} isn't a whole number"))),
            }
        };
        let required = |key: &str| {
            number(key)?.ok_or_else(|| LocatorError {
                why: format!("it has no {key}"),
            })
        };
        let bounded = |key: &str, n: u64| LocatorError {
            why: format!("its {key} {n} is out of range"),
        };
        let pid = |key: &str| {
            let n = required(key)?;
            Pid::new(n).map_err(|_| bounded(key, n))
        };
        let start = |key: &str| {
            let n = required(key)?;
            StartTime::new(n).map_err(|_| bounded(key, n))
        };
        let socket = text_of(SOCKET)?.ok_or_else(|| LocatorError {
            why: "it has no socket".to_owned(),
        })?;
        let generation = match number(GENERATION)? {
            Some(n) => Some(Generation::new(n).map_err(|_| bounded(GENERATION, n))?),
            None => None,
        };
        Ok(Self {
            socket: PathBuf::from(socket),
            holder_pid: pid(HOLDER_PID)?,
            holder_start: start(HOLDER_START)?,
            child_pid: pid(CHILD_PID)?,
            child_start: start(CHILD_START)?,
            generation,
            holder_mark: number(HOLDER_MARK)?,
        })
    }

    /// Whether `hello` came from the holder this records.
    pub(crate) fn is_holder_of(&self, hello: &HelloReply) -> bool {
        hello.holder_pid == self.holder_pid && hello.holder_start == self.holder_start
    }
}

impl HolderRef {
    /// The holder process the locator records, as host-guard checks one; `None` for a pid no
    /// process here can have.
    pub fn holder(&self) -> Option<HolderProcess> {
        Some(HolderProcess {
            pid: os_pid(self.locator.holder_pid)?,
            start: self.locator.holder_start.get(),
            mark: self.locator.holder_mark,
        })
    }
}

/// The process a terminal ran when this was read: its pid and its mark, the start
/// `start_time::mark` reads, which no clock step moves, so that a process that takes the pid later
/// is never taken for it. It is only ever read: nothing sends it a signal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChildProcess {
    pid: rustix::process::Pid,
    mark: u64,
}

impl ChildProcess {
    /// Whether it has ended, reaped or not; `None` where it can't be read.
    pub fn ended(self) -> Option<bool> {
        process::has_ended(self.pid, self.mark).ok()
    }
}

impl HolderLocator {
    /// The process it records as its terminal's; `None` where no process has that pid, or one
    /// that started more than `START_SKEW_S` from the start recorded, or it can't be read.
    pub fn child(&self) -> Option<ChildProcess> {
        let pid = os_pid(self.child_pid)?;
        // The mark first: where the pid changes hands between the two, it is the process's that
        // left, which reads as ended.
        let mark = start_time::mark(pid).ok()?;
        let start = start_time::of(pid).ok()?.get();
        (start.abs_diff(self.child_start.get()) <= START_SKEW_S)
            .then_some(ChildProcess { pid, mark })
    }
}

/// A pid as the kernel takes it, when it is one.
pub(crate) fn os_pid(pid: Pid) -> Option<rustix::process::Pid> {
    i32::try_from(pid.get())
        .ok()
        .and_then(rustix::process::Pid::from_raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn locator(generation: Option<u64>) -> HolderLocator {
        HolderLocator {
            socket: PathBuf::from("/run/bz/holders/term_1.sock"),
            holder_pid: Pid::new(700).unwrap(),
            holder_start: StartTime::new(1_700_000_000).unwrap(),
            child_pid: Pid::new(701).unwrap(),
            child_start: StartTime::new(1_700_000_001).unwrap(),
            generation: generation.map(|g| Generation::new(g).unwrap()),
            holder_mark: None,
        }
    }

    fn marked(mark: u64) -> HolderLocator {
        HolderLocator {
            holder_mark: Some(mark),
            ..locator(Some(3))
        }
    }

    /// The child ends as its input does, so no signal is sent.
    #[test]
    fn finds_the_process_it_records_by_its_start_and_says_once_that_has_ended() {
        let mut child = std::process::Command::new("sh")
            .args(["-c", "read _"])
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let start = start_time::of(rustix::process::Pid::from_child(&child)).unwrap();
        let recorded = |later: u64| HolderLocator {
            child_pid: Pid::new(child.id().into()).unwrap(),
            child_start: StartTime::new(start.get() + later).unwrap(),
            ..locator(Some(0))
        };
        let (its, stepped, anothers) = (
            recorded(0).child(),
            recorded(START_SKEW_S).child(),
            recorded(START_SKEW_S + 1).child(),
        );
        let its_locator = recorded(0);
        let running = its.map(ChildProcess::ended);
        drop(child.stdin.take());
        child.wait().unwrap();
        assert_eq!(
            (running, its.map(ChildProcess::ended), its_locator.child()),
            (Some(Some(false)), Some(Some(true)), None)
        );
        assert_eq!((stepped, anothers), (its, None));
    }

    #[test]
    fn writes_every_key_as_a_string_in_the_order_the_typescript_daemon_does() {
        assert_eq!(
            locator(Some(3)).encode().unwrap(),
            r#"{"socket":"/run/bz/holders/term_1.sock","holderPid":"700","holderStart":"1700000000","childPid":"701","childStart":"1700000001","generation":"3"}"#
        );
    }

    #[test]
    fn writes_the_holder_s_mark_last_and_only_where_there_is_one() {
        assert_eq!(
            marked(123_456).encode().unwrap(),
            r#"{"socket":"/run/bz/holders/term_1.sock","holderPid":"700","holderStart":"1700000000","childPid":"701","childStart":"1700000001","generation":"3","holderMark":"123456"}"#
        );
    }

    /// A locator a daemon wrote before it read marks reads as unmarked, so its holder is checked
    /// by its start alone, rather than refused and left with no daemon to close it.
    #[test]
    fn reads_back_a_mark_and_one_with_none_as_unmarked() {
        let back = [marked(0), marked(123_456), locator(Some(3))]
            .map(|written| HolderLocator::decode(&written.encode().unwrap()));
        assert_eq!(
            back,
            [Ok(marked(0)), Ok(marked(123_456)), Ok(locator(Some(3)))]
        );
        let holder = |locator: HolderLocator| {
            HolderRef {
                terminal_id: TerminalId::mint(1, [1; 16]),
                locator,
            }
            .holder()
            .map(|holder| holder.mark)
        };
        assert_eq!(
            [holder(marked(123_456)), holder(locator(Some(3)))],
            [Some(Some(123_456)), Some(None)]
        );
    }

    #[test]
    fn reads_back_what_it_wrote_and_one_with_no_generation_as_unnumbered() {
        let back = [Some(3), None].map(|g| HolderLocator::decode(&locator(g).encode().unwrap()));
        assert_eq!(back, [Ok(locator(Some(3))), Ok(locator(None))]);
    }

    #[test]
    fn refuses_a_locator_naming_no_holder_or_one_not_written_as_the_daemon_writes() {
        let written = locator(Some(0)).encode().unwrap();
        let refused = [
            "[]".to_owned(),
            written.replace(r#""holderPid":"700","#, ""),
            written.replace(r#""700""#, r#""0700""#),
            written.replace(r#""700""#, "700"),
            written.replace(r#""701""#, r#""0""#),
            marked(5).encode().unwrap().replace(r#""5""#, r#""05""#),
        ];
        let whys: Vec<_> = refused
            .iter()
            .map(|text| HolderLocator::decode(text).map_err(|e| e.why))
            .collect();
        assert_eq!(
            whys,
            [
                Err("it isn't a JSON object".to_owned()),
                Err("it has no holderPid".to_owned()),
                Err(r#"its holderPid "0700" isn't a whole number"#.to_owned()),
                Err("its holderPid isn't a string".to_owned()),
                Err("its childPid 0 is out of range".to_owned()),
                Err(r#"its holderMark "05" isn't a whole number"#.to_owned()),
            ]
        );
    }

    #[test]
    fn reads_a_locator_past_a_key_named_like_serde_json_raw_value_and_none_wrapped_in_one() {
        let written = locator(Some(3)).encode().unwrap();
        let token = serde_json::to_string("$serde_json::private::RawValue").unwrap();
        let beside = written.replacen('{', &format!(r#"{{{token}:"[","#), 1);
        assert_eq!(
            HolderLocator::decode(&beside),
            Ok(locator(Some(3))),
            "{beside}"
        );
        let quoted = serde_json::to_string(&written).unwrap();
        let wrapped = format!("{{{token}:{quoted}}}");
        assert!(HolderLocator::decode(&wrapped).is_err(), "{wrapped}");
    }
}
