//! The human's key bindings, from keys.toml in the daemon's config directory: served to the human
//! as the file changes, never to an agent, and a broken file stops nothing.

use std::fs;

use bazhen_protocol::keys::{AppKey, KeysProblem, KeysResponse, TerminalKey};
use bazhen_protocol::views::ViewResponse;
use serde_json::json;

use crate::support::{Daemon, Res};

/// What a terminal chord sends in the file: the human's writing, which no agent may read.
const SECRET: &str = "s3cret";

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn serves_keys_toml_to_the_human_as_it_changes_and_none_of_it_to_an_agent() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let run = || -> Res<()> {
        let keys = || -> Res<KeysResponse> { daemon.call("GET", "/v1/keys", None::<&()>)?.json() };
        assert_eq!(keys()?, KeysResponse::default(), "no file");

        let file = daemon.home.join("config/keys.toml");
        fs::write(
            &file,
            format!("[app]\ngoto = \"Mod+K\"\n[terminal]\n\"Shift+Enter\" = \"{SECRET}\"\n"),
        )?;
        assert_eq!(
            keys()?,
            KeysResponse {
                app: vec![AppKey {
                    action: "goto".to_owned(),
                    chords: vec!["mod+k".to_owned()],
                }],
                terminal: vec![TerminalKey {
                    chord: "shift+enter".to_owned(),
                    text: Some(SECRET.to_owned()),
                }],
                problems: vec![],
            },
            "the file, read with no restart"
        );

        let (agent, _terminal) = daemon.program(&["sh", "-c", "exec sleep 600"])?;
        let token = daemon.token_of(&agent)?;
        let as_agent = [("bazhen-agent-token", token.as_str())];
        let refused = daemon.call_with("GET", "/v1/keys", &as_agent, None::<&()>)?;
        assert_eq!(refused.status, 403, "{}", refused.text());
        assert!(!refused.text().contains(SECRET), "{}", refused.text());
        let state = daemon.call_with("GET", "/v1/state", &as_agent, None::<&()>)?;
        assert_eq!(state.status, 200, "{}", state.text());
        assert!(
            !state.text().contains(SECRET),
            "the agent's state: {}",
            state.text()
        );

        fs::write(&file, format!("[terminal]\n\"shift+enter\" = \"{SECRET}\n"))?;
        assert_eq!(
            keys()?,
            KeysResponse {
                problems: vec![KeysProblem {
                    key: "keys.toml".to_owned(),
                    problem: "it isn't valid TOML, at line 2".to_owned(),
                }],
                ..KeysResponse::default()
            },
            "a broken file binds nothing"
        );
        daemon.state()?;
        assert!(
            !daemon.log().contains(SECRET),
            "the daemon's log: {}",
            daemon.log()
        );
        Ok(())
    };
    daemon.explained(run()).unwrap();
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn serves_the_keys_view_as_keys_toml_changes_and_never_to_an_agent() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let daemon = Daemon::start()?;
    let view = || -> Res<serde_json::Value> {
        let read: ViewResponse = daemon.call("GET", "/v1/views/keys", None::<&()>)?.json()?;
        Ok(serde_json::to_value(read.body)?)
    };
    let empty = view()?;
    fs::write(
        daemon.home.join("config/keys.toml"),
        format!(
            "[app]\ngoto = \"Mod+J\"\nGoto = \"mod+x\"\n[terminal]\n\"ctrl+a\" = \"{SECRET}\"\n"
        ),
    )?;
    let written = view()?;
    let (agent, _terminal) = daemon.program(&["sh", "-c", "exec sleep 600"])?;
    let token = daemon.token_of(&agent)?;
    let as_agent = [("bazhen-agent-token", token.as_str())];
    let refused = daemon.call_with("GET", "/v1/views/keys", &as_agent, None::<&()>)?;
    assert_eq!(
        empty,
        json!({ "fields": { "problemCount": 0 }, "lists": { "app": [], "terminal": [], "problems": [] } })
    );
    assert_eq!(
        written,
        json!({
            "fields": { "problemCount": 1 },
            "lists": {
                "app": [{ "id": "goto", "chords": ["mod+j"] }],
                "terminal": [{ "id": "ctrl+a", "text": SECRET }],
                "problems": [{
                    "id": "0",
                    "key": "app.Goto",
                    "problem": "an action's name is lowercase words joined by dots, as agent.next",
                }],
            },
        })
    );
    assert_eq!(refused.status, 403, "{}", refused.text());
    assert!(!refused.text().contains(SECRET), "{}", refused.text());
    Ok(())
}
