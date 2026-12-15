//! Prints what a view's applier makes of a `changes` frame, as `{ "<file>": "<text>" }`, for
//! `cargo xtask schema` to write into `packages/protocol/fixtures/views/`, so the daemon and every
//! app apply ops alike:
//!
//! - `apply.json`: named cases, each a body before, the ops `diff` makes to the body after, and
//!   that body; or a body and ops the applier refuses, with the rule they break;
//! - `generated.json`: pairs of bodies drawn from a fixed seed, with the ops between them, drawn
//!   here rather than by proptest so the file changes only when this does;
//! - `read.json`: bodies and ops as the text of a frame, each read or refused, with the rule a
//!   refused body breaks; text, so an app reads them as it reads a frame, `JSON.parse` and all;
//! - `agent_labels.json`: what a screen calls an agent.

use std::collections::BTreeMap;
use std::io::Write;
use std::process::ExitCode;

use bazhen_protocol::views::{
    ApplyError, BodyError, JsonObject, ViewBody, ViewOp, agent_label, apply, diff,
};
use serde::Serialize;
use serde_json::{Value, json};

/// How many pairs `generated.json` holds.
const GENERATED: usize = 32;

#[derive(Serialize)]
struct Case {
    name: String,
    before: ViewBody,
    ops: Vec<ViewOp>,
    #[serde(skip_serializing_if = "Option::is_none")]
    after: Option<ViewBody>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<&'static str>,
}

/// A body's text, and the rule it breaks; none for one an app reads.
#[derive(Serialize)]
struct BodyText {
    name: &'static str,
    text: String,
    rule: Option<&'static str>,
}

/// An op's text, and whether an app reads it.
#[derive(Serialize)]
struct OpText {
    name: &'static str,
    text: String,
    read: bool,
}

#[derive(Serialize)]
struct Read {
    bodies: Vec<BodyText>,
    ops: Vec<OpText>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Agent {
    id: &'static str,
    name: &'static str,
    project: &'static str,
    ended: bool,
    label: String,
}

fn body(value: Value) -> Result<ViewBody, String> {
    serde_json::from_value(value).map_err(|e| e.to_string())
}

fn row(id: &str, summary: &str) -> Value {
    json!({ "id": id, "summary": summary })
}

/// A case whose ops are the diff of `before` and `after`, held to turn the one into the other.
fn changed(name: &str, before: Value, after: Value) -> Result<Case, String> {
    pair(name.to_owned(), body(before)?, body(after)?)
}

fn pair(name: String, before: ViewBody, after: ViewBody) -> Result<Case, String> {
    let ops = diff(&before, &after);
    if apply(before.clone(), &ops).as_ref() != Ok(&after) {
        return Err(format!("{name}: the diff doesn't apply to the body after"));
    }
    Ok(Case {
        name,
        before,
        ops,
        after: Some(after),
        error: None,
    })
}

/// A case the applier refuses, held to break the rule `error` names.
fn refused(name: &str, before: Value, ops: Value, error: ApplyError) -> Result<Case, String> {
    let before = body(before)?;
    let ops: Vec<ViewOp> = serde_json::from_value(ops).map_err(|e| e.to_string())?;
    if apply(before.clone(), &ops) != Err(error) {
        return Err(format!(
            "{name}: the applier doesn't refuse it with {error:?}"
        ));
    }
    Ok(Case {
        name: name.to_owned(),
        before,
        ops,
        after: None,
        error: Some(error.rule()),
    })
}

fn view(count: u32, open: &[&Value], closed: &[&Value]) -> Value {
    json!({ "fields": { "closedCount": count }, "lists": { "open": open, "closed": closed } })
}

/// The named cases the applier takes, each a body and the one the diff turns it into.
fn taken() -> Result<Vec<Case>, String> {
    let (a, b, c) = (
        row("a", "Allow Bash"),
        row("b", "Reply"),
        row("c", "Resend"),
    );
    let b_edited = row("b", "Reply, edited");
    let held = view(0, &[&a, &b], &[]);
    let (nfc, nfd, astral) = (
        row("\u{e9}", "NFC"),
        row("e\u{301}", "NFD"),
        row("\u{1d49c}\u{1f600}", "astral"),
    );
    Ok(vec![
        changed("nothing changes", held.clone(), held.clone())?,
        changed("a field changes", held.clone(), view(1, &[&a, &b], &[]))?,
        changed(
            "a field goes",
            held.clone(),
            json!({ "fields": {}, "lists": { "open": [&a, &b], "closed": [] } }),
        )?,
        changed(
            "a field comes",
            json!({ "fields": {}, "lists": { "open": [&a] } }),
            json!({ "fields": { "closedCount": 3 }, "lists": { "open": [&a] } }),
        )?,
        changed(
            "a list goes, rows and all",
            held.clone(),
            json!({ "fields": { "closedCount": 0 }, "lists": { "closed": [] } }),
        )?,
        changed(
            "a list comes empty",
            json!({ "fields": {}, "lists": { "open": [&a] } }),
            json!({ "fields": {}, "lists": { "open": [&a], "closed": [] } }),
        )?,
        changed(
            "a list comes with rows",
            json!({ "fields": {}, "lists": {} }),
            json!({ "fields": {}, "lists": { "open": [&b, &a] } }),
        )?,
        changed(
            "a new row at the end needs no order",
            held.clone(),
            view(0, &[&a, &b, &c], &[]),
        )?,
        changed(
            "a new row at the head is put then ordered",
            held.clone(),
            view(0, &[&c, &a, &b], &[]),
        )?,
        changed(
            "a row changes in place",
            held.clone(),
            view(0, &[&a, &b_edited], &[]),
        )?,
        changed(
            "a row closes, leaving open for the head of closed",
            view(1, &[&a, &b], &[&c]),
            view(2, &[&b], &[&a, &c]),
        )?,
        changed("a list is reordered", held.clone(), view(0, &[&b, &a], &[]))?,
        changed("every row goes", held.clone(), view(0, &[], &[]))?,
        changed(
            "ids in NFC and NFD are two rows, and an astral one is a row too",
            view(0, &[&nfc, &a], &[]),
            view(0, &[&astral, &nfd, &nfc], &[]),
        )?,
        changed(
            "a number past 2^53, which a JavaScript app reads rounded",
            held,
            json!({
                "fields": { "closedCount": 9_007_199_254_740_993_u64 },
                "lists": { "open": [&a, &b], "closed": [] },
            }),
        )?,
    ])
}

/// The named cases the applier refuses, each by its rule.
fn refusals() -> Result<Vec<Case>, String> {
    let held = view(0, &[&row("a", "Allow Bash"), &row("b", "Reply")], &[]);
    Ok(vec![
        refused(
            "an unset of a field the body doesn't hold",
            held.clone(),
            json!([{ "op": "unset", "field": "gone" }]),
            ApplyError::UnsetOfUnheld,
        )?,
        refused(
            "a list the body holds already",
            held.clone(),
            json!([{ "op": "list", "list": "open" }]),
            ApplyError::ListHeld,
        )?,
        refused(
            "an unlist of a list the body doesn't hold",
            held.clone(),
            json!([{ "op": "unlist", "list": "gone" }]),
            ApplyError::ListNotHeld,
        )?,
        refused(
            "a drop from a list the body doesn't hold",
            held.clone(),
            json!([{ "op": "drop", "list": "gone", "id": "a" }]),
            ApplyError::ListNotHeld,
        )?,
        refused(
            "a put into a list the body doesn't hold",
            held.clone(),
            json!([{ "op": "put", "list": "gone", "row": { "id": "a" } }]),
            ApplyError::ListNotHeld,
        )?,
        refused(
            "an order of a list the body doesn't hold",
            held.clone(),
            json!([{ "op": "order", "list": "gone", "ids": [] }]),
            ApplyError::ListNotHeld,
        )?,
        refused(
            "a drop of a row the list doesn't hold",
            held.clone(),
            json!([{ "op": "drop", "list": "open", "id": "c" }]),
            ApplyError::DropOfUnheld,
        )?,
        refused(
            "a put of a row with no id",
            held.clone(),
            json!([{ "op": "put", "list": "open", "row": { "summary": "x" } }]),
            ApplyError::PutWithoutId,
        )?,
        refused(
            "a put of a row whose id isn't a string",
            held.clone(),
            json!([{ "op": "put", "list": "open", "row": { "id": 7 } }]),
            ApplyError::PutWithoutId,
        )?,
        refused(
            "an order that leaves out a held row",
            held.clone(),
            json!([{ "op": "order", "list": "open", "ids": ["a"] }]),
            ApplyError::OrderNotHeld,
        )?,
        refused(
            "an order that names a row twice",
            held.clone(),
            json!([{ "op": "order", "list": "open", "ids": ["a", "a"] }]),
            ApplyError::OrderNotHeld,
        )?,
        refused(
            "an order that names a row the list doesn't hold",
            held.clone(),
            json!([{ "op": "order", "list": "open", "ids": ["a", "c"] }]),
            ApplyError::OrderNotHeld,
        )?,
        refused(
            "an order before the put of the row it names",
            held.clone(),
            json!([
                { "op": "order", "list": "open", "ids": ["c", "a", "b"] },
                { "op": "put", "list": "open", "row": { "id": "c" } },
            ]),
            ApplyError::OrderNotHeld,
        )?,
        refused(
            "a refusal after ops the body took",
            held,
            json!([
                { "op": "set", "field": "closedCount", "value": 4 },
                { "op": "put", "list": "open", "row": { "id": "c" } },
                { "op": "drop", "list": "open", "id": "d" },
            ]),
            ApplyError::DropOfUnheld,
        )?,
    ])
}

/// The named cases, those taken then those refused.
fn cases() -> Result<Vec<Case>, String> {
    let mut cases = taken()?;
    cases.extend(refusals()?);
    Ok(cases)
}

/// A body's text, held to be read as `rule` says.
fn body_text(name: &'static str, text: &str, rule: Option<BodyError>) -> Result<BodyText, String> {
    let read = serde_json::from_str::<Value>(text)
        .map_err(|_| BodyError::Malformed)
        .and_then(|value| body_of(&value));
    if read.err() != rule {
        return Err(format!("{name}: isn't read as {rule:?}"));
    }
    Ok(BodyText {
        name,
        text: text.to_owned(),
        rule: rule.map(BodyError::rule),
    })
}

/// The body `value` holds, or the rule it breaks: a value not of a body's shape is malformed.
fn body_of(value: &Value) -> Result<ViewBody, BodyError> {
    let Value::Object(parts) = value else {
        return Err(BodyError::Malformed);
    };
    let fields = parts.get("fields").cloned().map(serde_json::from_value);
    let lists = parts.get("lists").cloned().map(serde_json::from_value);
    match (fields, lists) {
        (Some(Ok(fields)), Some(Ok(lists))) if parts.len() == 2 => ViewBody::new(fields, lists),
        _ => Err(BodyError::Malformed),
    }
}

fn op_text(name: &'static str, text: &str, read: bool) -> Result<OpText, String> {
    if serde_json::from_str::<ViewOp>(text).is_ok() != read {
        return Err(format!("{name}: isn't read as {read}"));
    }
    Ok(OpText {
        name,
        text: text.to_owned(),
        read,
    })
}

fn read() -> Result<Read, String> {
    Ok(Read {
        bodies: vec![
            body_text(
                "a body",
                r#"{"fields":{"n":1},"lists":{"open":[{"id":"a"}],"closed":[{"id":"a"}]}}"#,
                None,
            )?,
            body_text(
                "a row with no id",
                r#"{"fields":{},"lists":{"open":[{"summary":"x"}]}}"#,
                Some(BodyError::RowWithoutId),
            )?,
            body_text(
                "a row whose id isn't a string",
                r#"{"fields":{},"lists":{"open":[{"id":7}]}}"#,
                Some(BodyError::RowWithoutId),
            )?,
            body_text(
                "two rows of a list with one id",
                r#"{"fields":{},"lists":{"open":[{"id":"a"},{"id":"a","v":1}]}}"#,
                Some(BodyError::DuplicateId),
            )?,
            body_text(
                "a field named __proto__",
                r#"{"fields":{"__proto__":{"polluted":true}},"lists":{}}"#,
                Some(BodyError::Malformed),
            )?,
            body_text(
                "a list named __proto__",
                r#"{"fields":{},"lists":{"__proto__":[]}}"#,
                Some(BodyError::Malformed),
            )?,
            body_text(
                "a row with a key __proto__",
                r#"{"fields":{},"lists":{"open":[{"id":"a","__proto__":{}}]}}"#,
                Some(BodyError::Malformed),
            )?,
            body_text(
                "a row with no id, then one with a key __proto__: the first fault, row by row",
                r#"{"fields":{},"lists":{"open":[{"v":1},{"id":"a","__proto__":{}}]}}"#,
                Some(BodyError::RowWithoutId),
            )?,
            body_text(
                "lists named \u{fffd} and \u{1f600}: read in code point order, not UTF-16's",
                "{\"fields\":{},\"lists\":{\"\u{1f600}\":[{\"v\":1}],\"\u{fffd}\":[{\"id\":\"a\"},{\"id\":\"a\"}]}}",
                Some(BodyError::DuplicateId),
            )?,
        ],
        ops: vec![
            op_text("a set", r#"{"op":"set","field":"n","value":1}"#, true)?,
            op_text(
                "a set of a field named __proto__",
                r#"{"op":"set","field":"__proto__","value":{"polluted":true}}"#,
                false,
            )?,
            op_text(
                "an unset of a field named __proto__",
                r#"{"op":"unset","field":"__proto__"}"#,
                false,
            )?,
            op_text(
                "a list named __proto__",
                r#"{"op":"list","list":"__proto__"}"#,
                false,
            )?,
            op_text(
                "a put into a list named __proto__",
                r#"{"op":"put","list":"__proto__","row":{"id":"a"}}"#,
                false,
            )?,
            op_text(
                "a put of a row with a key __proto__",
                r#"{"op":"put","list":"open","row":{"id":"a","__proto__":{}}}"#,
                false,
            )?,
        ],
    })
}

/// splitmix64 from a fixed seed: the same draws on every machine and every build.
struct Draw(u64);

impl Draw {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A number below `n`, which is small.
    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % u64::try_from(n).unwrap_or(1)).unwrap_or(0)
    }

    fn value(&mut self) -> Value {
        match self.below(6) {
            0 => Value::Null,
            1 => Value::Bool(self.below(2) == 0),
            2 | 3 => Value::from(self.below(4)),
            _ => Value::from(match self.below(3) {
                0 => "",
                1 => "x",
                _ => "yz",
            }),
        }
    }

    /// Some of the ids, in an order of their own, each row with a value.
    fn list(&mut self) -> Vec<JsonObject> {
        let mut ids: Vec<&str> = IDS.iter().copied().filter(|_| self.below(2) == 0).collect();
        for at in (1..ids.len()).rev() {
            ids.swap(at, self.below(at + 1));
        }
        ids.into_iter()
            .map(|id| {
                let mut row = JsonObject::from_iter([("id".to_owned(), id.into())]);
                if self.below(4) != 0 {
                    row.insert("v".to_owned(), self.value());
                }
                row
            })
            .collect()
    }

    /// Some of the fields and some of the lists, each list maybe empty.
    fn body(&mut self) -> Result<ViewBody, String> {
        let mut fields = JsonObject::new();
        for field in FIELDS {
            if self.below(4) != 0 {
                fields.insert(field.to_owned(), self.value());
            }
        }
        let mut lists = BTreeMap::new();
        for list in LISTS {
            if self.below(4) != 0 {
                lists.insert(list.to_owned(), self.list());
            }
        }
        ViewBody::new(fields, lists).map_err(|e| e.to_string())
    }
}

const FIELDS: [&str; 3] = ["count", "title", "flag"];
const LISTS: [&str; 3] = ["open", "closed", "later"];
const IDS: [&str; 8] = ["a", "b", "c", "d", "e", "f", "g", "h"];

/// Pairs of bodies of one view. Their rows come from a few ids and values, so most pairs share
/// rows, some of them changed, kept or moved, and fields and lists come and go.
fn generated() -> Result<Vec<Case>, String> {
    let mut draw = Draw(0x5eed);
    (0..GENERATED)
        .map(|n| {
            let (before, after) = (draw.body()?, draw.body()?);
            pair(format!("pair {n}"), before, after)
        })
        .collect()
}

fn labels() -> Vec<Agent> {
    let id = "agent_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d";
    [
        (id, "dev", "bazhen", false),
        (id, "dev", "bazhen", true),
        (id, "", "bazhen", false),
        (id, "", "bazhen", true),
        ("agent_\u{e9}\u{e9}\u{1f600}ab", "dev", "bazhen", true),
        ("ab", "", "bazhen", false),
    ]
    .into_iter()
    .map(|(id, name, project, ended)| Agent {
        id,
        name,
        project,
        ended,
        label: agent_label(id, name, project, ended),
    })
    .collect()
}

fn json<T: Serialize>(value: &T) -> Result<String, String> {
    serde_json::to_string_pretty(value)
        .map(|text| text + "\n")
        .map_err(|e| e.to_string())
}

fn main() -> ExitCode {
    let written = cases()
        .and_then(|cases| {
            Ok(BTreeMap::from([
                ("agent_labels.json", json(&labels())?),
                ("apply.json", json(&cases)?),
                ("generated.json", json(&generated()?)?),
                ("read.json", json(&read()?)?),
            ]))
        })
        .and_then(|files| serde_json::to_string(&files).map_err(|e| e.to_string()))
        .and_then(|text| {
            std::io::stdout()
                .lock()
                .write_all((text + "\n").as_bytes())
                .map_err(|e| e.to_string())
        });
    match written {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = writeln!(std::io::stderr(), "emit_view_fixtures: {error}");
            ExitCode::FAILURE
        }
    }
}
