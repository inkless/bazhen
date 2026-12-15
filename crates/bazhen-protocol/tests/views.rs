//! The applier, the reader and the labeller held to the fixtures every app's are, in
//! `packages/protocol/fixtures/views/`, which `make schema` writes.

use std::fs;
use std::path::PathBuf;

use bazhen_protocol::views::{BodyError, ViewBody, ViewOp, agent_label, apply, diff};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
struct Case {
    name: String,
    before: ViewBody,
    ops: Vec<ViewOp>,
    after: Option<Value>,
    error: Option<String>,
}

#[derive(Deserialize)]
struct BodyText {
    name: String,
    text: String,
    rule: Option<String>,
}

#[derive(Deserialize)]
struct OpText {
    name: String,
    text: String,
    read: bool,
}

#[derive(Deserialize)]
struct Read {
    bodies: Vec<BodyText>,
    ops: Vec<OpText>,
}

#[derive(Deserialize)]
struct Agent {
    id: String,
    name: String,
    project: String,
    ended: bool,
    label: String,
}

fn read<T: for<'de> Deserialize<'de>>(file: &str) -> Result<T, String> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../packages/protocol/fixtures/views")
        .join(file);
    let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

fn to_value<T: serde::Serialize>(value: &T) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}

/// What the case comes to: the body after it, or the rule it breaks.
fn outcome(case: &Case) -> Value {
    match apply(case.before.clone(), &case.ops) {
        Ok(after) => json!({ "after": to_value(&after) }),
        Err(error) => json!({ "error": error.rule() }),
    }
}

fn wanted(case: &Case) -> Value {
    match (&case.after, &case.error) {
        (Some(after), None) => json!({ "after": after }),
        (None, Some(error)) => json!({ "error": error }),
        _ => json!("a case with neither a body after nor a rule"),
    }
}

#[test]
fn applies_each_fixture_to_the_body_after_it_or_refuses_it_by_its_rule() {
    for file in ["apply.json", "generated.json"] {
        let cases: Vec<Case> = read(file).unwrap();
        assert!(!cases.is_empty(), "{file}");
        for case in &cases {
            assert_eq!(outcome(case), wanted(case), "{file}: {}", case.name);
            if let Some(after) = &case.after {
                let after: ViewBody = serde_json::from_value(after.clone()).unwrap();
                assert_eq!(
                    to_value(&diff(&case.before, &after)),
                    to_value(&case.ops),
                    "{file}: {}",
                    case.name
                );
            }
        }
    }
}

#[test]
fn reads_each_fixture_body_and_op_or_refuses_it_by_its_rule() {
    let fixtures: Read = read("read.json").unwrap();
    let bodies: Vec<(&str, Option<&str>)> = fixtures
        .bodies
        .iter()
        .map(|body| {
            let rule = match serde_json::from_str::<ViewBody>(&body.text) {
                Ok(_) => None,
                Err(_) => Some(body_rule(&body.text)),
            };
            (body.name.as_str(), rule)
        })
        .collect();
    let ops: Vec<(&str, bool)> = fixtures
        .ops
        .iter()
        .map(|op| {
            (
                op.name.as_str(),
                serde_json::from_str::<ViewOp>(&op.text).is_ok(),
            )
        })
        .collect();
    assert_eq!(
        (bodies, ops),
        (
            fixtures
                .bodies
                .iter()
                .map(|body| (body.name.as_str(), body.rule.as_deref()))
                .collect(),
            fixtures
                .ops
                .iter()
                .map(|op| (op.name.as_str(), op.read))
                .collect(),
        )
    );
}

/// The rule a body's text breaks, as [`ViewBody::new`] names it: its parts read as a reader reads
/// them first, and malformed when they don't read.
fn body_rule(text: &str) -> &'static str {
    let parts: Option<(Value, Value)> = serde_json::from_str::<Value>(text)
        .ok()
        .and_then(|value| Some((value.get("fields")?.clone(), value.get("lists")?.clone())));
    let made = parts.and_then(|(fields, lists)| {
        Some(ViewBody::new(
            serde_json::from_value(fields).ok()?,
            serde_json::from_value(lists).ok()?,
        ))
    });
    match made {
        Some(Err(error)) => error.rule(),
        _ => BodyError::Malformed.rule(),
    }
}

#[test]
fn labels_each_fixture_agent_as_the_web_does() {
    let agents: Vec<Agent> = read("agent_labels.json").unwrap();
    assert!(!agents.is_empty());
    for l in &agents {
        assert_eq!(
            agent_label(&l.id, &l.name, &l.project, l.ended),
            l.label,
            "{} {:?} ended={}",
            l.project,
            l.name,
            l.ended
        );
    }
}
