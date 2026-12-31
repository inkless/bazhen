use bazhen_protocol::ids::AgentId;
use bazhen_store::AppendError;
use serde_json::{Value, json};

use super::*;
use crate::testing::mail::fixture;
use crate::testing::{Daemon as Fixture, pull};

/// The status and body of `response`.
fn seen(f: &Fixture, response: Response) -> (u16, Value) {
    let status = response.status().as_u16();
    let bytes = f
        .runtime
        .block_on(axum::body::to_bytes(response.into_body(), 1 << 20))
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// Opens `need` again as `viewer`, under `key`.
fn reopened(f: &Fixture, need: &str, viewer: Option<Viewer>, body: &Value) -> (u16, Value) {
    let response = f.runtime.block_on(reopen(
        State(f.shared.clone()),
        PathId(need.to_owned()),
        viewer.map(Extension),
        HeaderMap::new(),
        Bytes::from(body.to_string()),
    ));
    seen(f, response)
}

fn key(key: &str) -> Value {
    json!({ "idempotencyKey": key })
}

/// Opens an item for `agent`'s failed turn, answering its id.
fn failed(f: &Fixture, agent: &AgentId) -> String {
    let agent = agent.clone();
    f.runtime
        .block_on(f.shared.store.run(move |store| {
            store.write(|w| {
                w.turn_failed(&agent, Some("overloaded"))?;
                let open = w.reads().open_attention(agent.as_str())?;
                Ok::<_, AppendError>(open.last().map(|item| item.id.to_string()))
            })
        }))
        .unwrap()
        .unwrap()
        .unwrap()
}

fn dismissed(f: &Fixture, item: &str, key: &str) -> u16 {
    let response = f.runtime.block_on(crate::attention::dismiss(
        State(f.shared.for_agents.clone()),
        PathId(item.to_owned()),
        Bytes::from(json!({ "idempotencyKey": key }).to_string()),
    ));
    response.status().as_u16()
}

fn is_open(f: &Fixture, agent: &AgentId, item: &str) -> bool {
    let reader = f.shared.store.reader().unwrap();
    let open = reader.reads().open_attention(agent.as_str()).unwrap();
    open.iter().any(|open| open.id.as_str() == item)
}

#[test]
fn opens_again_an_item_the_human_dismissed_from_the_socket_or_a_device_once_per_key() {
    let f = fixture(pull());
    let device = Viewer {
        id: bazhen_protocol::ids::DeviceId::mint(1, [7; 16]),
        name: "phone".to_owned(),
    };
    let (socket, phone) = (failed(&f, &f.to), failed(&f, &f.peer));
    assert_eq!(
        (dismissed(&f, &socket, "d1"), dismissed(&f, &phone, "d2")),
        (200, 200)
    );
    let by_socket = reopened(&f, &socket, None, &key("r1"));
    let again = reopened(&f, &socket, None, &key("r1"));
    let by_phone = reopened(&f, &phone, Some(device), &key("r2"));
    assert_eq!(
        (
            by_socket.0,
            by_socket.1["eventIds"].as_array().map(Vec::len),
            &again,
            by_phone.0,
            [is_open(&f, &f.to, &socket), is_open(&f, &f.peer, &phone)],
        ),
        (200, Some(1), &by_socket, 200, [true, true])
    );
}

#[test]
fn refuses_to_open_again_an_item_open_answered_or_unknown_or_a_body_with_no_key() {
    let f = fixture(pull());
    let open = failed(&f, &f.peer);
    let replied = failed(&f, &f.to);
    let response = f.runtime.block_on(crate::attention::reply(
        State(f.shared.for_agents.clone()),
        PathId(replied.clone()),
        axum::Extension(crate::testing::caller(None)),
        Bytes::from(json!({ "idempotencyKey": "p", "body": "go on" }).to_string()),
    ));
    f.hand_over();
    let dismissed_item = failed(&f, &f.to);
    assert_eq!(
        (
            response.status().as_u16(),
            dismissed(&f, &dismissed_item, "dismiss")
        ),
        (200, 200)
    );
    let first = reopened(&f, &dismissed_item, None, &key("k"));
    let refusal = |answer: (u16, Value)| (answer.0, answer.1["error"].clone());
    assert_eq!(
        [
            reopened(&f, &open, None, &key("a")),
            reopened(&f, &replied, None, &key("b")),
            reopened(&f, "attn_none", None, &key("c")),
            reopened(&f, "agent_1", None, &key("d")),
            reopened(&f, &dismissed_item, None, &json!({})),
            reopened(&f, &open, None, &key("k")),
        ]
        .map(refusal),
        [
            (409, json!("conflict")),
            (409, json!("conflict")),
            (404, json!("not_found")),
            (404, json!("not_found")),
            (400, json!("invalid_request")),
            (409, json!("conflict")),
        ]
    );
    assert_eq!(first.0, 200);
}
