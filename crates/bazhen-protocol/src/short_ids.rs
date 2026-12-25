//! Short ids, for a person to say and type: a prefix and a number, as `LK-214`. Each names what
//! has a long id too, which a request may give in its place.

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::ids::{Id, Kind};

/// The most letters a prefix has.
pub const PREFIX_MAX_LETTERS: usize = 4;

/// The most digits a short id's number has.
const NUMBER_MAX_DIGITS: usize = 9;

/// Whether `text` is a prefix a person may choose, in either case: two letters to four, since one
/// alone is for what has no group of its own.
pub fn is_chosen_prefix(text: &str) -> bool {
    (2..=PREFIX_MAX_LETTERS).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_alphabetic())
}

/// A prefix, `-`, then a number from 1: the prefix in capitals, however it was typed.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ShortId {
    prefix: String,
    number: u32,
}

impl ShortId {
    /// The short id `text` is, its letters in either case; none for any other text.
    pub fn parse(text: &str) -> Option<Self> {
        let (prefix, number) = text.split_once('-')?;
        let digits = (1..=NUMBER_MAX_DIGITS).contains(&number.len())
            && number.bytes().all(|b| b.is_ascii_digit())
            && !number.starts_with('0');
        if !digits {
            return None;
        }
        Self::new(prefix, number.parse().ok()?)
    }

    /// The short id of `prefix`, in either case, and `number`; none where either can't be one's.
    pub fn new(prefix: &str, number: u32) -> Option<Self> {
        let holds = (1..=PREFIX_MAX_LETTERS).contains(&prefix.len())
            && prefix.bytes().all(|b| b.is_ascii_alphabetic())
            && number > 0
            && number.to_string().len() <= NUMBER_MAX_DIGITS;
        holds.then(|| Self {
            prefix: prefix.to_ascii_uppercase(),
            number,
        })
    }

    pub fn prefix(&self) -> &str {
        &self.prefix
    }

    pub fn number(&self) -> u32 {
        self.number
    }
}

impl fmt::Display for ShortId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}-{}", self.prefix, self.number)
    }
}

impl Serialize for ShortId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for ShortId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).ok_or_else(|| serde::de::Error::custom("not a short id"))
    }
}

/// What `id` is called where a person or an agent reads it: by its short id, or the long one where
/// it has none.
pub fn called<K: Kind>(short: Option<&ShortId>, id: &Id<K>) -> String {
    short.map_or_else(|| id.as_str().to_owned(), ToString::to_string)
}

/// What a request names by its long id or its short one.
pub enum Named<K> {
    Long(Id<K>),
    Short(ShortId),
}

impl<K: Kind> Named<K> {
    /// What `text` names; none where it is neither kind of id.
    pub fn parse(text: &str) -> Option<Self> {
        Id::parse(text)
            .map(Self::Long)
            .or_else(|| ShortId::parse(text).map(Self::Short))
    }
}

impl<K> Clone for Named<K> {
    fn clone(&self) -> Self {
        match self {
            Self::Long(id) => Self::Long(id.clone()),
            Self::Short(id) => Self::Short(id.clone()),
        }
    }
}

impl<K> PartialEq for Named<K> {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Long(one), Self::Long(other)) => one == other,
            (Self::Short(one), Self::Short(other)) => one == other,
            _ => false,
        }
    }
}

impl<K> Eq for Named<K> {}

impl<K: Kind> fmt::Debug for Named<K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self}")
    }
}

impl<K: Kind> fmt::Display for Named<K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Long(id) => f.write_str(id.as_str()),
            Self::Short(id) => id.fmt(f),
        }
    }
}

impl<K: Kind> Serialize for Named<K> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de, K: Kind> Deserialize<'de> for Named<K> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).ok_or_else(|| serde::de::Error::custom("neither an id nor a short id"))
    }
}

/// What a short id a client reads matches, whole; one it sends may have its letters in either case.
pub const SHORT_ID_PATTERN: &str = "^[A-Z]{1,4}-[1-9][0-9]{0,8}$";

/// What a short id a client sends matches, whole.
pub const TYPED_SHORT_ID_PATTERN: &str = "^[A-Za-z]{1,4}-[1-9][0-9]{0,8}$";

#[cfg(feature = "schema")]
impl schemars::JsonSchema for ShortId {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> std::borrow::Cow<'static, str> {
        "ShortId".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({ "type": "string", "pattern": SHORT_ID_PATTERN })
    }
}

#[cfg(feature = "schema")]
impl<K: Kind> schemars::JsonSchema for Named<K> {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> std::borrow::Cow<'static, str> {
        format!("{}Named", K::PREFIX).into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "string",
            "pattern": format!(
                "^(?:{}_{}|[A-Za-z]{{1,4}}-[1-9][0-9]{{0,8}})$",
                K::PREFIX,
                crate::ids::ID_BODY_PATTERN
            ),
        })
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::ids::kind::Task;

    #[test]
    fn reads_a_short_id_in_either_case_and_writes_its_letters_in_capitals() {
        for text in ["LK-214", "lk-214", "Lk-214"] {
            let id = ShortId::parse(text).unwrap();
            assert_eq!((id.prefix(), id.number()), ("LK", 214), "{text}");
            assert_eq!(id.to_string(), "LK-214");
        }
        assert_eq!(ShortId::parse("t-1").unwrap().to_string(), "T-1");
    }

    #[test]
    fn takes_nothing_else_for_a_short_id() {
        for text in [
            "",
            "-",
            "LK",
            "LK-",
            "-214",
            "LK214",
            "LK-0",
            "LK-014",
            "LK-+1",
            "LK--1",
            "LK-1.0",
            "LK-2 ",
            " LK-2",
            "LKABC-1",
            "L2-1",
            "é-1",
            "LK-1234567890",
            "LK-٣",
        ] {
            assert_eq!(ShortId::parse(text), None, "{text:?}");
        }
        assert_eq!(ShortId::new("LK", 0), None);
        assert_eq!(ShortId::new("LK", 1_000_000_000), None);
    }

    #[test]
    fn names_by_a_long_id_or_a_short_one() {
        let long = "task_019b45d24da87000a000000000000001";
        assert!(matches!(Named::<Task>::parse(long), Some(Named::Long(id)) if id.as_str() == long));
        assert!(
            matches!(Named::<Task>::parse("lk-2"), Some(Named::Short(id)) if id.to_string() == "LK-2")
        );
        assert_eq!(Named::<Task>::parse("dev-27x"), None);
        assert_eq!(
            Named::<Task>::parse("agent_019b45d24da87000a000000000000001"),
            None
        );
    }

    proptest! {
        #[test]
        fn the_typed_pattern_matches_exactly_what_is_read_as_a_short_id(
            text in "[A-Za-z0-9-]{0,6}-?[0-9]{0,10}",
        ) {
            let pattern = regex_automata::meta::Regex::new(TYPED_SHORT_ID_PATTERN).unwrap();
            prop_assert_eq!(pattern.is_match(&text), ShortId::parse(&text).is_some(), "{}", text);
        }
    }
}
