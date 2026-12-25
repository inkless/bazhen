//! The user's key bindings, `[keys]` in `config.toml`: `[keys.app]` binds the app's actions and
//! `[keys.terminal]` what a chord sends to a terminal's program. Nothing in it stops the daemon: at a
//! start an entry that can't be used is skipped and named in a problem, while an apply refuses the
//! whole file for one, as for any mistake. A problem names a key, never what it holds: a terminal's
//! text is what the user wrote for it to send.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use bazhen_protocol::keys::{
    ACTION_CHORDS_MAX, ACTION_NAME_MAX, AppKey, Chords, KeysProblem, KeysResponse,
    TERMINAL_TEXT_MAX, TerminalKey, action_name, canonical_chord, chord_press,
};
use toml::de::{DeTable, DeValue};

use crate::config::is_there;
use crate::in_force::Live;

/// The section's name in `config.toml`.
pub(crate) const KEYS: &str = "keys";

/// Its tables, by their paths.
const APP: &str = "keys.app";
const TERMINAL: &str = "keys.terminal";

/// The file in the config directory that held the bindings before, which isn't read any more.
pub const KEYS_FILE: &str = "keys.toml";

/// What a person who still has a [`KEYS_FILE`] does with it.
pub(crate) const MOVE_THE_FILE: &str = "keys.toml isn't read any more. Move its tables to [keys] in config.toml, for example [terminal] to [keys.terminal].";

/// The longest key shown in a problem, in bytes; a longer one is named by its length.
const SHOWN_KEY_MAX: usize = 64;

/// The bindings in force, and whether the file they were in before is still there.
#[derive(Debug, Default)]
pub(crate) struct Keys {
    live: Live,
    /// The config directory, or none for a daemon given none.
    config: Option<PathBuf>,
}

impl Keys {
    pub(crate) fn new(live: Live, config: Option<PathBuf>) -> Self {
        // A problem names an entry by its key, which is the human's writing: the log says only how
        // many, and the page shows which.
        let problems = live.now().keys.problems.len();
        if problems > 0 {
            tracing::warn!(
                "bazhen: [{KEYS}] in config.toml: {problems} problems, which the page shows"
            );
        }
        Self { live, config }
    }

    pub(crate) fn current(&self) -> Arc<KeysResponse> {
        Arc::clone(&self.live.now().keys)
    }

    /// Whether there is still a [`KEYS_FILE`], which isn't read.
    pub(crate) fn has_keys_file(&self) -> bool {
        let config = self.config.as_ref();
        config.is_some_and(|config| is_there(&config.join(KEYS_FILE)))
    }
}

/// What `[keys]` binds, and each entry that can't be used.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReadKeys {
    app: Vec<AppKey>,
    terminal: Vec<TerminalKey>,
    pub(crate) problems: Vec<Problem>,
}

/// An entry that can't be used, and why.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{key}: {why}")]
pub(crate) struct Problem {
    key: String,
    why: String,
    /// The table it is in, by its path: the key itself may be anything the user wrote.
    pub(crate) setting: &'static str,
    /// Where in the file it starts, in bytes.
    pub(crate) at: usize,
}

impl ReadKeys {
    /// The bindings as they are served, each problem without its place.
    pub fn served(&self) -> KeysResponse {
        KeysResponse {
            app: self.app.clone(),
            terminal: self.terminal.clone(),
            problems: self
                .problems
                .iter()
                .map(|Problem { key, why, .. }| KeysProblem {
                    key: key.clone(),
                    problem: why.clone(),
                })
                .collect(),
        }
    }
}

/// The bindings `section`, the value of `[keys]` that starts `at` this byte, holds, each entry that
/// can't be used skipped and named.
pub(crate) fn read_keys(section: &DeValue<'_>, at: usize) -> ReadKeys {
    let mut read = ReadKeys::default();
    let problem = |key: String, at: usize, why: String| Problem {
        key,
        why,
        setting: KEYS,
        at,
    };
    let a_table = || format!("it is a table: write [{APP}] or [{TERMINAL}]");
    let DeValue::Table(tables) = section else {
        read.problems = vec![problem(KEYS.to_owned(), at, a_table())];
        return read;
    };
    for (name, value) in tables {
        let (name, at) = (name.get_ref().as_ref(), name.span().start);
        match (name, value.get_ref()) {
            ("app", DeValue::Table(entries)) => read.app = app_keys(entries, &mut read.problems),
            ("terminal", DeValue::Table(entries)) => {
                read.terminal = terminal_keys(entries, &mut read.problems);
            }
            _ => {
                let why = if matches!(name, "app" | "terminal") {
                    a_table()
                } else {
                    format!("[{KEYS}] holds only [{APP}] and [{TERMINAL}]")
                };
                read.problems
                    .push(problem(shown(Some(KEYS), name), at, why));
            }
        }
    }
    read
}

fn app_keys(entries: &DeTable<'_>, problems: &mut Vec<Problem>) -> Vec<AppKey> {
    let mut flat = Vec::new();
    app_entries("", entries, &mut flat);
    let mut named: BTreeMap<String, usize> = BTreeMap::new();
    for (name, _, _) in &flat {
        *named.entry(name.clone()).or_default() += 1;
    }
    let problem = |name: &str, at: usize, why: String| Problem {
        key: shown(Some(APP), name),
        why,
        setting: APP,
        at,
    };
    let mut bound: BTreeMap<String, (usize, Vec<String>)> = BTreeMap::new();
    for (name, at, value) in flat {
        let chords = action_name(&name).and_then(|()| {
            if named.get(&name).is_some_and(|n| *n > 1) {
                return Err(format!("another key here names the same action, {name}"));
            }
            app_chords(value)
        });
        match chords {
            Ok(chords) => {
                bound.insert(name, (at, chords));
            }
            Err(why) => problems.push(problem(&name, at, why)),
        }
    }
    let shared = colliding(&bound);
    bound
        .into_iter()
        .filter_map(|(action, (at, chords))| match shared.get(&action) {
            Some(why) => {
                problems.push(problem(&action, at, why.clone()));
                None
            }
            None => Some(AppKey { action, chords }),
        })
        .collect()
}

/// Why each action that shares a press with another's, on Apple's platforms or elsewhere, can't
/// be used: one file serves every device, so a press two actions meet at on any is neither's.
fn colliding(bound: &BTreeMap<String, (usize, Vec<String>)>) -> BTreeMap<String, String> {
    let [off, on] = [false, true].map(|apple| meeting(bound, apple));
    let actions: std::collections::BTreeSet<&str> = off.keys().chain(on.keys()).copied().collect();
    actions
        .into_iter()
        .filter_map(|action| {
            let (chord, other, theirs, press) = off.get(action).or_else(|| on.get(action))?;
            let platform = match (off.get(action), on.get(action)) {
                (Some(off), Some(on)) if off == on => "on every platform",
                (Some(_), _) => "off Apple's platforms",
                (None, _) => "on Apple's platforms",
            };
            let problem = if chord == theirs {
                format!("{chord} is bound to {other} too")
            } else if chord == press || theirs == press {
                format!("{chord} is {theirs} {platform}, bound to {other}")
            } else {
                format!("{chord} is {press} {platform}, as {theirs} is, bound to {other}")
            };
            Some((action.to_owned(), problem))
        })
        .collect()
}

/// For each action one of whose chords another action's meets on Apple's platforms or elsewhere,
/// the first such: its chord, the other action, that one's chord, and the press they share.
fn meeting(
    bound: &BTreeMap<String, (usize, Vec<String>)>,
    apple: bool,
) -> BTreeMap<&str, (&str, &str, &str, String)> {
    let mut by_press: BTreeMap<String, Vec<(&str, &str)>> = BTreeMap::new();
    for (action, (_, chords)) in bound {
        for chord in chords {
            by_press
                .entry(chord_press(chord, apple))
                .or_default()
                .push((action, chord));
        }
    }
    let mut met = BTreeMap::new();
    for (press, held) in by_press {
        for (action, chord) in &held {
            if let Some((other, theirs)) = held.iter().find(|(a, _)| a != action) {
                met.entry(*action)
                    .or_insert_with(|| (*chord, *other, *theirs, press.clone()));
            }
        }
    }
    met
}

/// `[keys.app]`'s entries by their whole names, each with where it starts, in the file's order. A table there is never an action's
/// chords, so it is the start of its actions' names: `shell.new = "mod+t"` writes `shell` as one.
/// One whose name is already over an action's cap isn't opened, so the names stay short.
fn app_entries<'t>(
    prefix: &str,
    table: &'t DeTable<'_>,
    flat: &mut Vec<(String, usize, &'t DeValue<'t>)>,
) {
    for (name, value) in table {
        let (name, at) = (format!("{prefix}{}", name.get_ref()), name.span().start);
        match value.get_ref() {
            DeValue::Table(inner) if name.len() <= ACTION_NAME_MAX => {
                app_entries(&format!("{name}."), inner, flat);
            }
            value => flat.push((name, at, value)),
        }
    }
}

/// An action's chords, canonical and each once, or why they can't be used.
fn app_chords(value: &DeValue<'_>) -> Result<Vec<String>, String> {
    let written: Vec<&str> = match value {
        DeValue::Boolean(false) => Vec::new(),
        DeValue::String(chord) => vec![chord.as_ref()],
        DeValue::Array(items) => items
            .iter()
            .map(|item| match item.get_ref() {
                DeValue::String(chord) => Ok(chord.as_ref()),
                _ => Err("each of its chords is a string".to_owned()),
            })
            .collect::<Result<_, _>>()?,
        _ => {
            return Err("an action takes a chord, a list of chords, or false to unbind".to_owned());
        }
    };
    if written.len() > ACTION_CHORDS_MAX {
        return Err(format!(
            "an action takes at most {ACTION_CHORDS_MAX} chords"
        ));
    }
    let mut chords = Vec::new();
    for chord in written {
        let chord = canonical_chord(chord, Chords::App)?;
        if !chords.contains(&chord) {
            chords.push(chord);
        }
    }
    Ok(chords)
}

fn terminal_keys(entries: &DeTable<'_>, problems: &mut Vec<Problem>) -> Vec<TerminalKey> {
    let problem = |written: &str, at: usize, why: String| Problem {
        key: shown(Some(TERMINAL), written),
        why,
        setting: TERMINAL,
        at,
    };
    // Each text with the problem it has if another key is the same chord.
    let mut bound: BTreeMap<String, Vec<(Problem, Option<String>)>> = BTreeMap::new();
    for (chord, value) in entries {
        let (written, at) = (chord.get_ref().as_ref(), chord.span().start);
        let checked = canonical_chord(written, Chords::Terminal)
            .and_then(|chord| terminal_text(value.get_ref()).map(|text| (chord, text)));
        match checked {
            Ok((chord, text)) => {
                let twice = format!("another key here is the same chord, {chord}");
                let twice = problem(written, at, twice);
                bound.entry(chord).or_default().push((twice, text));
            }
            Err(why) => problems.push(problem(written, at, why)),
        }
    }
    let mut keys = Vec::new();
    for (chord, mut written) in bound {
        if written.len() == 1
            && let Some((_, text)) = written.pop()
        {
            keys.push(TerminalKey { chord, text });
            continue;
        }
        problems.extend(written.into_iter().map(|(twice, _)| twice));
    }
    keys
}

/// What a terminal chord sends, `None` to unbind it, or why it can't be used.
fn terminal_text(value: &DeValue<'_>) -> Result<Option<String>, String> {
    match value {
        DeValue::Boolean(false) => Ok(None),
        DeValue::String(text) if text.is_empty() => {
            Err("an empty text sends nothing: write false to unbind the chord".to_owned())
        }
        DeValue::String(text) if text.len() > TERMINAL_TEXT_MAX => {
            Err(format!("its text is over {TERMINAL_TEXT_MAX} bytes"))
        }
        DeValue::String(text) => Ok(Some(text.as_ref().to_owned())),
        _ => Err("a chord takes the text it sends, or false to unbind it".to_owned()),
    }
}

/// `table.name` as a problem shows it: quoted unless it is a bare TOML key, and by its length
/// when it is long.
fn shown(table: Option<&str>, name: &str) -> String {
    let name = if name.len() > SHOWN_KEY_MAX {
        format!("<a key of {} bytes>", name.len())
    } else if !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        name.to_owned()
    } else {
        serde_json::Value::from(name).to_string()
    };
    table.map_or_else(|| name.clone(), |table| format!("{table}.{name}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{mistakes, parse_config};
    use crate::in_force::InForce;
    use crate::shells::tests::Said;

    /// What a daemon started on `file` as its `config.toml` serves.
    fn parse_keys(file: &[u8]) -> KeysResponse {
        parse_config("/c.toml", file).unwrap().keys.served()
    }

    fn problems(response: &KeysResponse) -> Vec<(&str, &str)> {
        response
            .problems
            .iter()
            .map(|p| (p.key.as_str(), p.problem.as_str()))
            .collect()
    }

    fn terminal(response: &KeysResponse) -> Vec<(&str, Option<&str>)> {
        response
            .terminal
            .iter()
            .map(|k| (k.chord.as_str(), k.text.as_deref()))
            .collect()
    }

    fn app(response: &KeysResponse) -> Vec<(&str, Vec<&str>)> {
        response
            .app
            .iter()
            .map(|k| {
                (
                    k.action.as_str(),
                    k.chords.iter().map(String::as_str).collect(),
                )
            })
            .collect()
    }

    #[test]
    fn reads_each_table_canonical() {
        let read = parse_keys(
            br#"
            [keys.app]
            goto = "Mod+K"
            "shell.new" = ["mod+t", "ctrl+shift+`", "MOD+T"]
            needs-you = false

            [keys.terminal]
            "Shift+Enter" = "\u001b\r"
            "meta+." = false
            "#,
        );
        assert_eq!(problems(&read), []);
        assert_eq!(
            app(&read),
            [
                ("goto", vec!["mod+k"]),
                ("needs-you", vec![]),
                ("shell.new", vec!["mod+t", "ctrl+shift+`"]),
            ]
        );
        assert_eq!(
            terminal(&read),
            [("meta+.", None), ("shift+enter", Some("\u{1b}\r"))]
        );
    }

    #[test]
    fn an_empty_file_binds_nothing_and_has_no_problem() {
        assert_eq!(parse_keys(b""), KeysResponse::default());
    }

    #[test]
    fn a_section_that_isnt_a_table_or_a_table_that_isnt_one_binds_nothing_and_says_so() {
        let a_table = "it is a table: write [keys.app] or [keys.terminal]";
        for (file, key) in [
            ("keys = \"s3cret\"\n", "keys"),
            ("[[keys]]\napp = 1\n", "keys"),
            ("[keys]\nterminal = \"s3cret\"\n", "keys.terminal"),
        ] {
            let read = parse_keys(file.as_bytes());
            assert_eq!(problems(&read), [(key, a_table)], "{file}");
            assert_eq!((app(&read), terminal(&read)), (vec![], vec![]), "{file}");
        }
    }

    #[test]
    fn skips_only_the_entry_that_cant_be_used_and_names_it() {
        let cases: [(&str, &str, &str, &str); 9] = [
            (
                "app",
                "Goto = \"mod+k\"",
                "keys.app.Goto",
                "an action's name is lowercase words joined by dots, as agent.next",
            ),
            (
                "app",
                "goto = \"cmd+k\"",
                "keys.app.goto",
                "\"cmd\" isn't a modifier",
            ),
            (
                "app",
                "goto = true",
                "keys.app.goto",
                "an action takes a chord, a list of chords, or false to unbind",
            ),
            (
                "app",
                "goto = [\"a\", \"b\", \"c\", \"d\", \"e\"]",
                "keys.app.goto",
                "an action takes at most 4 chords",
            ),
            (
                "app",
                "goto = [1]",
                "keys.app.goto",
                "each of its chords is a string",
            ),
            (
                "terminal",
                "\"mod+k\" = \"x\"",
                "keys.terminal.\"mod+k\"",
                "mod is for app keys; a terminal chord names ctrl or meta",
            ),
            (
                "terminal",
                "\"ctrl+a\" = 1",
                "keys.terminal.\"ctrl+a\"",
                "a chord takes the text it sends, or false to unbind it",
            ),
            (
                "terminal",
                "\"ctrl+a\" = \"\"",
                "keys.terminal.\"ctrl+a\"",
                "an empty text sends nothing: write false to unbind the chord",
            ),
            (
                "",
                "[keys.other]\na = 1",
                "keys.other",
                "[keys] holds only [keys.app] and [keys.terminal]",
            ),
        ];
        let file = |table: &str, line: &str, fixed: &str| {
            let at = |here: &str| if table == here { line } else { "" };
            format!(
                "[keys.app]\ntasks = \"mod+o\"\n{}\n[keys.terminal]\n\"ctrl+b\" = \"y\"\n{}\n{}\n",
                at("app"),
                at("terminal"),
                if table.is_empty() { fixed } else { "" },
            )
        };
        for (table, line, key, problem) in cases {
            let read = parse_keys(file(table, line, line).as_bytes());
            assert_eq!(problems(&read), [(key, problem)], "{line}");
            assert_eq!(app(&read), [("tasks", vec!["mod+o"])], "{line}");
            assert_eq!(terminal(&read), [("ctrl+b", Some("y"))], "{line}");
        }
        // Control: with each entry fixed, the file reads clean, so each problem above is its own.
        for (table, line) in [
            (
                "app",
                "goto = [\"mod+k\", \"ctrl+k\", \"alt+k\", \"meta+k\"]",
            ),
            ("terminal", "\"ctrl+a\" = \"x\""),
            ("terminal", "\"ctrl+a\" = false"),
        ] {
            assert_eq!(
                problems(&parse_keys(file(table, line, "").as_bytes())),
                [],
                "{line}"
            );
        }
    }

    #[test]
    fn a_terminal_text_past_its_cap_is_refused_whole_and_one_at_it_is_taken() {
        let at = "x".repeat(TERMINAL_TEXT_MAX);
        let read = parse_keys(format!("[keys.terminal]\n\"ctrl+a\" = \"{at}\"\n").as_bytes());
        assert_eq!(terminal(&read), [("ctrl+a", Some(at.as_str()))]);
        let read = parse_keys(format!("[keys.terminal]\n\"ctrl+a\" = \"{at}x\"\n").as_bytes());
        assert_eq!(terminal(&read), []);
        assert_eq!(
            problems(&read),
            [("keys.terminal.\"ctrl+a\"", "its text is over 256 bytes")]
        );
    }

    #[test]
    fn two_keys_for_one_chord_are_both_skipped() {
        let read = parse_keys(
            b"[keys.app]\ngoto = \"mod+k\"\ntasks = [\"mod+o\", \"Mod+K\"]\nshortcuts = \"mod+/\"\n\
              [keys.terminal]\n\"shift+enter\" = \"a\"\n\"Shift+Enter\" = \"b\"\n\"ctrl+a\" = \"c\"\n",
        );
        assert_eq!(app(&read), [("shortcuts", vec!["mod+/"])]);
        assert_eq!(terminal(&read), [("ctrl+a", Some("c"))]);
        assert_eq!(
            problems(&read),
            [
                ("keys.app.goto", "mod+k is bound to tasks too"),
                ("keys.app.tasks", "mod+k is bound to goto too"),
                (
                    "keys.terminal.\"Shift+Enter\"",
                    "another key here is the same chord, shift+enter"
                ),
                (
                    "keys.terminal.\"shift+enter\"",
                    "another key here is the same chord, shift+enter"
                ),
            ]
        );
    }

    #[test]
    fn two_actions_on_the_same_keys_on_either_platform_are_both_skipped_and_named() {
        let read = parse_keys(
            br#"
            [keys.app]
            goto = "mod+k"
            tasks = "ctrl+shift+k"
            agent.previous = "mod+j"
            agent.next = "meta+j"
            shell.new = ["mod+t", "ctrl+shift+t", "meta+t"]
            shortcuts = "mod+/"
            "#,
        );
        assert_eq!(
            app(&read),
            [
                ("shell.new", vec!["mod+t", "ctrl+shift+t", "meta+t"]),
                ("shortcuts", vec!["mod+/"]),
            ]
        );
        assert_eq!(
            problems(&read),
            [
                (
                    "keys.app.\"agent.next\"",
                    "meta+j is mod+j on Apple's platforms, bound to agent.previous"
                ),
                (
                    "keys.app.\"agent.previous\"",
                    "mod+j is meta+j on Apple's platforms, bound to agent.next"
                ),
                (
                    "keys.app.goto",
                    "mod+k is ctrl+shift+k off Apple's platforms, bound to tasks"
                ),
                (
                    "keys.app.tasks",
                    "ctrl+shift+k is mod+k off Apple's platforms, bound to goto"
                ),
            ]
        );
    }

    #[test]
    fn two_actions_on_one_press_by_different_names_are_both_skipped_and_named() {
        let cases = [
            (
                "mod+/",
                "ctrl+shift+?",
                "mod+/ is ctrl+shift+/ off Apple's platforms, as ctrl+shift+? is, bound to tasks",
                "ctrl+shift+? is ctrl+shift+/ off Apple's platforms, as mod+/ is, bound to goto",
            ),
            (
                "alt+k",
                "alt+˚",
                "alt+k is alt+˚ on Apple's platforms, bound to tasks",
                "alt+˚ is alt+k on Apple's platforms, bound to goto",
            ),
            (
                "?",
                "shift+?",
                "? is shift+? on every platform, bound to tasks",
                "shift+? is ? on every platform, bound to goto",
            ),
            (
                "ctrl+shift+1",
                "ctrl+shift+!",
                "ctrl+shift+1 is ctrl+shift+! on every platform, bound to tasks",
                "ctrl+shift+! is ctrl+shift+1 on every platform, bound to goto",
            ),
            (
                "alt+shift+?",
                "alt+shift+/",
                "alt+shift+? is alt+shift+/ off Apple's platforms, bound to tasks",
                "alt+shift+/ is alt+shift+? off Apple's platforms, bound to goto",
            ),
        ];
        for (ours, theirs, our_problem, their_problem) in cases {
            let read = parse_keys(
                format!("[keys.app]\ngoto = \"{ours}\"\ntasks = \"{theirs}\"\n").as_bytes(),
            );
            assert_eq!(app(&read), [], "{ours} {theirs}");
            assert_eq!(
                problems(&read),
                [
                    ("keys.app.goto", our_problem),
                    ("keys.app.tasks", their_problem)
                ],
            );
        }
    }

    /// Pairs a press apart, as the page matches them: a chord that doesn't hold what typing its
    /// character needs isn't the press that types it, and Shift counts beside a cased key.
    #[test]
    fn two_actions_a_press_apart_are_both_bound() {
        for (ours, theirs) in [
            ("?", "shift+/"),
            ("ctrl+?", "ctrl+shift+/"),
            ("ctrl+?", "ctrl+/"),
            ("˚", "alt+k"),
            ("˚", "k"),
            ("mod+˙", "mod+alt+h"),
            ("alt+˙", "alt+k"),
            ("alt+shift+˚", "alt+shift+k"),
            ("alt+shift+?", "alt+shift+¿"),
            ("mod+å", "mod+alt+a"),
            ("mod+ø", "mod+alt+o"),
            ("mod+ß", "mod+alt+s"),
            ("k", "shift+k"),
            ("space", "shift+space"),
            ("alt+space", "alt+\u{a0}"),
        ] {
            let read = parse_keys(
                format!("[keys.app]\ngoto = \"{ours}\"\ntasks = \"{theirs}\"\n").as_bytes(),
            );
            assert_eq!(problems(&read), [], "{ours} {theirs}");
            assert_eq!(app(&read).len(), 2, "{ours} {theirs}");
        }
    }

    #[test]
    fn mod_beside_shift_is_skipped_and_named() {
        let read = parse_keys(
            b"[keys.app]
needs-you = \"mod+shift+i\"\ngoto = \"mod+k\"\n",
        );
        assert_eq!(app(&read), [("goto", vec!["mod+k"])]);
        assert_eq!(
            problems(&read),
            [(
                "keys.app.needs-you",
                "mod is ⌘ on Apple's platforms and Ctrl+Shift elsewhere, so it takes no ctrl, \
                 shift or meta beside it: write the keys out, as meta+shift+p"
            )]
        );
    }

    /// Modifiers as a chord may write them, and keys, so two drawn chords often meet, by name or
    /// only by press.
    const WRITTEN: [&str; 6] = ["mod", "ctrl", "alt", "shift", "meta", "MOD"];
    const KEYS: [&str; 9] = ["k", "K", "enter", "/", "?", "1", "!", "˚", "¿"];

    fn written_chord() -> impl proptest::strategy::Strategy<Value = String> {
        use proptest::strategy::Strategy as _;
        (
            proptest::collection::vec(proptest::sample::select(&WRITTEN[..]), 0..3),
            proptest::sample::select(&KEYS[..]),
        )
            .prop_map(|(held, key)| held.into_iter().chain([key]).collect::<Vec<_>>().join("+"))
    }

    proptest::proptest! {
        #[test]
        fn two_actions_are_skipped_exactly_when_their_keys_meet_and_named_where(
            a in written_chord(),
            b in written_chord(),
        ) {
            let (Ok(ca), Ok(cb)) = (
                canonical_chord(&a, Chords::App),
                canonical_chord(&b, Chords::App),
            ) else {
                return Ok(());
            };
            let read = parse_keys(format!("[keys.app]\ngoto = \"{a}\"\ntasks = \"{b}\"\n").as_bytes());
            let meet = |apple| chord_press(&ca, apple) == chord_press(&cb, apple);
            if !meet(false) && !meet(true) {
                proptest::prop_assert_eq!(read.app.len(), 2, "{:?} {:?}", a, b);
                proptest::prop_assert!(read.problems.is_empty());
                return Ok(());
            }
            proptest::prop_assert!(read.app.is_empty(), "{:?} {:?}", a, b);
            let said = problems(&read);
            let named = if ca == cb {
                " too"
            } else if meet(false) && meet(true) {
                " on every platform, "
            } else if meet(false) {
                " off Apple's platforms, "
            } else {
                " on Apple's platforms, "
            };
            proptest::prop_assert_eq!(said.len(), 2);
            for (_, problem) in said {
                proptest::prop_assert!(problem.contains(named), "{:?} {:?}: {}", a, b, problem);
            }
        }
    }

    #[test]
    fn no_problem_holds_what_a_terminal_chord_sends() {
        let bad = [
            "[keys.terminal]\n\"cmd+a\" = \"s3cret\"",
            "[keys.terminal]\n\"ctrl+a\" = \"s3cret\"\n\"Ctrl+A\" = \"s3cret\"",
            &format!(
                "[keys.terminal]\n\"ctrl+a\" = \"s3cret{}\"",
                "x".repeat(TERMINAL_TEXT_MAX)
            ),
            "[keys.terminal]\n\"ctrl+a\" = \"s3cret",
            "[keys.terminal]\n\"ctrl+a\" = \"s3cret\\q\"",
            "keys.terminal = \"s3cret\"",
        ];
        for file in bad {
            let found = mistakes(file.as_bytes(), &|_| None);
            assert!(!found.is_empty(), "{file}");
            let shown = format!("{found:?}");
            assert!(!shown.contains("s3cret"), "{file}: {shown}");
        }
        // Control: a key is shown, so a value in one would be.
        let read = parse_keys(b"[keys.app]\n\"s3cret!\" = \"mod+k\"\n");
        assert!(format!("{:?}", read.problems).contains("s3cret"));
    }

    #[test]
    fn serves_an_action_of_any_name_of_the_form_for_the_app_to_judge() {
        let read = parse_keys(b"[keys.app]\n\"pr.open\" = \"mod+p\"\n");
        assert_eq!(app(&read), [("pr.open", vec!["mod+p"])]);
        assert_eq!(problems(&read), []);
    }

    #[test]
    fn a_long_key_is_named_by_its_length() {
        let name = "x".repeat(SHOWN_KEY_MAX + 1);
        let read = parse_keys(format!("[keys.app]\n{name} = \"mod+k\"\n").as_bytes());
        assert_eq!(
            problems(&read),
            [(
                "keys.app.<a key of 65 bytes>",
                "an action's name is at most 64 bytes"
            )]
        );
    }

    #[test]
    fn logs_how_many_entries_were_skipped_but_never_their_keys() {
        let read = parse_keys(
            b"[keys.terminal]\n\"echo a+b\\r\" = \"x\"\n[keys.app]\n\"run.k3y!\" = \"mod+k\"\n",
        );
        let live = Live::new(InForce {
            keys: Arc::new(read.clone()),
            ..InForce::default()
        });
        let said = Said::default();
        {
            let _logging = said.logging();
            Keys::new(live, None);
        }
        let logged = said.text();
        assert!(
            logged.contains("2 problems, which the page shows"),
            "{logged}"
        );
        for key in ["echo a", "run.k3y"] {
            assert!(!logged.contains(key), "{key}: {logged}");
        }
        // Control: the problems do name both keys, which a log of them would have shown.
        let named = format!("{:?}", read.problems);
        assert!(
            named.contains("echo a+b") && named.contains("run.k3y!"),
            "{named}"
        );
    }

    #[test]
    fn skips_every_entry_that_names_an_action_another_names_too() {
        let read = parse_keys(
            b"[keys.app]\n\"shell.new\" = \"mod+t\"\nshell.new = \"mod+n\"\ngoto = \"mod+k\"\n[keys.app.agent]\nlast = \"mod+l\"\n",
        );
        assert_eq!(
            app(&read),
            [("agent.last", vec!["mod+l"]), ("goto", vec!["mod+k"])]
        );
        assert_eq!(
            problems(&read),
            [
                (
                    "keys.app.\"shell.new\"",
                    "another key here names the same action, shell.new"
                ),
                (
                    "keys.app.\"shell.new\"",
                    "another key here names the same action, shell.new"
                ),
            ]
        );
    }

    #[test]
    fn reads_a_table_under_app_as_the_start_of_its_actions_names() {
        let read = parse_keys(
            b"[keys.app]\nshell.new = \"mod+t\"\nshell.next = [\"mod+]\"]\n[keys.app.agent]\nlast = false\n",
        );
        assert_eq!(
            app(&read),
            [
                ("agent.last", vec![]),
                ("shell.new", vec!["mod+t"]),
                ("shell.next", vec!["mod+]"]),
            ]
        );
        assert_eq!(problems(&read), []);
        let deep = format!("[keys.app]\n{}.b = \"mod+b\"\n", ["a"; 40].join("."));
        let read = parse_keys(deep.as_bytes());
        assert_eq!(app(&read), []);
        assert_eq!(
            problems(&read),
            [(
                "keys.app.<a key of 65 bytes>",
                "an action's name is at most 64 bytes"
            )]
        );
    }
}
