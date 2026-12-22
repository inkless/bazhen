use serde_json::json;

use super::{ShellFolder, ShellListArgs, ShellListRow};
use crate::redaction::hides_the_secret;

#[test]
fn reads_shown_in_steps_of_twenty_up_to_two_hundred_and_a_hundred_when_not_given() {
    let read = |args| serde_json::from_value::<ShellListArgs>(args).map(|args| args.shown);
    assert_eq!(read(json!({})).unwrap(), 100);
    assert_eq!(read(json!({ "shown": 0 })).unwrap(), 0);
    assert_eq!(read(json!({ "shown": 200 })).unwrap(), 200);
    assert!(read(json!({ "shown": 30 })).is_err());
    assert!(read(json!({ "shown": 220 })).is_err());
}

#[test]
fn tells_a_folder_in_debug_by_its_id_and_how_many_shells_never_its_label() {
    let folder: ShellFolder = serde_json::from_value(json!({
        "id": "dir_3f2a9c1d5e7b8a60",
        "label": "s3cret",
        "shellIds": ["term_019000000000700080000000000000a1"]
    }))
    .unwrap();
    hides_the_secret(&folder, &["dir_3f2a9c1d5e7b8a60", "shells: 1"]);
}

#[test]
fn tells_a_row_in_debug_by_its_id_and_state_never_its_name_label_or_folders() {
    let row: ShellListRow = serde_json::from_value(json!({
        "id": "term_019000000000700080000000000000a1",
        "environmentId": "env_019000000000700080000000000000e1",
        "state": "running",
        "generation": 2,
        "linkedAgentId": null,
        "name": "s3cret",
        "label": "s3cret · s3cret",
        "busy": true,
        "cwd": "/s3cret",
        "currentCwd": "/s3cret/s3cret",
        "needsRestart": false,
        "openedAt": "2026-12-01T00:00:00.000Z",
        "creatingSince": null,
        "started": true,
        "givenUp": false,
        "retypeable": false
    }))
    .unwrap();
    hides_the_secret(
        &row,
        &[
            "term_019000000000700080000000000000a1",
            "Running",
            "busy: true",
        ],
    );
}
