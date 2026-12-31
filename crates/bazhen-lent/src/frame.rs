//! What opencode's server says on the socket, and what it is answered: the Model Context Protocol,
//! in which this side is the server that has the tools.

use serde_json::{Map, Value, json};

/// Where a call says which session made it. opencode puts it there; the model can't.
const SESSION: &str = "/_meta/ai.opencode~1sessionID";

/// The protocol's word for a method that isn't served.
const NO_METHOD: i32 = -32601;

/// One call of a tool.
#[derive(Clone, PartialEq)]
pub struct Call {
    /// The request's id, given back with the answer.
    pub id: Value,
    /// The session that made it, where the server named one.
    pub session: Option<String>,
    pub tool: String,
    pub arguments: Map<String, Value>,
}

/// What a model wrote is never shown, only how much of it there is.
impl std::fmt::Debug for Call {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Call")
            .field("id", &self.id)
            .field("session", &self.session)
            .field("tool", &self.tool.len())
            .field("arguments", &self.arguments.len())
            .finish()
    }
}

/// One message of the server's.
#[derive(Debug, Clone, PartialEq)]
pub enum Heard {
    /// It begins, on this version of the protocol.
    Begins {
        id: Value,
        version: String,
    },
    /// It asks which tools there are.
    Lists {
        id: Value,
    },
    Calls(Call),
    /// It asks for a sign of life.
    Pings {
        id: Value,
    },
    /// It asks for what isn't served.
    Other {
        id: Value,
    },
    /// It tells something, or it is no message: nothing is answered.
    Nothing,
}

/// Reads one message.
pub fn heard(text: &str) -> Heard {
    let Ok(Value::Object(mut fields)) = bazhen_json::from_slice(text.as_bytes()) else {
        return Heard::Nothing;
    };
    let Some(id @ (Value::Number(_) | Value::String(_))) = fields.remove("id") else {
        return Heard::Nothing;
    };
    let mut params = fields.remove("params").unwrap_or_default();
    match fields.get("method").and_then(Value::as_str) {
        Some("initialize") => Heard::Begins {
            id,
            version: params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
        },
        Some("tools/list") => Heard::Lists { id },
        Some("ping") => Heard::Pings { id },
        Some("tools/call") => {
            let session = params.pointer(SESSION).and_then(Value::as_str);
            let session = session
                .filter(|id| bazhen_opencode::is_id(id))
                .map(str::to_owned);
            let Some(tool) = params.get("name").and_then(Value::as_str) else {
                return Heard::Other { id };
            };
            let tool = tool.to_owned();
            let arguments = match params.get_mut("arguments").map(Value::take) {
                Some(Value::Object(arguments)) => arguments,
                _ => Map::new(),
            };
            Heard::Calls(Call {
                id,
                session,
                tool,
                arguments,
            })
        }
        Some(_) => Heard::Other { id },
        // An answer: nothing was asked.
        None => Heard::Nothing,
    }
}

/// A tool as the model is told of it.
#[derive(Debug, Clone, PartialEq)]
pub struct Tool {
    pub name: &'static str,
    pub description: &'static str,
    /// The JSON schema of its arguments.
    pub arguments: Value,
}

/// What a call is answered: words for the model.
#[derive(Clone, PartialEq, Eq)]
pub struct Told {
    pub words: String,
    /// Whether nothing was done, or it isn't known that it was.
    pub failed: bool,
}

impl Told {
    pub fn done(words: impl Into<String>) -> Self {
        Self {
            words: words.into(),
            failed: false,
        }
    }

    pub fn refused(words: impl Into<String>) -> Self {
        Self {
            words: words.into(),
            failed: true,
        }
    }
}

/// It may hold what is in the notebook: only its length is shown.
impl std::fmt::Debug for Told {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Told")
            .field("words", &self.words.len())
            .field("failed", &self.failed)
            .finish()
    }
}

fn answer(id: &Value, result: &Value) -> String {
    json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string()
}

pub(crate) fn begins(id: &Value, version: &str) -> String {
    answer(
        id,
        &json!({
            "protocolVersion": version,
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "bazhen", "version": env!("CARGO_PKG_VERSION") },
        }),
    )
}

/// The list of `tools`, each for the model alone.
pub(crate) fn lists(id: &Value, tools: &[Tool]) -> String {
    let tools: Vec<Value> = tools
        .iter()
        .map(|tool| {
            json!({
                "name": tool.name,
                "description": tool.description,
                "inputSchema": tool.arguments,
                "_meta": { "ui": { "visibility": ["model"] } },
            })
        })
        .collect();
    answer(id, &json!({ "tools": tools }))
}

pub(crate) fn told(id: &Value, told: &Told) -> String {
    let content = json!([{ "type": "text", "text": told.words }]);
    answer(id, &json!({ "content": content, "isError": told.failed }))
}

pub(crate) fn pings(id: &Value) -> String {
    answer(id, &json!({}))
}

pub(crate) fn unserved(id: &Value) -> String {
    let error = json!({ "code": NO_METHOD, "message": "no such method" });
    json!({ "jsonrpc": "2.0", "id": id, "error": error }).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(params: &Value) -> Heard {
        heard(&json!({ "id": 3, "method": "tools/call", "params": params }).to_string())
    }

    #[test]
    fn takes_the_session_of_a_call_from_where_opencode_puts_it_and_from_nowhere_else() {
        let named = |params: Value| match call(&params) {
            Heard::Calls(call) => call.session,
            other => panic!("{other:?}"),
        };
        let real = json!({
            "name": "send",
            "arguments": { "sessionID": "ses_b", "_meta": { "ai.opencode/sessionID": "ses_b" } },
            "_meta": { "ai.opencode/sessionID": "ses_a", "progressToken": 2 },
        });
        assert_eq!(named(real).as_deref(), Some("ses_a"));
        let argued = json!({
            "name": "send",
            "arguments": { "_meta": { "ai.opencode/sessionID": "ses_b" } },
        });
        assert_eq!(named(argued), None);
        for bad in [
            json!("../ses_a"),
            json!("ses_a?x"),
            json!(""),
            json!(7),
            json!(null),
        ] {
            let params = json!({ "name": "send", "_meta": { "ai.opencode/sessionID": bad } });
            assert_eq!(named(params), None, "{bad}");
        }
    }

    #[test]
    fn answers_what_is_asked_and_nothing_that_is_only_told() {
        let of = |text: &str| heard(text);
        assert_eq!(
            of(
                r#"{"jsonrpc":"2.0","id":"a","method":"initialize","params":{"protocolVersion":"v"}}"#
            ),
            Heard::Begins {
                id: json!("a"),
                version: "v".to_owned()
            }
        );
        assert_eq!(
            of(r#"{"id":1,"method":"tools/list"}"#),
            Heard::Lists { id: json!(1) }
        );
        assert_eq!(
            of(r#"{"id":1,"method":"ping"}"#),
            Heard::Pings { id: json!(1) }
        );
        assert_eq!(
            of(r#"{"id":1,"method":"resources/list"}"#),
            Heard::Other { id: json!(1) }
        );
        for told in [
            r#"{"method":"notifications/initialized"}"#,
            r#"{"id":{},"method":"ping"}"#,
            r#"{"id":1,"result":{}}"#,
            "[]",
            "x",
        ] {
            assert_eq!(of(told), Heard::Nothing, "{told}");
        }
    }

    #[test]
    fn lends_each_tool_to_the_model_alone() {
        let tools = [Tool {
            name: "send",
            description: "d",
            arguments: json!({ "type": "object" }),
        }];
        let said: Value = serde_json::from_str(&lists(&json!(1), &tools)).unwrap();
        assert_eq!(
            said.pointer("/result/tools/0/_meta/ui/visibility"),
            Some(&json!(["model"]))
        );
    }
}
