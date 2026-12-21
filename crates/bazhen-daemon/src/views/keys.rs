//! The `keys` view: the human's app key bindings, read from their file as it is now.

use bazhen_protocol::keys::KeysResponse;
use bazhen_protocol::views::{
    JsonObject, KEY_PROBLEMS_SHOWN, KeyBindingRow, KeyProblemRow, KeysFields, KeysLists, KeysView,
    ViewBody,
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
    KeysView {
        fields: KeysFields {
            problem_count: keys.problems.len() as u64,
        },
        lists: KeysLists {
            app: keys
                .app
                .iter()
                .map(|bound| KeyBindingRow {
                    id: bound.action.clone(),
                    chords: bound.chords.clone(),
                })
                .collect(),
            problems: keys
                .problems
                .iter()
                .take(KEY_PROBLEMS_SHOWN)
                .enumerate()
                .map(|(at, found)| KeyProblemRow {
                    id: at.to_string(),
                    key: row_text(&found.key),
                    problem: row_text(&found.problem),
                })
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

    use bazhen_protocol::views::{JsonObject, ViewBody};
    use bazhen_store::{Store, ViewerClass};
    use serde_json::{Value, json};

    use super::{KEY_PROBLEMS_SHOWN, ROW_TEXT_MAX_BYTES, build};
    use crate::attention::Inbox;
    use crate::keys::{KEYS_FILE, Keys};
    use crate::testing::TempDir;
    use crate::views::Inputs;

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

    #[test]
    fn cuts_a_problems_key_to_a_rows_length_as_json_writes_it() {
        let [view] =
            <[Value; 1]>::try_from(built(&[&format!("'{}' = 1\n", "\"".repeat(60))])).unwrap();
        let key = view["lists"]["problems"][0]["key"].to_string();
        // As JSON writes it, less the quotes around it.
        assert_eq!(key.len() - 2, ROW_TEXT_MAX_BYTES, "{key}");
    }
}
