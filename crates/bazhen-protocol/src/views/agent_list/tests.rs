use serde_json::json;

use super::AgentListView;
use crate::redaction::hides_the_secret;

#[test]
fn shows_of_an_agents_body_its_ids_states_and_counts_never_what_was_written() {
    let view: AgentListView = serde_json::from_value(json!({
        "fields": { "liveCount": 1 },
        "lists": {
            "groups": [{
                "id": "grp_3f2a9c1d5e7b8a60",
                "environmentId": "env_019000000000700080000000000000e1",
                "project": "s3cret",
                "agentIds": ["agent_019000000000700080000000000000a1"]
            }],
            "agents": [{
                "id": "agent_019000000000700080000000000000a1",
                "label": "s3cret",
                "name": "s3cret",
                "project": "s3cret",
                "harness": "claude-code",
                "remote": false,
                "state": "running",
                "activity": "working",
                "needsYou": true,
                "pinned": false,
                "shells": { "total": 2, "busy": 1 },
                "startOverdueAt": null,
                "headline": { "text": "s3cret", "at": "2026-12-14T10:00:00.000Z" },
                "stateChangedAt": "2026-12-14T10:00:00.000Z",
                "contextUsedPercent": null,
                "model": "s3cret",
                "labels": {}
            }]
        }
    }))
    .unwrap();

    hides_the_secret(
        &view,
        &[
            "agent_019000000000700080000000000000a1",
            "env_019000000000700080000000000000e1",
            "Running",
            "needs_you: true",
            "total: 2",
            "agents: 1",
            "live_count: 1",
        ],
    );
    hides_the_secret(&view.lists.agents[0].headline, &["text: 6"]);
}
