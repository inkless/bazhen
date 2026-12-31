//! Prints the protocol's JSON Schema: every API message and holder body, with each type they
//! name, under `$defs`, each event type's entity and payloads under `x-bazhen-events`, the API's
//! messages' names under `x-bazhen-messages`, and what no schema says under `x-bazhen-semantics`.
//! `cargo xtask schema` publishes the protocol from it.
//!
//! `emit_schema verdicts <cases>` instead prints the edge's verdict on each case the file lists,
//! as `{ "schema", "body" }`, in order: `{ "taken": <value> }`, `{ "refused": <rule> }`, or null
//! for a message the edge doesn't read.

use std::io::Write;
use std::process::ExitCode;

use bazhen_holder_proto::body::{ErrorCode, Theme};
use bazhen_protocol::agents::HarnessId;
use serde_json::{Map, Value, json};

fn schema() -> Result<Value, String> {
    let mut generator = bazhen_protocol::schema::generator();
    let messages = bazhen_protocol::schema::add_messages(&mut generator)?;
    bazhen_holder_proto::schema::add_bodies(&mut generator);
    let events = bazhen_protocol::events::typed::registry(&mut generator);
    Ok(json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$defs": generator.take_definitions(true),
        "x-bazhen-events": events,
        "x-bazhen-messages": messages,
        "x-bazhen-semantics": {
            "revision": bazhen_protocol::semantics::REVISION,
            "reason": bazhen_protocol::semantics::REASON,
            "constants": {
                "HISTORY_LINES": bazhen_protocol::stream::HISTORY_LINES,
                "PAGE_MAX_BYTES": bazhen_protocol::plugins::PAGE_MAX_BYTES,
                "STREAM_FRAME_MAX_BYTES": bazhen_protocol::stream::STREAM_FRAME_MAX_BYTES,
                "EVENT_FRAME_MAX_BYTES": bazhen_protocol::events::EVENT_FRAME_MAX_BYTES,
                "VISIBILITY_HEARTBEAT_MS": bazhen_protocol::events::VISIBILITY_HEARTBEAT_MS,
                "VIEW_SUBS_PER_SOCKET": bazhen_protocol::views::VIEW_SUBS_PER_SOCKET,
                "MAX_ROWS": bazhen_holder_proto::body::MAX_ROWS,
                "HOLDER_MAX_HISTORY_LINES": bazhen_holder_proto::body::MAX_HISTORY_LINES,
                "AGENT_NAME_MAX": bazhen_protocol::names::AGENT_NAME_MAX,
                "MESSAGE_WAIT_MAX_MESSAGES": bazhen_protocol::mail::MESSAGE_WAIT_MAX_MESSAGES,
                "MESSAGE_WAIT_MAX_MS": bazhen_protocol::mail::MESSAGE_WAIT_MAX_MS,
                "HOOK_PROTOCOL_VERSION": bazhen_protocol::mail::HOOK_PROTOCOL_VERSION,
                "HOOK_REPLY_TYPE": bazhen_protocol::mail::HOOK_REPLY_TYPE,
                "HOLDER_PROTOCOL_VERSION": bazhen_holder_proto::PROTOCOL_VERSION,
                "HOLDER_MAX_REQUEST_BYTES": bazhen_holder_proto::MAX_REQUEST_BYTES,
                "HOLDER_MAX_REPLY_BYTES": bazhen_holder_proto::MAX_REPLY_BYTES,
                "HOLDER_ERROR_CODES": ErrorCode::ALL.map(ErrorCode::as_str),
                "BUILTIN_PRESETS": bazhen_protocol::presets::BUILTIN_PRESETS,
                "HARNESS_IDS": HarnessId::ALL.map(HarnessId::as_str),
                "REMOTE_VERSION": bazhen_protocol::remote::REMOTE_VERSION,
                "TERMINAL_COLOURS": terminal_colours(),
            },
        },
    }))
}

/// Each theme's text and background, as `#rrggbb`: what a program in a terminal of that theme is
/// told it is drawn in, and so what a client draws it in.
fn terminal_colours() -> Value {
    let hex = |[r, g, b]: [u8; 3]| format!("#{r:02x}{g:02x}{b:02x}");
    let themes = Theme::ALL.iter().map(|theme| {
        let colours = theme.colours();
        let drawn = json!({ "text": hex(colours.text), "background": hex(colours.background) });
        (theme.as_str().to_owned(), drawn)
    });
    Value::Object(themes.collect::<Map<String, Value>>())
}

fn verdicts(cases: &str) -> Result<Value, String> {
    let text = std::fs::read_to_string(cases).map_err(|err| format!("{cases}: {err}"))?;
    let cases: Vec<Value> = serde_json::from_str(&text).map_err(|err| format!("{cases}: {err}"))?;
    let judged = cases.iter().map(|case| {
        let name = case.get("schema").and_then(Value::as_str);
        let body = case.get("body").and_then(Value::as_str).unwrap_or_default();
        let verdict = name.and_then(|name| bazhen_protocol::schema::verdict(name, body.as_bytes()));
        verdict.map_or(Value::Null, |verdict| match verdict {
            Ok(taken) => json!({ "taken": taken }),
            Err(rule) => json!({ "refused": rule }),
        })
    });
    Ok(Value::Array(judged.collect()))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let printed = match args.as_slice() {
        [] => schema(),
        [mode, cases] if mode == "verdicts" => verdicts(cases),
        _ => Err("usage: emit_schema [verdicts <cases>]".to_owned()),
    }
    .and_then(|value| serde_json::to_string_pretty(&value).map_err(|err| err.to_string()));
    let written = printed.and_then(|text| {
        std::io::stdout()
            .lock()
            .write_all((text + "\n").as_bytes())
            .map_err(|err| err.to_string())
    });
    match written {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = writeln!(std::io::stderr(), "emit_schema: {error}");
            ExitCode::FAILURE
        }
    }
}
