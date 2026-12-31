//! The `keys` view: the human's key bindings, as they are in force now.

use bazhen_protocol::keys::KeysResponse;
use bazhen_protocol::views::{
    JsonObject, KEY_ACTIONS_MAX, KEY_CHORDS_MAX, KEY_PROBLEMS_SHOWN, KeyBindingRow, KeyProblemRow,
    KeyTextRow, KeysFields, KeysLists, KeysView, ViewBody,
};
use bazhen_store::{Reads, ViewerClass};

use super::{BuildError, Inputs, body_of};

/// How long a problem's key, and why it is one, may each be, in bytes as JSON writes them.
const ROW_TEXT_MAX_BYTES: usize = 200;

pub(super) fn build(
    _: Reads<'_>,
    inputs: &Inputs,
    _: &JsonObject,
    _: ViewerClass,
) -> Result<ViewBody, BuildError> {
    body_of(&view(&inputs.keys.current(), inputs.keys.has_keys_file()))
}

fn view(keys: &KeysResponse, keys_file_left: bool) -> KeysView {
    // First, so a file with many problems still says it.
    let capped: Vec<KeyProblemRow> = [
        past_cap("keys.app", "actions", keys.app.len(), KEY_ACTIONS_MAX),
        past_cap(
            "keys.terminal",
            "chords",
            keys.terminal.len(),
            KEY_CHORDS_MAX,
        ),
    ]
    .into_iter()
    .flatten()
    .collect();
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
            problem_count: (keys.problems.len() + capped.len()) as u64,
            keys_file_left,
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
            terminal: keys
                .terminal
                .iter()
                .take(KEY_CHORDS_MAX)
                .map(|bound| KeyTextRow {
                    id: bound.chord.clone(),
                    text: bound.text.clone(),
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

/// The problem with `table` when it has more than the `max` entries served of it.
fn past_cap(table: &str, entries: &str, has: usize, max: usize) -> Option<KeyProblemRow> {
    let past = has.checked_sub(max).filter(|past| *past > 0)?;
    Some(KeyProblemRow {
        id: table.to_owned(),
        key: table.to_owned(),
        problem: format!(
            "only the first {max} {entries}, by name, are applied: {past} more aren't"
        ),
    })
}

/// `text` cut to [`ROW_TEXT_MAX_BYTES`], as [`bazhen_store::row_text`] cuts it.
fn row_text(text: &str) -> String {
    bazhen_store::row_text(text, ROW_TEXT_MAX_BYTES)
}

#[cfg(test)]
mod tests {
    use crate::testing::Made as _;
    use std::sync::Arc;

    use bazhen_protocol::keys::{ACTION_CHORDS_MAX, ACTION_NAME_MAX, TERMINAL_TEXT_MAX};
    use bazhen_protocol::views::{JsonObject, ViewBody};
    use bazhen_store::{Store, ViewerClass};
    use serde_json::{Value, json};

    use super::{KEY_ACTIONS_MAX, KEY_CHORDS_MAX, KEY_PROBLEMS_SHOWN, ROW_TEXT_MAX_BYTES, build};
    use crate::config::parse_config;
    use crate::in_force::{InForce, Live};
    use crate::keys::{KEYS_FILE, Keys};
    use crate::testing::TempDir;
    use crate::views::{Inputs, SOCKET_CAP_BYTES};

    /// More of a file than anyone writes: enough for more of each than is served.
    const LARGE: usize = 64 * 1024;

    /// What a daemon started on `file` as its `config.toml` has in force.
    fn in_force(file: &str) -> InForce {
        let read = parse_config("/c.toml", file.as_bytes()).unwrap();
        InForce {
            keys: Arc::new(read.keys.served()),
            ..InForce::default()
        }
    }

    /// The view as built once for each of `files`, applied in turn over the last.
    fn built(files: &[&str]) -> Vec<Value> {
        let dir = TempDir::new("views-keys");
        let store = Store::open(&dir.path().join("bazhen.db")).unwrap();
        let live = Live::default();
        let inputs = Inputs {
            keys: Arc::new(Keys::new(live.clone(), Some(dir.path().to_owned()))),
            ..Inputs::bare(store.kinds())
        };
        let view = |text: &&str| {
            live.replace(in_force(text));
            shown(&store, &inputs)
        };
        files.iter().map(view).collect()
    }

    fn shown(store: &Store, inputs: &Inputs) -> Value {
        let args = JsonObject::new();
        let body: ViewBody = build(store.reads(), inputs, &args, ViewerClass::Owner).unwrap();
        serde_json::to_value(body).unwrap()
    }

    #[test]
    fn says_an_old_keys_toml_is_still_there_and_binds_nothing_of_it() {
        let dir = TempDir::new("views-keys-left");
        let store = Store::open(&dir.path().join("bazhen.db")).unwrap();
        let inputs = Inputs {
            keys: Arc::new(Keys::new(Live::default(), Some(dir.path().to_owned()))),
            ..Inputs::bare(store.kinds())
        };
        let file = dir.path().join(KEYS_FILE);
        std::fs::write(&file, "[app]\ngoto = \"mod+j\"\n").unwrap();
        let left = shown(&store, &inputs);
        std::fs::remove_file(&file).unwrap();
        let gone = shown(&store, &inputs);
        let with = |left: bool| {
            json!({
                "fields": { "problemCount": 0, "keysFileLeft": left },
                "lists": { "app": [], "terminal": [], "problems": [] },
            })
        };
        assert_eq!([left, gone], [with(true), with(false)]);
    }

    #[test]
    fn shows_the_files_app_and_terminal_keys_and_problems_as_it_changes() {
        let views = built(&[
            "[keys.app]\ngoto = \"Mod+J\"\n\"fleet.toggle\" = false\nGoto = \"mod+x\"\n[keys.terminal]\n\"Shift+Ctrl+a\" = \"\\u001bx\"\n\"meta+.\" = false\n\"hyper+a\" = \"x\"\n",
            "[keys.app]\ngoto = \"mod+p\"\n",
        ]);
        let changed = json!({
            "fields": { "problemCount": 0, "keysFileLeft": false },
            "lists": {
                "app": [{ "id": "goto", "chords": ["mod+p"] }],
                "terminal": [],
                "problems": [],
            },
        });
        assert_eq!(
            views,
            [
                json!({
                    "fields": { "problemCount": 2, "keysFileLeft": false },
                    "lists": {
                        "app": [
                            { "id": "fleet.toggle", "chords": [] },
                            { "id": "goto", "chords": ["mod+j"] },
                        ],
                        "terminal": [
                            { "id": "ctrl+shift+a", "text": "\u{1b}x" },
                            { "id": "meta+.", "text": null },
                        ],
                        "problems": [
                            {
                                "id": "0",
                                "key": "keys.app.Goto",
                                "problem": "an action's name is lowercase words joined by dots, as agent.next",
                            },
                            {
                                "id": "1",
                                "key": "keys.terminal.\"hyper+a\"",
                                "problem": "\"hyper\" isn't a modifier",
                            },
                        ],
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
            "[keys.app]\n{}{}{more}",
            long('a'),
            long('b')
        )]))
        .unwrap();
        let shown = view["lists"]["problems"].as_array().unwrap();
        let twice = shown
            .iter()
            .filter(|row| row["key"] == "keys.app.<a key of 71 bytes>")
            .count();
        assert_eq!(
            (&view["fields"]["problemCount"], shown.len(), twice),
            (&json!(KEY_PROBLEMS_SHOWN + 2), KEY_PROBLEMS_SHOWN, 2)
        );
    }

    /// A large file: more actions than are served, each with the longest name and as many chords as
    /// it may have, and problems with the longest texts.
    fn largest() -> String {
        let mut text: String = (0..KEY_PROBLEMS_SHOWN)
            .map(|n| char::from(b'a' + u8::try_from(n).unwrap()))
            .fold("[keys]\n".to_owned(), |text, last| {
                text + &format!("'{}{last}' = 1\n", "\"".repeat(60))
            });
        text += "[keys.app]\n";
        let mut keys = ('\u{20000}'..).map(|key| format!("\"ctrl+alt+shift+meta+{key}\""));
        for n in 0.. {
            let chords: Vec<String> = keys.by_ref().take(ACTION_CHORDS_MAX).collect();
            let line = format!("{n:0>ACTION_NAME_MAX$} = [{}]\n", chords.join(","));
            if text.len() + line.len() > LARGE {
                break;
            }
            text += &line;
        }
        let left = LARGE - text.len();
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
                    "id": "keys.app",
                    "key": "keys.app",
                    "problem": "only the first 200 actions, by name, are applied: 162 more aren't",
                }),
                &json!(KEY_PROBLEMS_SHOWN + 1),
            )
        );
        let bytes = view.to_string().len();
        assert!(bytes < SOCKET_CAP_BYTES, "{bytes}");
    }

    /// As many terminal chords as a large file holds, each sending Esc `length` times, which TOML
    /// writes in two bytes and JSON in six.
    fn chords(length: usize) -> String {
        let mut text = "[keys.terminal]\n".to_owned();
        for key in '\u{20000}'.. {
            let line = format!("\"{key}\" = \"{}\"\n", "\\e".repeat(length));
            if text.len() + line.len() > LARGE {
                break;
            }
            text += &line;
        }
        text
    }

    #[test]
    fn serves_the_first_200_chords_within_the_sockets_cap_and_says_how_many_it_left_out() {
        let [many, long] =
            <[Value; 2]>::try_from(built(&[&chords(1), &chords(TERMINAL_TEXT_MAX)])).unwrap();
        let terminal = many["lists"]["terminal"].as_array().unwrap();
        let written = chords(1).lines().count() - 1;
        assert_eq!(
            (
                terminal.len(),
                terminal.first(),
                &many["lists"]["problems"],
                &many["fields"]["problemCount"]
            ),
            (
                KEY_CHORDS_MAX,
                Some(&json!({ "id": "\u{20000}", "text": "\u{1b}" })),
                &json!([{
                    "id": "keys.terminal",
                    "key": "keys.terminal",
                    "problem": format!(
                        "only the first 200 chords, by name, are applied: {} more aren't",
                        written - KEY_CHORDS_MAX
                    ),
                }]),
                &json!(1),
            )
        );
        assert!(long["lists"]["terminal"].as_array().unwrap().len() > 100);
        for view in [many, long] {
            let bytes = view.to_string().len();
            assert!(bytes < SOCKET_CAP_BYTES, "{bytes}");
        }
    }

    #[test]
    fn cuts_a_problems_key_to_a_rows_length_as_json_writes_it() {
        let [view] =
            <[Value; 1]>::try_from(built(&[&format!("[keys]\n'x{}' = 1\n", "\"".repeat(60))]))
                .unwrap();
        let key = view["lists"]["problems"][0]["key"].to_string();
        // As JSON writes it, less the quotes around it.
        assert_eq!(key.len() - 2, ROW_TEXT_MAX_BYTES, "{key}");
    }
}
