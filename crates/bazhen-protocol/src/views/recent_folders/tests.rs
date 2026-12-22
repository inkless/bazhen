use serde_json::json;

use super::{RecentFolder, RecentFoldersArgs};
use crate::redaction::hides_the_secret;

#[test]
fn reads_how_many_folders_in_steps_of_twenty_up_to_a_hundred_and_twenty_when_not_given() {
    let read = |args| serde_json::from_value::<RecentFoldersArgs>(args).map(|args| args.shown);
    assert_eq!(read(json!({})).unwrap(), 20);
    assert_eq!(read(json!({ "shown": 0 })).unwrap(), 0);
    assert_eq!(read(json!({ "shown": 100 })).unwrap(), 100);
    assert!(read(json!({ "shown": 30 })).is_err());
    assert!(read(json!({ "shown": 120 })).is_err());
}

#[test]
fn a_recent_folder_shows_its_id_and_not_its_path() {
    let folder: RecentFolder = serde_json::from_value(json!({
        "id": "dir_1", "folder": "/s3cret", "usedAt": "2026-12-01T00:00:00.000Z",
    }))
    .unwrap();
    hides_the_secret(&folder, &["dir_1", "2026-12-01"]);
}
