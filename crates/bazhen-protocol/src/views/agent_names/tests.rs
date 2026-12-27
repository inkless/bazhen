use serde_json::json;

use super::{AGENT_NAMES_MAX, AgentNameRow, AgentNamesArgs};
use crate::redaction::hides_the_secret;
use crate::views::{VIEW_CLIENT_FRAME_MAX_BYTES, ViewClientFrame};

fn ids(count: usize) -> Vec<String> {
    (0..count)
        .map(|n| format!("agent_0190000000007000800000000000{n:04}"))
        .collect()
}

#[test]
fn takes_as_many_agents_as_its_most_and_refuses_more_or_none_said() {
    let read = |args| serde_json::from_value::<AgentNamesArgs>(args).map(|args| args.ids.len());
    assert_eq!(read(json!({ "ids": [] })).unwrap(), 0);
    assert_eq!(
        read(json!({ "ids": ids(AGENT_NAMES_MAX) })).unwrap(),
        AGENT_NAMES_MAX
    );
    assert!(read(json!({ "ids": ids(AGENT_NAMES_MAX + 1) })).is_err());
    assert!(read(json!({ "ids": ["LK-203"] })).is_err());
    assert!(read(json!({})).is_err());
}

#[test]
fn an_open_that_names_the_most_agents_fits_the_largest_frame_an_app_sends() {
    let open = json!({
        "type": "open", "sub": u32::MAX, "gen": u32::MAX, "view": "agent_names",
        "args": { "ids": ids(AGENT_NAMES_MAX) },
    });
    assert!(serde_json::from_value::<ViewClientFrame>(open.clone()).is_ok());
    let size = open.to_string().len();
    assert!(size <= VIEW_CLIENT_FRAME_MAX_BYTES, "{size} bytes");
}

#[test]
fn an_agents_name_shows_its_id_and_state_and_not_what_it_is_called() {
    let named: AgentNameRow = serde_json::from_value(json!({
        "id": ids(1)[0], "label": "@s3cret", "state": "closed",
    }))
    .unwrap();
    hides_the_secret(&named, &[&ids(1)[0], "Closed"]);
}
