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
    /// An app's, which also takes `mod`: ⌘ on Apple's platforms, Ctrl+Shift elsewhere. So `mod`
    /// takes no `ctrl`, `shift` or `meta` beside it, which would make it another chord's keys.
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

/// The modifiers `mod` stands for on Apple's platforms, and elsewhere.
const MOD_ON_APPLE: [&str; 1] = ["meta"];
const MOD_OFF_APPLE: [&str; 2] = ["ctrl", "shift"];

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
    if parts.contains(&"mod")
        && parts
            .iter()
            .any(|p| MOD_ON_APPLE.contains(p) || MOD_OFF_APPLE.contains(p))
    {
        return Err(
            "mod is ⌘ on Apple's platforms and Ctrl+Shift elsewhere, so it takes no ctrl, \
             shift or meta beside it: write the keys out, as meta+shift+p"
                .to_owned(),
        );
    }
    let held = MODIFIERS.iter().filter(|m| parts.contains(m)).copied();
    Ok(held.chain([key]).collect::<Vec<_>>().join("+"))
}

/// The keys an app chord `canonical_chord` took is on Apple's platforms or elsewhere: `mod+k` is
/// `meta+k` on Apple's and `ctrl+shift+k` elsewhere, and a chord without `mod` is itself.
#[must_use]
pub fn chord_keys(chord: &str, apple: bool) -> String {
    let mut parts: Vec<&str> = chord.split('+').collect();
    let key = parts.pop().unwrap_or_default();
    let stands_for: &[&str] = if apple { &MOD_ON_APPLE } else { &MOD_OFF_APPLE };
    let by_mod = parts.contains(&"mod");
    let held = MODIFIERS
        .iter()
        .filter(|m| parts.contains(m) || (by_mod && stands_for.contains(m)))
        .filter(|m| **m != "mod")
        .copied();
    held.chain([key]).collect::<Vec<_>>().join("+")
}

/// What a US keyboard types with Shift, and the key it types it on; not `+`, which joins a chord's
/// parts, so no chord names it.
const SHIFTED: [(char, char); 20] = [
    ('~', '`'),
    ('!', '1'),
    ('@', '2'),
    ('#', '3'),
    ('$', '4'),
    ('%', '5'),
    ('^', '6'),
    ('&', '7'),
    ('*', '8'),
    ('(', '9'),
    (')', '0'),
    ('_', '-'),
    ('{', '['),
    ('}', ']'),
    ('|', '\\'),
    (':', ';'),
    ('"', '\''),
    ('<', ','),
    ('>', '.'),
    ('?', '/'),
];

/// What a Mac's US layout types with Option, and the key it types it on. Option with E, I, U, N or
/// the backquote starts an accent and types nothing alone, so they have no glyph here.
const OPTION: [(char, char); 42] = [
    ('¡', '1'),
    ('™', '2'),
    ('£', '3'),
    ('¢', '4'),
    ('∞', '5'),
    ('§', '6'),
    ('¶', '7'),
    ('•', '8'),
    ('ª', '9'),
    ('º', '0'),
    ('–', '-'),
    ('≠', '='),
    ('œ', 'q'),
    ('∑', 'w'),
    ('®', 'r'),
    ('†', 't'),
    ('¥', 'y'),
    ('ø', 'o'),
    ('π', 'p'),
    ('“', '['),
    ('‘', ']'),
    ('«', '\\'),
    ('å', 'a'),
    ('ß', 's'),
    ('∂', 'd'),
    ('ƒ', 'f'),
    ('©', 'g'),
    ('˙', 'h'),
    ('∆', 'j'),
    ('˚', 'k'),
    ('¬', 'l'),
    ('…', ';'),
    ('æ', '\''),
    ('Ω', 'z'),
    ('≈', 'x'),
    ('ç', 'c'),
    ('√', 'v'),
    ('∫', 'b'),
    ('µ', 'm'),
    ('≤', ','),
    ('≥', '.'),
    ('÷', '/'),
];

/// What a Mac's US layout types with Option and Shift, and the key it types it on, but for the
/// capitals of `OPTION`'s glyphs, as Å: a chord names them by their lowercase, which is Option's.
const OPTION_SHIFTED: [(char, char); 41] = [
    ('⁄', '1'),
    ('€', '2'),
    ('‹', '3'),
    ('›', '4'),
    ('ﬁ', '5'),
    ('ﬂ', '6'),
    ('‡', '7'),
    ('°', '8'),
    ('·', '9'),
    ('‚', '0'),
    ('—', '-'),
    ('±', '='),
    ('„', 'w'),
    ('´', 'e'),
    ('‰', 'r'),
    ('ˇ', 't'),
    ('Á', 'y'),
    ('¨', 'u'),
    ('ˆ', 'i'),
    ('∏', 'p'),
    ('”', '['),
    ('’', ']'),
    ('»', '\\'),
    ('Í', 's'),
    ('Î', 'd'),
    ('Ï', 'f'),
    ('˝', 'g'),
    ('Ó', 'h'),
    ('Ô', 'j'),
    ('\u{f8ff}', 'k'),
    ('Ò', 'l'),
    ('Ú', ';'),
    ('¸', 'z'),
    ('˛', 'x'),
    ('◊', 'v'),
    ('ı', 'b'),
    ('˜', 'n'),
    ('Â', 'm'),
    ('¯', ','),
    ('˘', '.'),
    ('¿', '/'),
];

/// The modifiers that type a layer's characters, and each character with the key it is typed on.
type Layer = (&'static [&'static str], &'static [(char, char)]);

/// The layers a chord's character is typed in: a US keyboard's Shift layer, then, on Apple's
/// platforms only, a Mac's Option and Option+Shift layers. Each key they fold to is one the page
/// matches by where it sits, a letter, a digit or a US punctuation key, so the folded chord and
/// the chord naming that key fire on one keydown. The page matches the space and the named keys by
/// the character they type instead, so no layer folds to them: Option+Space's no-break space is
/// left out, as one keydown is never both `alt+space` and it.
const LAYERS: [Layer; 3] = [
    (&["shift"], &SHIFTED),
    (&["alt"], &OPTION),
    (&["alt", "shift"], &OPTION_SHIFTED),
];

/// The key `typed` is typed on in `layer`, which `canonical_chord` names by its lowercase.
fn typed_on(layer: &[(char, char)], typed: &str) -> Option<char> {
    layer
        .iter()
        .find(|(glyph, _)| typed.chars().eq(glyph.to_lowercase()))
        .map(|(_, key)| *key)
}

/// The press an app chord `canonical_chord` took answers on Apple's platforms or elsewhere, as the
/// page matches it, so two chords meet exactly where one press fires both.
///
/// A chord with Ctrl, Alt or Meta is matched by where its key sits, or by the character it types
/// with exactly the modifiers it names. Its character folds to the key a US keyboard types it on
/// when the chord holds exactly what types it, of Shift and, on a Mac, Option: off Apple `mod+/`
/// and `ctrl+shift+?` are both `ctrl+shift+/`, and on a Mac `alt+˚` is `alt+k`. `ctrl+?` holds no
/// Shift and on a Mac `alt+shift+˚` holds one too many, as Option+Shift+K types another glyph, so
/// each stays itself; but where Option+Shift types the capital of Option's letter, `alt+shift+œ`
/// is `alt+shift+q`.
///
/// A typed chord, with none of them, is matched by its character, whatever key typed it. Shift
/// counts but for a character without case, the space aside, where Shift is what typed it: `?`
/// and `shift+?` are `?`, while `k` and `shift+k`, and `space` and `shift+space`, are two presses.
#[must_use]
pub fn chord_press(chord: &str, apple: bool) -> String {
    let keys = chord_keys(chord, apple);
    let mut held: Vec<&str> = keys.split('+').collect();
    let key = held.pop().unwrap_or_default();
    if !held.iter().any(|m| ["ctrl", "alt", "meta"].contains(m)) {
        let uncased =
            key != " " && key.chars().count() == 1 && key.to_uppercase() == key.to_lowercase();
        return if uncased { key.to_owned() } else { keys };
    }
    let typing: Vec<&str> = held
        .iter()
        .copied()
        .filter(|m| *m == "shift" || (apple && *m == "alt"))
        .collect();
    let capital = |on: char| !OPTION_SHIFTED.iter().any(|(_, key)| *key == on);
    let types = |needs: &[&str], on: char| {
        typing == needs || (typing == ["alt", "shift"] && needs == ["alt"] && capital(on))
    };
    let typed_in = if apple { &LAYERS[..] } else { &LAYERS[..1] };
    let folded = typed_in
        .iter()
        .find_map(|(needs, layer)| Some((*needs, typed_on(layer, key)?)));
    match folded {
        Some((needs, on)) if types(needs, on) => held
            .into_iter()
            .map(str::to_owned)
            .chain([on.to_string()])
            .collect::<Vec<_>>()
            .join("+"),
        _ => keys,
    }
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
    fn mod_beside_a_modifier_it_stands_for_is_refused_and_beside_alt_taken() {
        for chord in ["mod+shift+k", "Shift+Mod+K", "mod+ctrl+k", "mod+meta+k"] {
            let refused = canonical_chord(chord, Chords::App).unwrap_err();
            assert!(
                refused.starts_with("mod is ⌘ on Apple's"),
                "{chord}: {refused}"
            );
        }
        assert_eq!(
            canonical_chord("alt+Mod+B", Chords::App),
            Ok("mod+alt+b".to_owned())
        );
    }

    #[test]
    fn a_chords_keys_are_mod_spelt_out_for_each_platform() {
        assert_eq!(chord_keys("mod+alt+k", true), "alt+meta+k");
        assert_eq!(chord_keys("mod+alt+k", false), "ctrl+alt+shift+k");
        assert_eq!(chord_keys("mod+ ", false), "ctrl+shift+ ");
        for apple in [true, false] {
            assert_eq!(chord_keys("ctrl+shift+enter", apple), "ctrl+shift+enter");
        }
    }

    #[test]
    fn a_chords_press_folds_a_character_only_where_the_chord_holds_what_types_it() {
        let cases = [
            ("ctrl+shift+?", false, "ctrl+shift+/"),
            ("mod+/", false, "ctrl+shift+/"),
            ("mod+/", true, "meta+/"),
            ("ctrl+?", false, "ctrl+?"),
            ("alt+˚", true, "alt+k"),
            ("alt+˚", false, "alt+˚"),
            ("mod+˙", true, "meta+˙"),
            ("mod+alt+˙", true, "alt+meta+h"),
            ("mod+å", true, "meta+å"),
            ("alt+ω", true, "alt+z"),
            ("alt+¿", true, "alt+¿"),
            ("alt+shift+¿", true, "alt+shift+/"),
            ("alt+shift+´", true, "alt+shift+e"),
            ("alt+shift+œ", true, "alt+shift+q"),
            ("alt+shift+˚", true, "alt+shift+˚"),
            ("alt+shift+ß", true, "alt+shift+ß"),
            ("alt+shift+?", true, "alt+shift+?"),
            ("alt+shift+?", false, "alt+shift+/"),
            ("alt+shift+!", true, "alt+shift+!"),
            ("alt+shift+\u{a0}", true, "alt+shift+\u{a0}"),
            ("alt+\u{a0}", true, "alt+\u{a0}"),
            ("mod+arrowup", false, "ctrl+shift+arrowup"),
            ("mod+ ", true, "meta+ "),
        ];
        for (chord, apple, press) in cases {
            assert_eq!(chord_press(chord, apple), press, "{chord} apple={apple}");
        }
    }

    #[test]
    fn a_typed_chords_press_is_its_character_and_shift_counts_only_where_it_has_case() {
        for (chord, press) in [
            ("?", "?"),
            ("shift+?", "?"),
            ("shift+1", "1"),
            ("shift+/", "/"),
            ("˚", "˚"),
            ("k", "k"),
            ("shift+k", "shift+k"),
            ("shift+é", "shift+é"),
            ("shift+ ", "shift+ "),
            ("shift+enter", "shift+enter"),
        ] {
            for apple in [false, true] {
                assert_eq!(chord_press(chord, apple), press, "{chord} apple={apple}");
            }
        }
    }

    /// Modifiers as a chord may write them, so a drawn chord can be any order, case or repeat.
    const WRITTEN: [&str; 7] = ["mod", "ctrl", "alt", "shift", "meta", "Mod", "SHIFT"];
    const KEYS: [&str; 7] = ["k", "K", "enter", "space", " ", "f5", "é"];

    /// The keys held for a written chord, by a route of its own: a set of what each part presses.
    fn pressed(chord: &str, apple: bool) -> (std::collections::BTreeSet<&'static str>, String) {
        let lower = chord.to_lowercase();
        let mut parts: Vec<&str> = lower.split('+').collect();
        let key = match parts.pop().unwrap_or_default() {
            "space" => " ".to_owned(),
            key => key.to_owned(),
        };
        let mut held = std::collections::BTreeSet::new();
        for part in parts {
            if part != "mod" {
                held.extend(MODIFIERS.into_iter().filter(|m| *m == part));
            } else if apple {
                held.insert("meta");
            } else {
                held.extend(["ctrl", "shift"]);
            }
        }
        (held, key)
    }

    fn written_chord() -> impl proptest::strategy::Strategy<Value = String> {
        use proptest::strategy::Strategy as _;
        (
            proptest::collection::vec(proptest::sample::select(&WRITTEN[..]), 0..4),
            proptest::sample::select(&KEYS[..]),
        )
            .prop_map(|(held, key)| held.into_iter().chain([key]).collect::<Vec<_>>().join("+"))
    }

    proptest::proptest! {
        #[test]
        fn a_taken_chords_keys_name_no_mod_are_canonical_and_meet_exactly_where_its_keys_do(
            a in written_chord(),
            b in written_chord(),
            apple in proptest::bool::ANY,
        ) {
            let (Ok(ca), Ok(cb)) = (canonical_chord(&a, Chords::App), canonical_chord(&b, Chords::App)) else {
                return Ok(());
            };
            let keys = chord_keys(&ca, apple);
            proptest::prop_assert!(!keys.split('+').any(|p| p == "mod"), "{}", keys);
            proptest::prop_assert_eq!(canonical_chord(&keys, Chords::Terminal), Ok(keys.clone()));
            proptest::prop_assert_eq!(
                keys == chord_keys(&cb, apple),
                pressed(&a, apple) == pressed(&b, apple),
                "{:?} and {:?}", a, b
            );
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
