//! The user's key bindings, from `keys.toml` in the config directory: the same on every device,
//! under each device's own overrides. Only the user's changes are here; each app keeps its defaults.

use serde::{Deserialize, Serialize};

/// The longest chord, in bytes.
pub const CHORD_MAX: usize = 64;

/// The most chords one action is bound to.
pub const ACTION_CHORDS_MAX: usize = 4;

/// The longest text one terminal chord sends, in bytes.
pub const TERMINAL_TEXT_MAX: usize = 256;

/// The longest app action's name, in bytes.
pub const ACTION_NAME_MAX: usize = 64;

/// An app action's chords, which replace the app's default ones; none unbinds the action. The app
/// names its actions and says which it has none of: here an action is only a name of the right form.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "AppKey")]
pub struct AppKey {
    #[cfg_attr(feature = "schema", schemars(length(max = ACTION_NAME_MAX)))]
    pub action: String,
    #[cfg_attr(
        feature = "schema",
        schemars(length(max = ACTION_CHORDS_MAX), inner(length(max = CHORD_MAX)))
    )]
    pub chords: Vec<String>,
}

/// A chord and the text a terminal is sent for it, or null to leave the key to the terminal.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "TerminalKey")]
pub struct TerminalKey {
    #[cfg_attr(feature = "schema", schemars(length(max = CHORD_MAX)))]
    pub chord: String,
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<String>", length(max = TERMINAL_TEXT_MAX))
    )]
    pub text: Option<String>,
}

/// The text is what the user wrote for a terminal: it shows only how long it is.
impl std::fmt::Debug for TerminalKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TerminalKey")
            .field("chord", &self.chord)
            .field("text", &self.text.as_ref().map(String::len))
            .finish()
    }
}

/// An entry of `keys.toml` that was skipped, or the whole file, and why; never what it held.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "KeysProblem")]
pub struct KeysProblem {
    /// `app.goto`, `terminal."shift+enter"`, or `keys.toml` for the whole file.
    pub key: String,
    pub problem: String,
}

/// `GET /v1/keys`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "KeysResponse")]
pub struct KeysResponse {
    pub app: Vec<AppKey>,
    pub terminal: Vec<TerminalKey>,
    pub problems: Vec<KeysProblem>,
}

crate::object::objects!(AppKey, TerminalKey, KeysProblem, KeysResponse,);

/// Which chords a table of `keys.toml` takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Chords {
    /// What the browser sees, as a terminal's key map matches it.
    Terminal,
    /// An app's, which also takes `mod`: ⌘ on Apple's platforms, Ctrl+Shift elsewhere.
    App,
}

/// Whether `name` is of an action's form: lowercase words of letters, digits and hyphens, joined by
/// dots, as `goto` and `agent.next`.
///
/// # Errors
///
/// Why it isn't.
pub fn action_name(name: &str) -> Result<(), String> {
    if name.len() > ACTION_NAME_MAX {
        return Err(format!(
            "an action's name is at most {ACTION_NAME_MAX} bytes"
        ));
    }
    let word = |w: &str| {
        !w.is_empty()
            && w.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    };
    if name.split('.').all(word) {
        Ok(())
    } else {
        Err("an action's name is lowercase words joined by dots, as agent.next".to_owned())
    }
}

const MODIFIERS: [&str; 5] = ["mod", "ctrl", "alt", "shift", "meta"];

/// The keys a chord names by more than one character, as a browser's `KeyboardEvent.key`, lowercase;
/// and `space`, for the key a browser names " ".
const NAMED_KEYS: [&str; 39] = [
    "enter",
    "tab",
    "escape",
    "backspace",
    "delete",
    "insert",
    "home",
    "end",
    "pageup",
    "pagedown",
    "arrowup",
    "arrowdown",
    "arrowleft",
    "arrowright",
    "contextmenu",
    "f1",
    "f2",
    "f3",
    "f4",
    "f5",
    "f6",
    "f7",
    "f8",
    "f9",
    "f10",
    "f11",
    "f12",
    "f13",
    "f14",
    "f15",
    "f16",
    "f17",
    "f18",
    "f19",
    "f20",
    "f21",
    "f22",
    "f23",
    "f24",
];

/// `Shift+Ctrl+Enter` as `ctrl+shift+enter`, so chords compare however they were written, or why
/// it isn't a chord. Matches the web's terminal key map, which `chords.json` holds both to.
///
/// # Errors
///
/// Why `chord` isn't a chord of `chords`'s kind.
pub fn canonical_chord(chord: &str, chords: Chords) -> Result<String, String> {
    if chord.len() > CHORD_MAX {
        return Err(format!("a chord is at most {CHORD_MAX} bytes"));
    }
    let lower = chord.to_lowercase();
    let mut parts: Vec<&str> = lower.split('+').collect();
    let key = match parts.pop().unwrap_or_default() {
        "space" => " ",
        key => key,
    };
    if key.is_empty() {
        return Err("a chord ends in a key".to_owned());
    }
    if key.chars().count() != 1 && !NAMED_KEYS.contains(&key) {
        return Err(format!(
            "{key:?} isn't a key: a chord ends in one character or a key's name, as enter, joined by +"
        ));
    }
    let taken = |part: &str| MODIFIERS.contains(&part) && (chords == Chords::App || part != "mod");
    if let Some(part) = parts.iter().find(|p| !taken(p)) {
        return Err(if *part == "mod" {
            "mod is for app keys; a terminal chord names ctrl or meta".to_owned()
        } else {
            format!("{part:?} isn't a modifier")
        });
    }
    let held = MODIFIERS.iter().filter(|m| parts.contains(m)).copied();
    Ok(held.chain([key]).collect::<Vec<_>>().join("+"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::redaction::hides_the_secret;

    #[test]
    fn a_terminal_key_shows_how_long_its_text_is_but_never_the_text() {
        let key = TerminalKey {
            chord: "shift+enter".to_owned(),
            text: Some("s3cret".to_owned()),
        };
        hides_the_secret(&key, &["shift+enter", "Some(6)"]);
        let response = KeysResponse {
            terminal: vec![key],
            ..KeysResponse::default()
        };
        hides_the_secret(&response, &["shift+enter"]);
    }

    #[test]
    fn an_action_is_any_name_of_the_form_and_nothing_else() {
        for name in ["goto", "needs-you", "agent.next", "pr.open2"] {
            assert_eq!(action_name(name), Ok(()), "{name}");
        }
        let longest = "a".repeat(ACTION_NAME_MAX);
        assert_eq!(action_name(&longest), Ok(()));
        for name in [
            "",
            "Goto",
            "agent.",
            ".next",
            "agent next",
            "agent..next",
            &format!("{longest}a"),
        ] {
            assert!(action_name(name).is_err(), "{name}");
        }
    }

    /// One case of `chords.json`: a chord, and what each table makes of it, null for refused.
    #[derive(Debug, Deserialize)]
    struct Case {
        chord: String,
        terminal: Option<String>,
        app: Option<String>,
    }

    #[test]
    fn chords_read_as_the_shared_cases_say() {
        let cases: Vec<Case> = serde_json::from_str(include_str!(
            "../../../packages/protocol/fixtures/keys/chords.json"
        ))
        .unwrap();
        assert!(cases.iter().any(|c| c.terminal.is_none()));
        assert!(
            cases
                .iter()
                .any(|c| c.app.is_some() && c.terminal.is_none())
        );
        for case in &cases {
            for (chords, want) in [(Chords::Terminal, &case.terminal), (Chords::App, &case.app)] {
                let got = canonical_chord(&case.chord, chords).ok();
                assert_eq!(&got, want, "{:?} as {chords:?}", case.chord);
            }
        }
    }

    #[test]
    fn a_chord_past_its_cap_is_refused_and_one_at_it_is_taken() {
        let at = format!("{}home", "ctrl+".repeat(12));
        assert_eq!(at.len(), CHORD_MAX);
        assert_eq!(
            canonical_chord(&at, Chords::Terminal),
            Ok("ctrl+home".to_owned())
        );
        let over = format!("{}alt+a", "ctrl+".repeat(12));
        assert_eq!(
            canonical_chord(&over, Chords::Terminal),
            Err(format!("a chord is at most {CHORD_MAX} bytes"))
        );
    }
}
