//! The human's key bindings, from `[keys]` in config.toml: served to the human as an apply changes
//! them, never to an agent, and kept as they are by a file that can't be applied.

use bazhen_protocol::daemon::ApplyConfigResponse;
use bazhen_protocol::keys::{AppKey, KeysResponse, TerminalKey};
use bazhen_protocol::views::ViewResponse;
use serde_json::json;

use crate::support::{Daemon, Res};

/// What a terminal chord sends in the file: the human's writing, which no agent may read.
const SECRET: &str = "s3cret";

/// Has the running `daemon` apply `toml` as its config.toml, and says how many mistakes it has.
fn applied(daemon: &Daemon, toml: &str) -> Res<usize> {
    daemon.write_config(toml)?;
    let answer = daemon.call("POST", "/v1/config/apply", None::<&()>)?;
    Ok(answer.json::<ApplyConfigResponse>()?.mistakes.len())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn serves_the_keys_to_the_human_as_an_apply_changes_them_and_none_of_them_to_an_agent() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let run = || -> Res<()> {
        let keys = || -> Res<KeysResponse> { daemon.call("GET", "/v1/keys", None::<&()>)?.json() };
        assert_eq!(keys()?, KeysResponse::default(), "no file");

        let toml = format!(
            "[keys.app]\ngoto = \"Mod+K\"\n[keys.terminal]\n\"Shift+Enter\" = \"{SECRET}\"\n"
        );
        assert_eq!(applied(&daemon, &toml)?, 0);
        let bound = KeysResponse {
            app: vec![AppKey {
                action: "goto".to_owned(),
                chords: vec!["mod+k".to_owned()],
            }],
            terminal: vec![TerminalKey {
                chord: "shift+enter".to_owned(),
                text: Some(SECRET.to_owned()),
            }],
            problems: vec![],
        };
        assert_eq!(keys()?, bound, "applied with no restart");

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

        let broken = format!("[keys.terminal]\n\"shift+enter\" = \"{SECRET}\n");
        assert_eq!(applied(&daemon, &broken)?, 1);
        assert_eq!(keys()?, bound, "a broken file changes nothing");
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
fn a_start_skips_a_key_it_cant_use_and_serves_the_view_never_to_an_agent() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let mut daemon = Daemon::unstarted()?;
    daemon.write_config(&format!(
        "[keys.app]\ngoto = \"Mod+J\"\nGoto = \"mod+x\"\n\
         [keys.terminal]\n\"ctrl+a\" = \"{SECRET}\"\n"
    ))?;
    daemon.restart()?;
    let read: ViewResponse = daemon.call("GET", "/v1/views/keys", None::<&()>)?.json()?;
    let view = serde_json::to_value(read.body)?;
    let (agent, _terminal) = daemon.program(&["sh", "-c", "exec sleep 600"])?;
    let token = daemon.token_of(&agent)?;
    let as_agent = [("bazhen-agent-token", token.as_str())];
    let refused = daemon.call_with("GET", "/v1/views/keys", &as_agent, None::<&()>)?;
    assert_eq!(
        view,
        json!({
            "fields": { "problemCount": 1, "keysFileLeft": false },
            "lists": {
                "app": [{ "id": "goto", "chords": ["mod+j"] }],
                "terminal": [{ "id": "ctrl+a", "text": SECRET }],
                "problems": [{
                    "id": "0",
                    "key": "keys.app.Goto",
                    "problem": "an action's name is lowercase words joined by dots, as agent.next",
                }],
            },
        })
    );
    assert_eq!(refused.status, 403, "{}", refused.text());
    assert!(!refused.text().contains(SECRET), "{}", refused.text());
    Ok(())
}
