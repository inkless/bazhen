//! The `keys` view: the human's app key bindings, read from their file as it is now.

use bazhen_protocol::keys::KeysResponse;
use bazhen_protocol::views::{
    JsonObject, KEY_ACTIONS_MAX, KEY_PROBLEMS_SHOWN, KeyBindingRow, KeyProblemRow, KeysFields,
    KeysLists, KeysView, ViewBody,
};
use bazhen_store::{Reads, ViewerClass};
use unicode_segmentation::UnicodeSegmentation as _;

use super::{BuildError, Inputs, body_of};

/// How long a problem's key, and why it is one, may each be, in bytes as JSON writes them.
const ROW_TEXT_MAX_BYTES: usize = 200;

pub(super) fn build(
    _: Reads<'_>,
    inputs: &Inputs,
    _: &JsonObject,
    _: ViewerClass,
) -> Result<ViewBody, BuildError> {
    body_of(&view(&inputs.keys.current()))
}

fn view(keys: &KeysResponse) -> KeysView {
    // First, so a file with many problems still says it.
    let past = keys.app.len().saturating_sub(KEY_ACTIONS_MAX);
    let capped = (past > 0).then(|| KeyProblemRow {
        id: "app".to_owned(),
        key: "app".to_owned(),
        problem: format!(
            "only the first {KEY_ACTIONS_MAX} actions, by name, are applied: {past} more aren't"
        ),
    });
    let found = keys
        .problems
        .iter()
        .enumerate()
        .map(|(at, found)| KeyProblemRow {
            id: at.to_string(),
            key: row_text(&found.key),
            problem: row_text(&found.problem),
        });
    KeysView {
        fields: KeysFields {
            problem_count: (keys.problems.len() + usize::from(capped.is_some())) as u64,
        },
        lists: KeysLists {
            app: keys
                .app
                .iter()
                .take(KEY_ACTIONS_MAX)
                .map(|bound| KeyBindingRow {
                    id: bound.action.clone(),
                    chords: bound.chords.clone(),
                })
                .collect(),
            problems: capped
                .into_iter()
                .chain(found)
                .take(KEY_PROBLEMS_SHOWN)
                .collect(),
        },
    }
}

/// `text` cut to [`ROW_TEXT_MAX_BYTES`] as JSON writes it, at a grapheme's edge, each control
/// character a space.
fn row_text(text: &str) -> String {
    let mut cut = String::new();
    let mut written = 0;
    for grapheme in text.graphemes(true) {
        let grapheme: String = grapheme
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        written += grapheme.len() + grapheme.matches(['"', '\\']).count();
        if written > ROW_TEXT_MAX_BYTES {
            break;
        }
        cut.push_str(&grapheme);
    }
    cut
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use bazhen_protocol::keys::{ACTION_CHORDS_MAX, ACTION_NAME_MAX};
    use bazhen_protocol::views::{JsonObject, ViewBody};
    use bazhen_store::{Store, ViewerClass};
    use serde_json::{Value, json};

    use super::{KEY_ACTIONS_MAX, KEY_PROBLEMS_SHOWN, ROW_TEXT_MAX_BYTES, build};
    use crate::attention::Inbox;
    use crate::keys::{KEYS_FILE, KEYS_FILE_MAX, Keys};
    use crate::testing::TempDir;
    use crate::views::{Inputs, SOCKET_CAP_BYTES};

    /// The view as built once for each of `files`, written in turn over the last.
    fn built(files: &[&str]) -> Vec<Value> {
        let dir = TempDir::new("views-keys");
        let store = Store::open(&dir.path().join("bazhen.db")).unwrap();
        let file = dir.path().join(KEYS_FILE);
        let kinds = store.kinds();
        let inputs = Inputs {
            inbox: Inbox(Arc::default(), Arc::clone(&kinds)),
            kinds,
            keys: Arc::new(Keys::new(Some(file.clone()))),
        };
        let view = |text: &&str| {
            std::fs::write(&file, text).unwrap();
            let body: ViewBody = build(
                store.reads(),
                &inputs,
                &JsonObject::new(),
                ViewerClass::Owner,
            )
            .unwrap();
            serde_json::to_value(body).unwrap()
        };
        files.iter().map(view).collect()
    }

    #[test]
    fn shows_the_files_app_keys_and_problems_as_it_changes_and_none_of_a_terminals_text() {
        let views = built(&[
            "[app]\ngoto = \"Mod+J\"\n\"fleet.toggle\" = false\nGoto = \"mod+x\"\n[terminal]\n\"ctrl+a\" = \"s3cret\"\n",
            "[app]\ngoto = \"mod+p\"\n",
        ]);
        let changed = json!({
            "fields": { "problemCount": 0 },
            "lists": { "app": [{ "id": "goto", "chords": ["mod+p"] }], "problems": [] },
        });
        assert_eq!(
            views,
            [
                json!({
                    "fields": { "problemCount": 1 },
                    "lists": {
                        "app": [
                            { "id": "fleet.toggle", "chords": [] },
                            { "id": "goto", "chords": ["mod+j"] },
                        ],
                        "problems": [{
                            "id": "0",
                            "key": "app.Goto",
                            "problem": "an action's name is lowercase words joined by dots, as agent.next",
                        }],
                    },
                }),
                changed,
            ]
        );
    }

    #[test]
    fn shows_the_first_problems_and_counts_them_all_when_two_are_under_one_key() {
        let long = |last: char| format!("{}{last} = \"mod+k\"\n", "x".repeat(70));
        let more = (0..KEY_PROBLEMS_SHOWN)
            .map(|n| format!("zA{n} = \"mod+k\""))
            .collect::<Vec<_>>()
            .join("\n");
        let [view] = <[Value; 1]>::try_from(built(&[&format!(
            "[app]\n{}{}{more}",
            long('a'),
            long('b')
        )]))
        .unwrap();
        let shown = view["lists"]["problems"].as_array().unwrap();
        let twice = shown
            .iter()
            .filter(|row| row["key"] == "app.<a key of 71 bytes>")
            .count();
        assert_eq!(
            (&view["fields"]["problemCount"], shown.len(), twice),
            (&json!(KEY_PROBLEMS_SHOWN + 2), KEY_PROBLEMS_SHOWN, 2)
        );
    }

    /// A `keys.toml` as large as one may be: more actions than are served, each with the longest
    /// name and as many chords as it may have, and problems with the longest texts.
    fn largest() -> String {
        let mut text: String = (0..KEY_PROBLEMS_SHOWN)
            .map(|n| char::from(b'a' + u8::try_from(n).unwrap()))
            .fold(String::new(), |text, last| {
                text + &format!("'{}{last}' = 1\n", "\"".repeat(60))
            });
        text += "[app]\n";
        let mut keys = ('\u{20000}'..).map(|key| format!("\"ctrl+alt+shift+meta+{key}\""));
        for n in 0.. {
            let chords: Vec<String> = keys.by_ref().take(ACTION_CHORDS_MAX).collect();
            let line = format!("{n:0>ACTION_NAME_MAX$} = [{}]\n", chords.join(","));
            if text.len() + line.len() > usize::try_from(KEYS_FILE_MAX).unwrap() {
                break;
            }
            text += &line;
        }
        let left = usize::try_from(KEYS_FILE_MAX).unwrap() - text.len();
        text + &"#".repeat(left)
    }

    #[test]
    fn serves_the_first_200_actions_of_the_largest_file_within_the_sockets_cap_and_says_so() {
        let [view] = <[Value; 1]>::try_from(built(&[&largest()])).unwrap();
        let app = view["lists"]["app"].as_array().unwrap();
        let problems = view["lists"]["problems"].as_array().unwrap();
        assert_eq!(
            (
                app.len(),
                app[0]["chords"].as_array().map(Vec::len),
                problems.len(),
                &problems[0],
                &view["fields"]["problemCount"],
            ),
            (
                KEY_ACTIONS_MAX,
                Some(ACTION_CHORDS_MAX),
                KEY_PROBLEMS_SHOWN,
                &json!({
                    "id": "app",
                    "key": "app",
                    "problem": "only the first 200 actions, by name, are applied: 162 more aren't",
                }),
                &json!(KEY_PROBLEMS_SHOWN + 1),
            )
        );
        let bytes = view.to_string().len();
        assert!(bytes < SOCKET_CAP_BYTES, "{bytes}");
    }

    #[test]
    fn cuts_a_problems_key_to_a_rows_length_as_json_writes_it() {
        let [view] =
            <[Value; 1]>::try_from(built(&[&format!("'{}' = 1\n", "\"".repeat(60))])).unwrap();
        let key = view["lists"]["problems"][0]["key"].to_string();
        // As JSON writes it, less the quotes around it.
        assert_eq!(key.len() - 2, ROW_TEXT_MAX_BYTES, "{key}");
    }
}
