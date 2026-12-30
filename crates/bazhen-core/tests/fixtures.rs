//! The crate against what the TypeScript daemon's packages/core decided, frozen in
//! packages/protocol/fixtures/core/ when the Rust daemon took over: every machine's every state and
//! event, every command offered and every mail label, each with the same answer in the same words.
//! A fixture file no test reads fails; the preset fixtures, listed here too, are read by
//! bazhen-work-config's tests, which hold the preset parser. The frozen fixtures are never edited:
//! test a change of behaviour in Rust.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use bazhen_core::agent::{self, AgentEvent};
use bazhen_core::mail::{self, MailboxEvent, leading_mail_id, mail_label, quote_labels};
use bazhen_core::{attention, machine::InvalidTransition, task};
use bazhen_protocol::agents::AgentState;
use bazhen_protocol::mail::{AttentionCloseReason, AttentionState, MailboxState};
use bazhen_protocol::shells::TerminalState;
use bazhen_protocol::tasks::{TaskOutcome, TaskState};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

type Result<T> = std::result::Result<T, String>;

fn dir(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../packages/protocol/fixtures")
        .join(name)
}

fn read(name: &str, file: &str) -> Result<Value> {
    let text = fs::read_to_string(dir(name).join(file)).map_err(|e| format!("{file}: {e}"))?;
    serde_json::from_str(&text).map_err(|e| format!("{file}: {e}"))
}

fn decode<T: DeserializeOwned>(value: &Value) -> Result<T> {
    serde_json::from_value(value.clone()).map_err(|e| format!("{value}: {e}"))
}

fn rows<'a>(value: &'a Value, key: &str) -> Result<&'a Vec<Value>> {
    value[key]
        .as_array()
        .ok_or_else(|| format!("no {key} array"))
}

fn str_of<'a>(value: &'a Value, key: &str) -> Result<&'a str> {
    value[key]
        .as_str()
        .ok_or_else(|| format!("{value}: no {key}"))
}

/// Where a machine's table says each event leads, or the words refusing it.
fn expected(event: &Value) -> Result<std::result::Result<String, String>> {
    match (event["to"].as_str(), event["refused"].as_str()) {
        (Some(to), None) => Ok(Ok(to.to_owned())),
        (None, Some(refused)) => Ok(Err(refused.to_owned())),
        _ => Err(format!("{event}: neither to nor refused")),
    }
}

fn answer<S: serde::Serialize>(
    got: std::result::Result<S, InvalidTransition>,
) -> Result<std::result::Result<String, String>> {
    Ok(match got {
        Ok(state) => Ok(str_of(&json!({ "s": state }), "s")?.to_owned()),
        Err(refused) => Err(refused.to_string()),
    })
}

/// The one of `all` named `name`.
fn by_name<T: Copy>(all: &[T], as_str: fn(T) -> &'static str, name: &str) -> Result<T> {
    all.iter()
        .copied()
        .find(|t| as_str(*t) == name)
        .ok_or_else(|| format!("no event {name}"))
}

/// Where this crate takes an event packages/core refused: the state, the event and where it leads.
/// Codex drops a message with the turn that took it, which is then queued again.
const TAKES_MORE: [(&str, &str, &str); 1] = [("queued_in_codex", "requeue", "queued")];

/// Checks a machine's rows: the events each lists are `events`, and each state leads where the
/// TypeScript daemon's did but for [`TAKES_MORE`], and is final where it was.
fn check_machine<S: DeserializeOwned + Copy>(
    rows: &[Value],
    events: &[&str],
    next: impl Fn(S, &str) -> Result<std::result::Result<String, String>>,
    is_final: impl Fn(S) -> bool,
) -> Result<()> {
    let mut events = events.to_vec();
    events.sort_unstable();
    for row in rows {
        let from: S = decode(&row["from"])?;
        let mut listed: Vec<&str> = rows_of(row)?
            .iter()
            .map(|e| str_of(e, "event"))
            .collect::<Result<_>>()?;
        listed.sort_unstable();
        assert_eq!(listed, events, "the events of {}", row["from"]);
        assert_eq!(
            Some(is_final(from)),
            row["final"].as_bool(),
            "{} final",
            row["from"]
        );
        for event in rows_of(row)? {
            let name = str_of(event, "event")?;
            let mut answers = expected(event)?;
            let more = TAKES_MORE
                .iter()
                .find(|(state, takes, _)| row["from"] == *state && name == *takes);
            if let Some((_, _, to)) = more {
                assert!(answers.is_err(), "packages/core takes it too: {event}");
                answers = Ok((*to).to_owned());
            }
            assert_eq!(
                next(from, name)?,
                answers,
                "{} on {}",
                row["from"],
                event["event"]
            );
        }
    }
    Ok(())
}

fn rows_of(row: &Value) -> Result<&Vec<Value>> {
    rows(row, "events")
}

#[test]
fn moves_each_machine_as_packages_core_does_and_refuses_in_its_words() -> Result<()> {
    let machines = read("core", "machines.json")?;
    let agent_events: Vec<&str> = AgentEvent::ALL.iter().map(|e| e.as_str()).collect();
    check_machine::<AgentState>(
        rows(&machines, "agent")?,
        &agent_events,
        |from, name| {
            let event = by_name(&AgentEvent::ALL, AgentEvent::as_str, name)?;
            answer(agent::next(from, event))
        },
        agent::is_final,
    )?;
    let mail_events: Vec<&str> = MailboxEvent::ALL.iter().map(|e| e.as_str()).collect();
    check_machine::<MailboxState>(
        rows(&machines, "mailbox")?,
        &mail_events,
        |from, name| {
            let event = by_name(&MailboxEvent::ALL, MailboxEvent::as_str, name)?;
            answer(mail::next(from, event))
        },
        mail::is_final,
    )?;
    let reasons: Vec<&str> = AttentionCloseReason::ALL
        .iter()
        .map(|r| r.as_str())
        .collect();
    check_machine::<AttentionState>(
        rows(&machines, "attention")?,
        &reasons,
        |from, name| {
            let reason = by_name(
                &AttentionCloseReason::ALL,
                AttentionCloseReason::as_str,
                name,
            )?;
            answer(attention::next(from, reason))
        },
        |from| !attention::accepts(from),
    )?;
    let outcomes: Vec<&str> = TaskOutcome::ALL.iter().map(|o| o.as_str()).collect();
    check_machine::<TaskState>(
        rows(&machines, "task")?,
        &outcomes,
        |from, name| {
            let outcome = by_name(&TaskOutcome::ALL, TaskOutcome::as_str, name)?;
            answer(task::next(from, outcome))
        },
        task::is_final,
    )
}

/// A row where this crate leads the frozen fixture: what each answers there, and why they differ.
struct KnownDifference {
    table: &'static str,
    state: &'static str,
    terminal_state: Option<&'static str>,
    rust: &'static [&'static str],
    ts: &'static [&'static str],
    why: &'static str,
}

const KNOWN_CORE_DIFFERENCES: &[KnownDifference] = &[
    KnownDifference {
        table: "commands",
        state: "starting",
        terminal_state: Some("creating"),
        rust: &["close"],
        ts: &[],
        why: "a start whose create had no answer is closed: through the holder found for it, or once none could have started",
    },
    KnownDifference {
        table: "commands",
        state: "starting",
        terminal_state: Some("exited"),
        rust: &["close"],
        ts: &[],
        why: "a respawn whose answer was lost is closed through the holder it was asked of",
    },
    KnownDifference {
        table: "commands",
        state: "running",
        terminal_state: Some("running"),
        rust: &["close", "restart", "signal"],
        ts: &["close", "signal"],
        why: "a running agent's program is stopped and started again on its conversation",
    },
];

#[test]
fn offers_the_commands_packages_core_offers_in_every_state_but_those_it_leads_in() -> Result<()> {
    let rows = read("core", "commands.json")?;
    let rows = rows.as_array().ok_or("commands.json isn't a list")?;
    assert_ne!(rows.len(), 0);
    let mut differing = BTreeSet::new();
    for row in rows {
        let state: AgentState = decode(&row["state"])?;
        let terminal: Option<TerminalState> = decode(&row["terminalState"])?;
        let generation: Option<u64> = decode(&row["generation"])?;
        let resumes = row["resumes"].as_bool().ok_or("no resumes")?;
        let known = KNOWN_CORE_DIFFERENCES.iter().position(|known| {
            known.table == "commands"
                && row["state"] == known.state
                && row["terminalState"] == json!(known.terminal_state)
        });
        let rust_commands = json!(agent::agent_commands(state, terminal));
        let rust_offered = json!(agent::offered_commands(state, terminal, generation, || {
            resumes
        }));
        let Some(at) = known else {
            assert_eq!(rust_commands, row["commands"], "{row}");
            assert_eq!(rust_offered, row["offered"], "{row}");
            continue;
        };
        differing.insert(at);
        let known = &KNOWN_CORE_DIFFERENCES[at];
        // Every command names a generation: an agent without one is offered none. One whose
        // session doesn't resume isn't offered a restart.
        let offered = |commands: &[&str]| {
            let takes = |c: &&&str| generation.is_some() && (resumes || **c != "restart");
            json!(commands.iter().filter(takes).collect::<Vec<_>>())
        };
        assert_eq!(
            (&row["commands"], &row["offered"]),
            (&json!(known.ts), &offered(known.ts)),
            "the TypeScript daemon's {row}"
        );
        assert_eq!(
            (rust_commands, rust_offered),
            (json!(known.rust), offered(known.rust)),
            "{row}"
        );
    }
    for (at, known) in KNOWN_CORE_DIFFERENCES.iter().enumerate() {
        assert!(
            known.rust != known.ts,
            "{} {} {:?} differs in nothing: {}",
            known.table,
            known.state,
            known.terminal_state,
            known.why
        );
        assert!(
            differing.contains(&at),
            "{} {} {:?} names no row",
            known.table,
            known.state,
            known.terminal_state
        );
    }
    Ok(())
}

#[test]
fn labels_quotes_and_reads_mail_as_packages_core_does() -> Result<()> {
    let fixture = read("core", "mail.json")?;
    for case in rows(&fixture, "labels")? {
        assert_eq!(mail_label(str_of(case, "id")?), str_of(case, "label")?);
    }
    for case in rows(&fixture, "quoted")? {
        assert_eq!(quote_labels(str_of(case, "body")?), str_of(case, "quoted")?);
    }
    for case in rows(&fixture, "leading")? {
        assert_eq!(
            leading_mail_id(str_of(case, "text")?),
            case["id"].as_str(),
            "{case}"
        );
    }
    Ok(())
}

#[test]
fn reads_every_fixture_file_it_is_given() -> Result<()> {
    for (name, read) in [
        (
            "core",
            ["commands.json", "machines.json", "mail.json", "roles.json"].as_slice(),
        ),
        ("presets", ["builtins.json", "cases.json"].as_slice()),
    ] {
        let files: BTreeSet<String> = fs::read_dir(dir(name))
            .map_err(|e| e.to_string())?
            .map(|entry| entry.map(|e| e.file_name().to_string_lossy().into_owned()))
            .collect::<std::io::Result<_>>()
            .map_err(|e| e.to_string())?;
        let read: BTreeSet<String> = read.iter().map(|&f| f.to_owned()).collect();
        assert_eq!(files, read, "fixtures/{name}/");
    }
    Ok(())
}
