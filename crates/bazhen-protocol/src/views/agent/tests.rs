use std::collections::BTreeSet;

use serde_json::{Value, json};

use super::{AgentCard, ObservedRow, ShellRow};
use crate::agents::Agent;
use crate::shells::Shell;

fn keys(value: &impl serde::Serialize) -> BTreeSet<String> {
    match serde_json::to_value(value).unwrap() {
        Value::Object(object) => object.keys().cloned().collect(),
        other => panic!("not an object: {other}"),
    }
}

#[test]
fn splits_an_agent_into_a_card_and_its_live_row_with_every_key_of_it_in_one_of_them() {
    let agent: Agent = serde_json::from_value(json!({
        "id": "agent_01900000000070008000000000000001",
        "environmentId": "env_01900000000070008000000000000001",
        "harness": "claude-code",
        "project": "p",
        "cwd": "/w",
        "state": "running",
        "terminalId": null,
        "generation": null,
        "externalRef": null,
        "exit": null,
        "activity": {
            "value": "working",
            "source": "native",
            "confidence": 1,
            "observedAt": "2026-12-01T00:00:00.000Z"
        },
        "usage": { "contextUsedPercent": 12.5 },
        "listening": true
    }))
    .unwrap();
    let mut all = keys(&agent);
    all.extend(["launchedByLabel", "terminalState"].map(str::to_owned));
    assert!(all.remove("role"), "its role reaches the page as a label");

    let (card, live) = AgentCard::split(agent, None, None);
    let (card, live) = (keys(&card), keys(&live));

    assert_eq!(&card | &live, all);
    assert_eq!(
        &card & &live,
        BTreeSet::from(["id".to_owned()]),
        "only the id is in both"
    );
    assert_eq!(
        live,
        ["activity", "id", "listening", "usage"]
            .map(str::to_owned)
            .into()
    );
}

fn shell(name: Option<&str>, cwd: &str, foreground: Option<&str>) -> Shell {
    serde_json::from_value(json!({
        "id": "term_01900000000070008000000000000001",
        "environmentId": "env_01900000000070008000000000000001",
        "state": "running",
        "generation": 0,
        "cwd": cwd,
        "linkedAgentId": null,
        "name": name,
        "foreground": foreground.map(|command| json!({
            "command": command,
            "since": "2026-12-01T00:00:00.000Z"
        })),
        "theme": "dark",
        "attachCommand": null,
        "commands": []
    }))
    .unwrap()
}

#[test]
fn labels_a_shell_by_its_name_else_its_folders_last_part_and_then_the_program_it_runs() {
    let rows = [
        shell(Some("build"), "/home/me/repo", None),
        shell(None, "/home/me/repo/", None),
        shell(Some(""), "/", None),
        shell(None, "/home/me/repo", Some("cargo test")),
    ]
    .map(|shell| ShellRow::new(shell, None));

    let drawn: Vec<(&str, bool)> = rows.iter().map(|r| (r.label.as_str(), r.busy)).collect();

    assert_eq!(
        drawn,
        [
            ("build", false),
            ("repo", false),
            ("/", false),
            ("repo · cargo test", true),
        ]
    );
}

#[test]
fn writes_a_shell_row_as_the_shell_with_its_label_and_busy_beside_its_keys() {
    let shell = shell(None, "/home/me/repo", Some("cargo test"));
    let row = ShellRow::new(shell.clone(), Some("lead".to_owned()));

    let mut wire = serde_json::to_value(&shell).unwrap();
    let object = wire.as_object_mut().unwrap();
    object.insert("linkedAgentLabel".into(), json!("lead"));
    object.insert("label".into(), json!("repo · cargo test"));
    object.insert("busy".into(), json!(true));

    assert_eq!(serde_json::to_value(&row).unwrap(), wire);
    assert_eq!(serde_json::from_value::<ShellRow>(wire).unwrap(), row);
}

#[test]
fn tells_a_shell_row_or_an_observed_row_in_debug_without_what_anyone_wrote() {
    let mut shell = shell(Some("s3cret name"), "/s3cret/w", Some("s3cret-program"));
    shell.last_command = Some("s3cret line".to_owned());
    let row = ShellRow::new(shell, Some("s3cret agent".to_owned()));
    let observed: ObservedRow = serde_json::from_value(json!({
        "id": "obs_01900000000070008000000000000001",
        "direction": "sent",
        "otherId": "agent_01900000000070008000000000000002",
        "otherLabel": "s3cret label",
        "summary": "s3cret summary",
        "accepted": true,
        "at": "2026-12-01T00:00:00.000Z"
    }))
    .unwrap();
    let told = format!("{row:?} {observed:?}");
    assert!(!told.contains("s3cret"), "{told}");
}
