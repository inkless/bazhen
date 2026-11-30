//! What the API fixtures' examples leave out of the protocol's schema: each message it lists must
//! have examples, and of each message's published schema each property must be present in one of
//! them, each optional one absent from one, each nullable one null in one, and every value of each
//! enum and every branch of each tagged union held by one, so a reader of the fixtures is tried on
//! all of them.
//!
//! A place in a message is named as its path: `agents[].exit.(type=signalled)` is an agent's
//! `exit` when it is the branch whose `type` is `signalled`, and `env{}` is any value of the
//! record `env`.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

/// Where the examples are written by hand, one file a message.
const INPUTS: &str = "crates/bazhen-protocol/examples/api_inputs";

/// What the protocol's schema publishes: each file of `packages/protocol/schema/` by name, and the
/// names of the API's messages, as `emit_schema` lists them under `x-bazhen-messages`.
pub(super) struct Published<'a> {
    pub(super) schemas: &'a BTreeMap<String, String>,
    pub(super) messages: &'a [String],
}

/// The names of the API's messages the schema `document` lists.
pub(super) fn messages(document: &Value) -> Result<Vec<String>, String> {
    let listed = document.get("x-bazhen-messages").and_then(Value::as_array);
    listed
        .ok_or("the schema lists no messages under `x-bazhen-messages`")?
        .iter()
        .map(|name| name.as_str().map(str::to_owned))
        .collect::<Option<_>>()
        .ok_or_else(|| "`x-bazhen-messages` holds a name that isn't a string".to_owned())
}

/// What `fixtures`, the API fixtures by their file's name, leave out of what `published` publishes,
/// as problems: a message with no fixture, a fixture with no published schema or no example, and
/// each place no example holds.
pub(super) fn missed(fixtures: &BTreeMap<&str, &str>, published: &Published<'_>) -> Vec<String> {
    let schemas = published.schemas;
    let mut problems: Vec<String> = published
        .messages
        .iter()
        .filter(|message| !fixtures.contains_key(format!("{message}.json").as_str()))
        .map(|message| {
            format!("{message} is a message of the protocol with no examples: add {INPUTS}/{message}.json")
        })
        .collect();
    for (&file, &text) in fixtures.iter().filter(|(file, _)| **file != "checks.json") {
        let Some(schema) = schemas.get(file) else {
            problems.push(format!(
                "{file}: no message of the protocol's schema is named so"
            ));
            continue;
        };
        let read = serde_json::from_str::<Value>(schema).map_err(|e| e.to_string());
        let wires = examples(text);
        let (schema, wires) = match (read, wires) {
            (Ok(schema), Ok(wires)) if !wires.is_empty() => (schema, wires),
            (Err(error), _) | (_, Err(error)) => {
                problems.push(format!("{file}: {error}"));
                continue;
            }
            _ => {
                problems.push(format!(
                    "{file} holds no example: add one to {INPUTS}/{file}"
                ));
                continue;
            }
        };
        problems.extend(
            uncovered(&schema, &wires).into_iter().map(|place| {
                format!("{file}: no example holds {place}: add one to {INPUTS}/{file}")
            }),
        );
    }
    problems
}

/// The wire value of each example a fixture file holds.
fn examples(text: &str) -> Result<Vec<Value>, String> {
    let fixture: Value = serde_json::from_str(&lossy(text)).map_err(|e| e.to_string())?;
    let examples = fixture.as_array().ok_or("not a list of examples")?;
    examples
        .iter()
        .map(|example| {
            example
                .get("wire")
                .cloned()
                .ok_or("an example with no wire")
        })
        .collect::<Result<_, _>>()
        .map_err(str::to_owned)
}

/// `json` with each escape of a surrogate made U+FFFD's, so `serde_json` takes a lone one. A pair's
/// halves are lost too: no enum value or tag holds a character past U+FFFF.
fn lossy(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    let mut chars = json.chars();
    while let Some(c) = chars.next() {
        out.push(c);
        if c != '\\' {
            continue;
        }
        match chars.next() {
            Some('u') => {
                let hex: String = chars.by_ref().take(4).collect();
                let surrogate = u16::from_str_radix(&hex, 16)
                    .is_ok_and(|unit| (0xd800..=0xdfff).contains(&unit));
                out.push('u');
                out.push_str(if surrogate { "fffd" } else { &hex });
            }
            Some(escaped) => out.push(escaped),
            None => {}
        }
    }
    out
}

/// Each place of `schema` that none of `values` holds, sorted.
pub(super) fn uncovered(schema: &Value, values: &[Value]) -> Vec<String> {
    let mut wanted = BTreeSet::new();
    required(schema, "", &mut wanted);
    let mut held = BTreeSet::new();
    for value in values {
        exercised(schema, value, "", &mut held);
    }
    wanted.difference(&held).cloned().collect()
}

/// `path` and then `step`, as a path names a place.
fn joined(path: &str, step: &str) -> String {
    if path.is_empty() || step.starts_with('[') || step.starts_with('{') {
        format!("{path}{step}")
    } else {
        format!("{path}.{step}")
    }
}

/// A value at `path`, as a place an example must hold.
fn holding(path: &str, value: &Value) -> String {
    let at = if path.is_empty() { "the message" } else { path };
    format!("{at} = {value}")
}

/// The constants a union's branch is told apart by: each of its properties whose schema is one.
fn tags(branch: &Value) -> Vec<(&String, &Value)> {
    branch
        .get("properties")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(key, property)| property.get("const").map(|tag| (key, tag)))
        .collect()
}

/// Where a tagged branch sits, under the union at `path`.
fn branch_path(path: &str, tags: &[(&String, &Value)]) -> String {
    let told: Vec<String> = tags
        .iter()
        .map(|(key, tag)| match tag {
            Value::String(tag) => format!("{key}={tag}"),
            tag => format!("{key}={tag}"),
        })
        .collect();
    joined(path, &format!("({})", told.join(",")))
}

/// Whether null is a value of `schema`.
fn nullable(schema: &Value) -> bool {
    match schema.get("type") {
        Some(Value::String(kind)) if kind == "null" => true,
        Some(Value::Array(kinds)) if kinds.iter().any(|kind| kind == "null") => true,
        _ => branches(schema).any(nullable),
    }
}

/// Whether `schema` requires the property `key`.
fn requires(schema: &Value, key: &str) -> bool {
    schema
        .get("required")
        .and_then(Value::as_array)
        .is_some_and(|required| required.iter().any(|k| k == key))
}

/// The branches of `schema`, when it is a union.
fn branches(schema: &Value) -> impl Iterator<Item = &Value> {
    ["anyOf", "oneOf"]
        .into_iter()
        .filter_map(|keyword| schema.get(keyword).and_then(Value::as_array))
        .flatten()
}

fn properties(schema: &Value) -> impl Iterator<Item = (&String, &Value)> {
    schema
        .get("properties")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
}

/// Every place of `schema`, at `path`, into `out`: each property present, each optional one
/// absent, each nullable one null, each enum value and each tagged branch.
fn required(schema: &Value, path: &str, out: &mut BTreeSet<String>) {
    for branch in branches(schema) {
        let tags = tags(branch);
        if !tags.is_empty() {
            let at = branch_path(path, &tags);
            out.insert(at.clone());
            required(branch, &at, out);
        } else if let Some(constant) = branch.get("const") {
            out.insert(holding(path, constant));
        } else {
            required(branch, path, out);
        }
    }
    for value in schema
        .get("enum")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        out.insert(holding(path, value));
    }
    for (key, property) in properties(schema) {
        let at = joined(path, key);
        out.insert(format!("{at} present"));
        if !requires(schema, key) {
            out.insert(format!("{at} absent"));
        }
        if nullable(property) {
            out.insert(holding(&at, &Value::Null));
        }
        required(property, &at, out);
    }
    if let Some(items) = schema.get("items").filter(|items| items.is_object()) {
        required(items, &joined(path, "[]"), out);
    }
    if let Some(values) = schema.get("additionalProperties").filter(|v| v.is_object()) {
        let at = joined(path, "{}");
        out.insert(format!("{at} present"));
        required(values, &at, out);
    }
}

/// What `value` holds of `schema`'s places, at `path`, into `out`.
fn exercised(schema: &Value, value: &Value, path: &str, out: &mut BTreeSet<String>) {
    for branch in branches(schema) {
        let tags = tags(branch);
        if !tags.is_empty() {
            if tags
                .iter()
                .all(|(key, tag)| value.get(key.as_str()) == Some(*tag))
            {
                let at = branch_path(path, &tags);
                out.insert(at.clone());
                exercised(branch, value, &at, out);
            }
        } else if let Some(constant) = branch.get("const") {
            if constant == value {
                out.insert(holding(path, constant));
            }
        } else {
            exercised(branch, value, path, out);
        }
    }
    if schema
        .get("enum")
        .and_then(Value::as_array)
        .is_some_and(|values| values.contains(value))
    {
        out.insert(holding(path, value));
    }
    let known: BTreeSet<&String> = properties(schema).map(|(key, _)| key).collect();
    if let Value::Object(fields) = value {
        for (key, property) in properties(schema) {
            let at = joined(path, key);
            match fields.get(key) {
                None => drop(out.insert(format!("{at} absent"))),
                Some(field) => {
                    out.insert(format!("{at} present"));
                    if field.is_null() {
                        out.insert(holding(&at, field));
                    }
                    exercised(property, field, &at, out);
                }
            }
        }
        if let Some(values) = schema.get("additionalProperties").filter(|v| v.is_object()) {
            let at = joined(path, "{}");
            for (_, field) in fields.iter().filter(|(key, _)| !known.contains(key)) {
                out.insert(format!("{at} present"));
                exercised(values, field, &at, out);
            }
        }
    }
    if let (Value::Array(items), Some(each)) = (value, schema.get("items")) {
        for item in items {
            exercised(each, item, &joined(path, "[]"), out);
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// A message with an enum, an optional nullable enum, a tagged union, a union of constants, a
    /// list and an optional record, as the published schema writes each.
    fn schema() -> Value {
        json!({
            "type": "object",
            "required": ["state", "mode", "exit", "kind", "tags"],
            "properties": {
                "state": { "type": "string", "enum": ["on", "off"] },
                "mode": { "anyOf": [{ "type": "string", "enum": ["a", "b"] }, { "type": "null" }] },
                "exit": {
                    "oneOf": [
                        {
                            "type": "object",
                            "required": ["type"],
                            "properties": {
                                "type": { "type": "string", "const": "exited" },
                            },
                        },
                        {
                            "type": "object",
                            "required": ["type", "how"],
                            "properties": {
                                "type": { "type": "string", "const": "signalled" },
                                "how": { "type": "string", "enum": ["hard", "soft"] },
                            },
                        },
                    ],
                },
                "kind": { "oneOf": [{ "type": "string", "const": "x" }, { "type": "string", "const": "y" }] },
                "tags": { "type": "array", "items": { "type": "string", "enum": ["t"] } },
                "env": { "type": "object", "additionalProperties": { "type": "string", "enum": ["v"] } },
            },
        })
    }

    /// Two examples that hold every place of `schema()`.
    fn every_place() -> [Value; 2] {
        [
            json!({
                "state": "on", "mode": "a", "exit": { "type": "exited" }, "kind": "x",
                "tags": ["t"], "env": { "PATH": "v" },
            }),
            json!({
                "state": "off", "mode": null, "exit": { "type": "signalled", "how": "soft" },
                "kind": "y", "tags": [],
            }),
        ]
    }

    #[test]
    fn names_each_place_no_example_holds() {
        let everything = [
            "env absent",
            "env present",
            "env{} = \"v\"",
            "env{} present",
            "exit present",
            "exit.(type=exited)",
            "exit.(type=exited).type present",
            "exit.(type=signalled)",
            "exit.(type=signalled).how = \"hard\"",
            "exit.(type=signalled).how = \"soft\"",
            "exit.(type=signalled).how present",
            "exit.(type=signalled).type present",
            "kind = \"x\"",
            "kind = \"y\"",
            "kind present",
            "mode = \"a\"",
            "mode = \"b\"",
            "mode = null",
            "mode present",
            "state = \"off\"",
            "state = \"on\"",
            "state present",
            "tags present",
            "tags[] = \"t\"",
        ];
        assert_eq!(uncovered(&schema(), &[]), everything);
        assert_eq!(
            uncovered(&schema(), &every_place()),
            ["exit.(type=signalled).how = \"hard\"", "mode = \"b\""]
        );
        let [first, second] = every_place();
        let mut without_env = second.clone();
        without_env["env"] = json!({});
        assert_eq!(
            uncovered(&schema(), &[first.clone(), without_env]),
            [
                "env absent",
                "exit.(type=signalled).how = \"hard\"",
                "mode = \"b\""
            ]
        );
        let mut not_null = second;
        not_null["mode"] = json!("b");
        assert_eq!(
            uncovered(&schema(), &[first, not_null]),
            ["exit.(type=signalled).how = \"hard\"", "mode = null"]
        );
    }

    #[test]
    fn holds_a_branch_only_by_the_value_whose_tags_it_is_told_by() {
        let examples = [json!({ "exit": { "type": "exited", "how": "hard" } })];
        let gaps = uncovered(&schema(), &examples);
        assert!(gaps.contains(&"exit.(type=signalled).how = \"hard\"".to_owned()));
        assert!(!gaps.contains(&"exit.(type=exited)".to_owned()));
    }

    fn published<'a>(
        schemas: &'a BTreeMap<String, String>,
        messages: &'a [String],
    ) -> Published<'a> {
        Published { schemas, messages }
    }

    #[test]
    fn names_each_message_the_schema_lists_with_no_examples() {
        let schemas = BTreeMap::from([
            (
                "Thing.json".to_owned(),
                json!({ "type": "string" }).to_string(),
            ),
            (
                "Other.json".to_owned(),
                json!({ "type": "string" }).to_string(),
            ),
            (
                "Shared.json".to_owned(),
                json!({ "type": "string" }).to_string(),
            ),
        ]);
        let thing = fixture(&json!([{ "name": "one", "wire": "a" }]));
        let fixtures = BTreeMap::from([("Thing.json", thing.as_str()), ("checks.json", "{}")]);
        let listed = ["Thing".to_owned(), "Other".to_owned()];
        assert_eq!(
            missed(&fixtures, &published(&schemas, &listed)),
            [format!(
                "Other is a message of the protocol with no examples: add {INPUTS}/Other.json"
            )]
        );
        assert_eq!(
            missed(
                &fixtures,
                &published(&schemas, listed.get(..1).unwrap_or_default())
            ),
            Vec::<String>::new()
        );
        assert_eq!(
            messages(&json!({ "x-bazhen-messages": ["Thing", "Other"] })),
            Ok(vec!["Thing".to_owned(), "Other".to_owned()])
        );
        assert!(messages(&json!({})).is_err());
        assert!(messages(&json!({ "x-bazhen-messages": [1] })).is_err());
    }

    fn fixture(examples: &Value) -> String {
        examples.to_string()
    }

    #[test]
    fn fails_on_a_fixture_with_no_schema_no_example_or_a_value_none_holds() {
        let schemas = BTreeMap::from([("Thing.json".to_owned(), schema().to_string())]);
        let [first, second] = every_place();
        let third = json!({ "exit": { "type": "signalled", "how": "hard" }, "mode": "b" });
        let all = fixture(&json!([
            { "name": "one", "wire": first },
            { "name": "two", "wire": second },
            { "name": "three", "wire": third },
        ]));
        let fixtures = BTreeMap::from([("Thing.json", all.as_str()), ("checks.json", "{}")]);
        assert_eq!(
            missed(&fixtures, &published(&schemas, &[])),
            Vec::<String>::new()
        );
        let none = fixture(&json!([]));
        let fixtures = BTreeMap::from([("Thing.json", none.as_str()), ("Other.json", "[]")]);
        assert_eq!(
            missed(&fixtures, &published(&schemas, &[])),
            [
                "Other.json: no message of the protocol's schema is named so".to_owned(),
                format!("Thing.json holds no example: add one to {INPUTS}/Thing.json"),
            ]
        );
        let short = fixture(&json!([{ "name": "one", "wire": { "state": "on", "kind": "x" } }]));
        let problems = missed(
            &BTreeMap::from([("Thing.json", short.as_str())]),
            &published(&schemas, &[]),
        );
        assert!(
            problems.contains(&format!(
                "Thing.json: no example holds state = \"off\": add one to {INPUTS}/Thing.json"
            )),
            "{problems:?}"
        );
    }

    #[test]
    fn reads_an_example_holding_a_lone_surrogate() {
        let schemas = BTreeMap::from([("Thing.json".to_owned(), schema().to_string())]);
        let text =
            r#"[{ "name": "one", "wire": { "state": "on", "note": "\ud83d \\ud83d \udc4d" } }]"#;
        let problems = missed(
            &BTreeMap::from([("Thing.json", text)]),
            &published(&schemas, &[]),
        );
        assert!(
            problems.iter().all(|p| p.contains("no example holds")),
            "{problems:?}"
        );
        let escaped = |unit: &str| format!("\\u{unit}");
        let given = format!(
            "\"{} \\{} {}\"",
            escaped("d83d"),
            escaped("d83d"),
            escaped("00e9")
        );
        let made = format!(
            "\"{} \\{} {}\"",
            escaped("fffd"),
            escaped("d83d"),
            escaped("00e9")
        );
        assert_eq!(lossy(&given), made);
    }
}
