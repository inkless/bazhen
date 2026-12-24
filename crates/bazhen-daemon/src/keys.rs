//! The user's key bindings, from `keys.toml` in the config directory, read again whenever the
//! file's modification time or size changes, so an edit takes effect at the next read without a
//! restart. Nothing in it stops the daemon: a file that can't be read binds nothing, an entry that
//! can't be used is skipped, and each is named in a problem. A problem names a key, never what it
//! holds: a terminal's text is what the user wrote for it to send.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::UNIX_EPOCH;

use bazhen_client::{Unread, errno_name, read_regular};
use bazhen_protocol::keys::{
    ACTION_CHORDS_MAX, ACTION_NAME_MAX, AppKey, Chords, KeysProblem, KeysResponse,
    TERMINAL_TEXT_MAX, TerminalKey, action_name, canonical_chord, chord_press,
};
use toml::de::{DeTable, DeValue};

/// The file's name in the config directory, which problems name it by.
pub(crate) const KEYS_FILE: &str = "keys.toml";

/// The largest `keys.toml` read, in bytes; a larger one is refused whole.
pub(crate) const KEYS_FILE_MAX: u64 = 64 * 1024;

/// The longest key shown in a problem, in bytes; a longer one is named by its length.
const SHOWN_KEY_MAX: usize = 64;

#[derive(Debug)]
pub(crate) struct Keys {
    /// The user's file, or none for a daemon given no config directory.
    file: Option<PathBuf>,
    /// The file's signature at the last read, and what it read.
    last: Mutex<Option<(String, Arc<KeysResponse>)>>,
    /// How many times the file was read.
    #[cfg(test)]
    pub(crate) reads: std::sync::atomic::AtomicUsize,
}

impl Keys {
    pub(crate) fn new(file: Option<PathBuf>) -> Self {
        Self {
            file,
            last: Mutex::new(None),
            #[cfg(test)]
            reads: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    /// The bindings now, read again if the file changed since the last read.
    pub(crate) fn current(&self) -> Arc<KeysResponse> {
        let Some(file) = self.file.as_deref() else {
            return Arc::default();
        };
        let signature = match std::fs::metadata(file) {
            Ok(meta) => {
                let modified = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_nanos());
                format!("{modified}:{}", meta.len())
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => "gone".to_owned(),
            Err(err) => format!("error:{}", errno_name(&err)),
        };
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((seen, now)) = last.as_ref()
            && *seen == signature
        {
            return Arc::clone(now);
        }
        #[cfg(test)]
        self.reads
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let now = Arc::new(match read_regular(file, KEYS_FILE_MAX) {
            Ok(bytes) => parse_keys(&bytes),
            Err(Unread::Io(err)) if err.kind() == std::io::ErrorKind::NotFound => {
                KeysResponse::default()
            }
            Err(unread) => whole(match unread {
                Unread::NotAFile => "it isn't a regular file".to_owned(),
                Unread::TooLarge { max } => format!("it is over {max} bytes"),
                Unread::Io(err) => format!("can't read it: {}", errno_name(&err)),
            }),
        });
        // A problem names an entry by its key, which is the human's writing: the log says only how
        // many, and the page shows which.
        if !now.problems.is_empty() {
            tracing::warn!(
                "bazhen: {}: {} problems, which the page shows",
                file.display(),
                now.problems.len()
            );
        }
        *last = Some((signature, Arc::clone(&now)));
        now
    }
}

/// Nothing bound, for `problem` with the whole file.
fn whole(problem: String) -> KeysResponse {
    KeysResponse {
        problems: vec![KeysProblem {
            key: KEYS_FILE.to_owned(),
            problem,
        }],
        ..KeysResponse::default()
    }
}

/// The TOML table `bytes` hold, or why they hold none, quoting nothing of them.
pub(crate) fn toml_table(bytes: &[u8]) -> Result<DeTable<'_>, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "it isn't UTF-8".to_owned())?;
    let (table, errors) = DeTable::parse_recoverable(text);
    match errors.first() {
        None => Ok(table.into_inner()),
        // toml's own message quotes the line, which may be a terminal's text.
        Some(err) => {
            let line = err.span().map_or(1, |span| {
                text.bytes()
                    .take(span.start)
                    .filter(|&b| b == b'\n')
                    .count()
                    + 1
            });
            Err(format!("it isn't valid TOML, at line {line}"))
        }
    }
}

/// The bindings `bytes` hold, each entry that can't be used skipped and named.
pub fn parse_keys(bytes: &[u8]) -> KeysResponse {
    let table = match toml_table(bytes) {
        Ok(table) => table,
        Err(problem) => return whole(problem),
    };
    let mut problems = Vec::new();
    let mut app = Vec::new();
    let mut terminal = Vec::new();
    for (name, value) in &table {
        let name = name.get_ref().as_ref();
        match (name, value.get_ref()) {
            ("app", DeValue::Table(entries)) => app = app_keys(entries, &mut problems),
            ("terminal", DeValue::Table(entries)) => {
                terminal = terminal_keys(entries, &mut problems);
            }
            ("app" | "terminal", _) => problems.push(KeysProblem {
                key: shown(None, name),
                problem: "it is a table: write it [app] or [terminal]".to_owned(),
            }),
            _ => problems.push(KeysProblem {
                key: shown(None, name),
                problem: "keys.toml holds only [app] and [terminal]".to_owned(),
            }),
        }
    }
    KeysResponse {
        app,
        terminal,
        problems,
    }
}

fn app_keys(entries: &DeTable<'_>, problems: &mut Vec<KeysProblem>) -> Vec<AppKey> {
    let mut flat = Vec::new();
    app_entries("", entries, &mut flat);
    let mut named: BTreeMap<String, usize> = BTreeMap::new();
    for (name, _) in &flat {
        *named.entry(name.clone()).or_default() += 1;
    }
    let mut bound: BTreeMap<String, (String, Vec<String>)> = BTreeMap::new();
    for (name, value) in flat {
        let key = shown(Some("app"), &name);
        if let Err(problem) = action_name(&name) {
            problems.push(KeysProblem { key, problem });
            continue;
        }
        if named.get(&name).is_some_and(|n| *n > 1) {
            problems.push(KeysProblem {
                key,
                problem: format!("another key here names the same action, {name}"),
            });
            continue;
        }
        match app_chords(value) {
            Ok(chords) => {
                bound.insert(name, (key, chords));
            }
            Err(problem) => problems.push(KeysProblem { key, problem }),
        }
    }
    let shared = colliding(&bound);
    bound
        .into_iter()
        .filter_map(|(action, (key, chords))| match shared.get(&action) {
            Some(problem) => {
                problems.push(KeysProblem {
                    key,
                    problem: problem.clone(),
                });
                None
            }
            None => Some(AppKey { action, chords }),
        })
        .collect()
}

/// Why each action that shares a press with another's, on Apple's platforms or elsewhere, can't
/// be used: one file serves every device, so a press two actions meet at on any is neither's.
fn colliding(bound: &BTreeMap<String, (String, Vec<String>)>) -> BTreeMap<String, String> {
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
    bound: &BTreeMap<String, (String, Vec<String>)>,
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

/// `[app]`'s entries by their whole names, in the file's order. A table there is never an action's
/// chords, so it is the start of its actions' names: `shell.new = "mod+t"` writes `shell` as one.
/// One whose name is already over an action's cap isn't opened, so the names stay short.
fn app_entries<'t>(
    prefix: &str,
    table: &'t DeTable<'_>,
    flat: &mut Vec<(String, &'t DeValue<'t>)>,
) {
    for (name, value) in table {
        let name = format!("{prefix}{}", name.get_ref());
        match value.get_ref() {
            DeValue::Table(inner) if name.len() <= ACTION_NAME_MAX => {
                app_entries(&format!("{name}."), inner, flat);
            }
            value => flat.push((name, value)),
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

fn terminal_keys(entries: &DeTable<'_>, problems: &mut Vec<KeysProblem>) -> Vec<TerminalKey> {
    let mut bound: BTreeMap<String, Vec<(String, Option<String>)>> = BTreeMap::new();
    for (chord, value) in entries {
        let written = chord.get_ref().as_ref();
        let key = shown(Some("terminal"), written);
        let checked = canonical_chord(written, Chords::Terminal)
            .and_then(|chord| terminal_text(value.get_ref()).map(|text| (chord, text)));
        match checked {
            Ok((chord, text)) => bound.entry(chord).or_default().push((key, text)),
            Err(problem) => problems.push(KeysProblem { key, problem }),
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
        for (key, _) in written {
            problems.push(KeysProblem {
                key,
                problem: format!("another key here is the same chord, {chord}"),
            });
        }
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
pub(crate) fn shown(table: Option<&str>, name: &str) -> String {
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
    use std::sync::atomic::Ordering;

    use super::*;
    use crate::shells::tests::Said;
    use crate::testing::TempDir;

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
            [app]
            goto = "Mod+K"
            "shell.new" = ["mod+t", "ctrl+shift+`", "MOD+T"]
            needs-you = false

            [terminal]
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
    fn a_file_that_isnt_toml_binds_nothing_and_names_its_line_but_never_its_text() {
        let read = parse_keys(b"[terminal]\n\"ctrl+a\" = \"s3cret\n");
        assert_eq!(read.app, []);
        assert_eq!(read.terminal, []);
        assert_eq!(
            problems(&read),
            [("keys.toml", "it isn't valid TOML, at line 2")]
        );
        // Control: the same file, closed, is read.
        let read = parse_keys(b"[terminal]\n\"ctrl+a\" = \"s3cret\"\n");
        assert_eq!(terminal(&read), [("ctrl+a", Some("s3cret"))]);
    }

    #[test]
    fn a_file_that_isnt_utf8_binds_nothing() {
        let read = parse_keys(b"[terminal]\n\"ctrl+a\" = \"\xff\"\n");
        assert_eq!(problems(&read), [("keys.toml", "it isn't UTF-8")]);
    }

    #[test]
    fn skips_only_the_entry_that_cant_be_used_and_names_it() {
        let cases: [(&str, &str, &str, &str); 9] = [
            (
                "app",
                "Goto = \"mod+k\"",
                "app.Goto",
                "an action's name is lowercase words joined by dots, as agent.next",
            ),
            (
                "app",
                "goto = \"cmd+k\"",
                "app.goto",
                "\"cmd\" isn't a modifier",
            ),
            (
                "app",
                "goto = true",
                "app.goto",
                "an action takes a chord, a list of chords, or false to unbind",
            ),
            (
                "app",
                "goto = [\"a\", \"b\", \"c\", \"d\", \"e\"]",
                "app.goto",
                "an action takes at most 4 chords",
            ),
            (
                "app",
                "goto = [1]",
                "app.goto",
                "each of its chords is a string",
            ),
            (
                "terminal",
                "\"mod+k\" = \"x\"",
                "terminal.\"mod+k\"",
                "mod is for app keys; a terminal chord names ctrl or meta",
            ),
            (
                "terminal",
                "\"ctrl+a\" = 1",
                "terminal.\"ctrl+a\"",
                "a chord takes the text it sends, or false to unbind it",
            ),
            (
                "terminal",
                "\"ctrl+a\" = \"\"",
                "terminal.\"ctrl+a\"",
                "an empty text sends nothing: write false to unbind the chord",
            ),
            (
                "",
                "[other]\na = 1",
                "other",
                "keys.toml holds only [app] and [terminal]",
            ),
        ];
        let file = |table: &str, line: &str, fixed: &str| {
            let at = |here: &str| if table == here { line } else { "" };
            format!(
                "[app]\ntasks = \"mod+o\"\n{}\n[terminal]\n\"ctrl+b\" = \"y\"\n{}\n{}\n",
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
        let read = parse_keys(format!("[terminal]\n\"ctrl+a\" = \"{at}\"\n").as_bytes());
        assert_eq!(terminal(&read), [("ctrl+a", Some(at.as_str()))]);
        let read = parse_keys(format!("[terminal]\n\"ctrl+a\" = \"{at}x\"\n").as_bytes());
        assert_eq!(terminal(&read), []);
        assert_eq!(
            problems(&read),
            [("terminal.\"ctrl+a\"", "its text is over 256 bytes")]
        );
    }

    #[test]
    fn two_keys_for_one_chord_are_both_skipped() {
        let read = parse_keys(
            b"[app]\ngoto = \"mod+k\"\ntasks = [\"mod+o\", \"Mod+K\"]\nshortcuts = \"mod+/\"\n\
              [terminal]\n\"shift+enter\" = \"a\"\n\"Shift+Enter\" = \"b\"\n\"ctrl+a\" = \"c\"\n",
        );
        assert_eq!(app(&read), [("shortcuts", vec!["mod+/"])]);
        assert_eq!(terminal(&read), [("ctrl+a", Some("c"))]);
        assert_eq!(
            problems(&read),
            [
                ("app.goto", "mod+k is bound to tasks too"),
                ("app.tasks", "mod+k is bound to goto too"),
                (
                    "terminal.\"Shift+Enter\"",
                    "another key here is the same chord, shift+enter"
                ),
                (
                    "terminal.\"shift+enter\"",
                    "another key here is the same chord, shift+enter"
                ),
            ]
        );
    }

    #[test]
    fn two_actions_on_the_same_keys_on_either_platform_are_both_skipped_and_named() {
        let read = parse_keys(
            br#"
            [app]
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
                    "app.\"agent.next\"",
                    "meta+j is mod+j on Apple's platforms, bound to agent.previous"
                ),
                (
                    "app.\"agent.previous\"",
                    "mod+j is meta+j on Apple's platforms, bound to agent.next"
                ),
                (
                    "app.goto",
                    "mod+k is ctrl+shift+k off Apple's platforms, bound to tasks"
                ),
                (
                    "app.tasks",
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
            let read =
                parse_keys(format!("[app]\ngoto = \"{ours}\"\ntasks = \"{theirs}\"\n").as_bytes());
            assert_eq!(app(&read), [], "{ours} {theirs}");
            assert_eq!(
                problems(&read),
                [("app.goto", our_problem), ("app.tasks", their_problem)],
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
            let read =
                parse_keys(format!("[app]\ngoto = \"{ours}\"\ntasks = \"{theirs}\"\n").as_bytes());
            assert_eq!(problems(&read), [], "{ours} {theirs}");
            assert_eq!(app(&read).len(), 2, "{ours} {theirs}");
        }
    }

    #[test]
    fn mod_beside_shift_is_skipped_and_named() {
        let read = parse_keys(
            b"[app]
needs-you = \"mod+shift+i\"\ngoto = \"mod+k\"\n",
        );
        assert_eq!(app(&read), [("goto", vec!["mod+k"])]);
        assert_eq!(
            problems(&read),
            [(
                "app.needs-you",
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
            let read = parse_keys(format!("[app]\ngoto = \"{a}\"\ntasks = \"{b}\"\n").as_bytes());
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
            "[terminal]\n\"cmd+a\" = \"s3cret\"",
            "[terminal]\n\"ctrl+a\" = \"s3cret\"\n\"Ctrl+A\" = \"s3cret\"",
            &format!(
                "[terminal]\n\"ctrl+a\" = \"s3cret{}\"",
                "x".repeat(TERMINAL_TEXT_MAX)
            ),
            "[terminal]\n\"ctrl+a\" = \"s3cret",
            "[terminal]\n\"ctrl+a\" = \"s3cret\\q\"",
            "terminal = \"s3cret\"",
        ];
        for file in bad {
            let read = parse_keys(file.as_bytes());
            assert!(!read.problems.is_empty(), "{file}");
            let shown = format!(
                "{:?} {}",
                read.problems,
                serde_json::to_string(&read.problems).unwrap()
            );
            assert!(!shown.contains("s3cret"), "{file}: {shown}");
        }
        // Control: a key is shown, so a value in one would be.
        let read = parse_keys(b"[app]\n\"s3cret!\" = \"mod+k\"\n");
        assert!(format!("{:?}", read.problems).contains("s3cret"));
    }

    #[test]
    fn serves_an_action_of_any_name_of_the_form_for_the_app_to_judge() {
        let read = parse_keys(b"[app]\n\"pr.open\" = \"mod+p\"\n");
        assert_eq!(app(&read), [("pr.open", vec!["mod+p"])]);
        assert_eq!(problems(&read), []);
    }

    #[test]
    fn a_long_key_is_named_by_its_length() {
        let name = "x".repeat(SHOWN_KEY_MAX + 1);
        let read = parse_keys(format!("[app]\n{name} = \"mod+k\"\n").as_bytes());
        assert_eq!(
            problems(&read),
            [(
                "app.<a key of 65 bytes>",
                "an action's name is at most 64 bytes"
            )]
        );
    }

    #[test]
    fn reads_the_file_again_only_once_it_changes() {
        let dir = TempDir::new("keys");
        let file = dir.path().join(KEYS_FILE);
        let keys = Keys::new(Some(file.clone()));
        assert_eq!(*keys.current(), KeysResponse::default(), "no file");
        std::fs::write(&file, "[terminal]\n\"ctrl+a\" = \"one\"\n").unwrap();
        assert_eq!(terminal(&keys.current()), [("ctrl+a", Some("one"))]);
        let reads = keys.reads.load(Ordering::Relaxed);
        assert_eq!(terminal(&keys.current()), [("ctrl+a", Some("one"))]);
        assert_eq!(
            keys.reads.load(Ordering::Relaxed),
            reads,
            "unchanged, not read"
        );
        std::fs::write(&file, "[terminal]\n\"ctrl+a\" = \"two!\"\n").unwrap();
        assert_eq!(terminal(&keys.current()), [("ctrl+a", Some("two!"))]);
        assert_eq!(keys.reads.load(Ordering::Relaxed), reads + 1);
    }

    #[test]
    fn logs_how_many_entries_were_skipped_but_never_their_keys() {
        let dir = TempDir::new("keys");
        let file = dir.path().join(KEYS_FILE);
        std::fs::write(
            &file,
            "[terminal]\n\"echo a+b\\r\" = \"x\"\n[app]\n\"run.k3y!\" = \"mod+k\"\n",
        )
        .unwrap();
        let said = Said::default();
        let read = {
            let _logging = said.logging();
            Keys::new(Some(file)).current()
        };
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
            b"[app]\n\"shell.new\" = \"mod+t\"\nshell.new = \"mod+n\"\ngoto = \"mod+k\"\n[app.agent]\nlast = \"mod+l\"\n",
        );
        assert_eq!(
            app(&read),
            [("agent.last", vec!["mod+l"]), ("goto", vec!["mod+k"])]
        );
        assert_eq!(
            problems(&read),
            [
                (
                    "app.\"shell.new\"",
                    "another key here names the same action, shell.new"
                ),
                (
                    "app.\"shell.new\"",
                    "another key here names the same action, shell.new"
                ),
            ]
        );
    }

    #[test]
    fn reads_a_table_under_app_as_the_start_of_its_actions_names() {
        let read = parse_keys(
            b"[app]\nshell.new = \"mod+t\"\nshell.next = [\"mod+]\"]\n[app.agent]\nlast = false\n",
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
        let deep = format!("[app]\n{}.b = \"mod+b\"\n", ["a"; 40].join("."));
        let read = parse_keys(deep.as_bytes());
        assert_eq!(app(&read), []);
        assert_eq!(
            problems(&read),
            [(
                "app.<a key of 65 bytes>",
                "an action's name is at most 64 bytes"
            )]
        );
    }

    #[test]
    fn a_file_too_large_or_not_a_file_binds_nothing() {
        let dir = TempDir::new("keys");
        let file = dir.path().join(KEYS_FILE);
        let at_cap = format!(
            "# {}\n",
            "x".repeat(usize::try_from(KEYS_FILE_MAX).unwrap() - 3)
        );
        std::fs::write(&file, &at_cap).unwrap();
        assert_eq!(problems(&Keys::new(Some(file.clone())).current()), []);
        std::fs::write(&file, format!("{at_cap}#")).unwrap();
        assert_eq!(
            problems(&Keys::new(Some(file.clone())).current()),
            [("keys.toml", "it is over 65536 bytes")]
        );
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        assert_eq!(
            problems(&Keys::new(Some(file)).current()),
            [("keys.toml", "it isn't a regular file")]
        );
    }
}
