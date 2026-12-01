//! What the stand-in is given, the refs of the terminals it follows, and what it prints of them,
//! one JSON line per event.

use std::error::Error;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use bazhen_host_guard::scope::{Containment, TerminalCaps};
use bazhen_protocol::ids::TerminalId;
use bazhen_runtime_holder::{HealthState, HolderLocator, HolderRef, LocatorError, StreamEnd};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// One line the stand-in prints, of the terminal `t`, or of none when `t` is empty.
#[derive(Debug, Serialize)]
pub(crate) struct Line<'a> {
    t: &'a str,
    #[serde(flatten)]
    event: Event,
}

/// What happened, as the line's `type` and the fields beside it.
#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub(crate) enum Event {
    /// An attach, at `offset`, whose snapshot `vt` draws the terminal there, in base64.
    Attached {
        offset: u64,
        vt: String,
    },
    /// Output that followed, in base64.
    Data {
        bytes: String,
    },
    /// The stream closed, `"behind"` or `"ended"`.
    Closed {
        why: &'static str,
    },
    /// An attach refused, after which the terminal isn't followed.
    Refused {
        error: String,
    },
    /// A failure the runtime reported that no attach waited on.
    Error {
        error: String,
    },
    Exhausting,
    /// Every descriptor taken, `fds` of them by the stand-in.
    Exhausted {
        fds: usize,
    },
    Freed,
    /// What the runtime's health says of the refs, as the daemon's API names its `state`.
    Health {
        state: &'static str,
    },
    /// Whether the terminal is gone, as the runtime proves it.
    Gone {
        gone: bool,
    },
    /// New terminals start in scopes of this systemd.
    Scoped {
        systemd: u32,
    },
    /// New terminals start uncontained, and why.
    Uncontained {
        why: String,
    },
}

impl Event {
    pub(crate) fn attached(offset: u64, vt: &[u8]) -> Self {
        Self::Attached {
            offset,
            vt: STANDARD.encode(vt),
        }
    }

    pub(crate) fn data(bytes: &[u8]) -> Self {
        Self::Data {
            bytes: STANDARD.encode(bytes),
        }
    }

    pub(crate) fn health(state: HealthState) -> Self {
        Self::Health {
            state: match state {
                HealthState::Healthy => "healthy",
                HealthState::NotRunning => "not-running",
                HealthState::Unreachable => "unreachable",
            },
        }
    }

    pub(crate) fn containment(containment: Containment) -> Self {
        match containment {
            Containment::Scoped(scoped) => Self::Scoped {
                systemd: scoped.systemd,
            },
            Containment::Uncontained { why } => Self::Uncontained { why },
        }
    }

    pub(crate) fn closed(end: StreamEnd) -> Self {
        Self::Closed {
            why: match end {
                StreamEnd::Behind => "behind",
                StreamEnd::Ended => "ended",
            },
        }
    }
}

impl<'a> Line<'a> {
    pub(crate) fn new(t: &'a str, event: Event) -> Self {
        Self { t, event }
    }

    /// The line as printed, without its newline.
    pub(crate) fn render(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|e| {
            format!(
                r#"{{"t":"","type":"error","error":{}}}"#,
                Value::from(format!("a line can't be written: {e}"))
            )
        })
    }
}

/// `error` and each error under it, as `<error>: <cause>: ...`.
pub(crate) fn told(error: &dyn Error) -> String {
    let mut text = error.to_string();
    let mut cause = error.source();
    while let Some(under) = cause {
        text.push_str(": ");
        text.push_str(&under.to_string());
        cause = under.source();
    }
    text
}

/// A ref as `startTerminal` in `tests/support/holder-spawn.ts` writes one: its other fields, if
/// any, aren't read.
#[derive(Debug, Deserialize)]
struct Given {
    #[serde(rename = "terminalId")]
    terminal_id: String,
    locator: Value,
}

/// Refs that name no terminals the stand-in can follow.
#[derive(Debug, thiserror::Error)]
pub(crate) enum RefsError {
    #[error("the refs given are not refs: {0}")]
    Json(#[from] serde_json::Error),
    #[error("{0:?} is no terminal id")]
    TerminalId(String),
    #[error("terminal {terminal_id}: {source}")]
    Locator {
        terminal_id: String,
        #[source]
        source: LocatorError,
    },
}

/// The refs `text` holds, a JSON array of refs, in its order.
pub(crate) fn parse_refs(text: &str) -> Result<Vec<HolderRef>, RefsError> {
    let given: Vec<Given> = serde_json::from_str(text)?;
    given
        .into_iter()
        .map(|given| {
            let terminal_id = TerminalId::parse(&given.terminal_id)
                .ok_or_else(|| RefsError::TerminalId(given.terminal_id.clone()))?;
            let locator = HolderLocator::decode(&given.locator.to_string()).map_err(|source| {
                RefsError::Locator {
                    terminal_id: given.terminal_id.clone(),
                    source,
                }
            })?;
            Ok(HolderRef {
                terminal_id,
                locator,
            })
        })
        .collect()
}

/// Caps as `holder-containment.ts` in `tests/support` gives them: each of the three, and nothing
/// else.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct GivenCaps {
    terminal: String,
    total: String,
    swap: String,
}

/// The caps `text` holds, a JSON object of `terminal`, `total` and `swap`.
pub(crate) fn parse_caps(text: &str) -> Result<TerminalCaps, serde_json::Error> {
    let given: GivenCaps = serde_json::from_str(text)?;
    Ok(TerminalCaps {
        terminal: given.terminal,
        total: given.total,
        swap: given.swap,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const TERMINAL: &str = "term_0190a1b2c3d47abc8def0123456789a1";

    fn locator() -> Value {
        serde_json::json!({
            "socket": format!("/run/bazhen/holders/{TERMINAL}.sock"),
            "holderPid": "41",
            "holderStart": "1700000000",
            "childPid": "42",
            "childStart": "1700000001",
            "generation": "0",
        })
    }

    #[test]
    fn prints_each_event_as_the_line_the_chaos_test_reads() {
        let lines = [
            Line::new(TERMINAL, Event::attached(12, b"\x1b[Hhi")),
            Line::new(TERMINAL, Event::data(&[0, 255, b'\n'])),
            Line::new(TERMINAL, Event::closed(StreamEnd::Behind)),
            Line::new(TERMINAL, Event::closed(StreamEnd::Ended)),
            Line::new(
                TERMINAL,
                Event::Refused {
                    error: "gone \"now\"".to_owned(),
                },
            ),
            Line::new(
                "",
                Event::Error {
                    error: "lost".to_owned(),
                },
            ),
            Line::new("", Event::Exhausting),
            Line::new("", Event::Exhausted { fds: 250 }),
            Line::new("", Event::Freed),
            Line::new("", Event::health(HealthState::Healthy)),
            Line::new("", Event::health(HealthState::NotRunning)),
            Line::new("", Event::health(HealthState::Unreachable)),
            Line::new(TERMINAL, Event::Gone { gone: true }),
            Line::new(TERMINAL, Event::Gone { gone: false }),
        ];
        let t = TERMINAL;
        assert_eq!(
            lines.iter().map(Line::render).collect::<Vec<_>>(),
            [
                format!(r#"{{"t":"{t}","type":"attached","offset":12,"vt":"G1tIaGk="}}"#),
                format!(r#"{{"t":"{t}","type":"data","bytes":"AP8K"}}"#),
                format!(r#"{{"t":"{t}","type":"closed","why":"behind"}}"#),
                format!(r#"{{"t":"{t}","type":"closed","why":"ended"}}"#),
                format!(r#"{{"t":"{t}","type":"refused","error":"gone \"now\""}}"#),
                r#"{"t":"","type":"error","error":"lost"}"#.to_owned(),
                r#"{"t":"","type":"exhausting"}"#.to_owned(),
                r#"{"t":"","type":"exhausted","fds":250}"#.to_owned(),
                r#"{"t":"","type":"freed"}"#.to_owned(),
                r#"{"t":"","type":"health","state":"healthy"}"#.to_owned(),
                r#"{"t":"","type":"health","state":"not-running"}"#.to_owned(),
                r#"{"t":"","type":"health","state":"unreachable"}"#.to_owned(),
                format!(r#"{{"t":"{t}","type":"gone","gone":true}}"#),
                format!(r#"{{"t":"{t}","type":"gone","gone":false}}"#),
            ]
        );
    }

    #[test]
    fn reads_each_ref_as_the_holder_its_locator_names() {
        let text = serde_json::json!([
            { "terminalId": TERMINAL, "runtime": "holder", "locator": locator() },
        ])
        .to_string();
        let refs = parse_refs(&text).unwrap();
        assert_eq!(
            refs,
            [HolderRef {
                terminal_id: TerminalId::parse(TERMINAL).unwrap(),
                locator: HolderLocator::decode(&locator().to_string()).unwrap(),
            }]
        );
        assert_eq!(refs[0].locator.holder_pid.get(), 41);
    }

    #[test]
    fn refuses_refs_that_name_no_terminal_or_no_holder() {
        let refused = |text: Value| parse_refs(&text.to_string()).map(|_| ()).unwrap_err();
        assert!(matches!(
            refused(serde_json::json!({ "terminalId": TERMINAL })),
            RefsError::Json(_)
        ));
        assert!(matches!(
            refused(serde_json::json!([{ "terminalId": TERMINAL }])),
            RefsError::Json(_)
        ));
        assert!(matches!(
            refused(serde_json::json!([{ "terminalId": "k1", "locator": locator() }])),
            RefsError::TerminalId(id) if id == "k1"
        ));
        assert!(matches!(
            refused(serde_json::json!([{ "terminalId": TERMINAL, "locator": { "socket": "/s" } }])),
            RefsError::Locator { terminal_id, .. } if terminal_id == TERMINAL
        ));
    }

    #[test]
    fn tells_an_error_with_every_cause_under_it() {
        #[derive(Debug, thiserror::Error)]
        #[error("top")]
        struct Top(#[source] Middle);
        #[derive(Debug, thiserror::Error)]
        #[error("middle")]
        struct Middle(#[source] std::io::Error);
        let error = Top(Middle(std::io::Error::other("bottom")));
        assert_eq!(told(&error), "top: middle: bottom");
    }
}
