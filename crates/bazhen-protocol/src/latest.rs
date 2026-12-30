//! `latest.json`, the file of a release that says which version is the newest and what is new in
//! it, and the versions Bazhen compares by it. The file comes from the network, so each field is
//! held to its form and its length, and one that is wrong makes the whole file no answer. Its form is
//! written down in `docs/upgrades.md`: every Bazhen ever released reads it, so a field never changes
//! its meaning, and one this build doesn't know is passed over.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::text::{title_safe, trim};
use crate::time::timestamp_ms;

/// The most bytes the file has.
pub const LATEST_MAX_BYTES: usize = 16 * 1024;
/// The most lines of news it has.
pub const NEWS_MAX_LINES: usize = 5;
/// The most characters a line of news has.
pub const NEWS_MAX_CHARS: usize = 200;

/// A version that is released: `0.3.0`, or `0.3.0-beta.2`, which is older than its `0.3.0`. No other
/// form is one, so a build between releases, which ends in `-dev`, has none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Released {
    numbers: [u32; 3],
    /// Its beta; a release that is none comes after all of its betas.
    beta: Beta,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Beta {
    Numbered(u32),
    None,
}

/// What [`Released::parse`] takes, as the schema says it.
#[cfg(any(test, feature = "schema"))]
pub(crate) const RELEASED_PATTERN: &str =
    r"^(?:0|[1-9][0-9]{0,4})(?:\.(?:0|[1-9][0-9]{0,4})){2}(?:-beta\.[1-9][0-9]{0,4})?$";

impl Released {
    /// The version `text` is, if it is one, with nothing before or after it.
    pub fn parse(text: &str) -> Option<Self> {
        let (numbers, beta) = match text.split_once('-') {
            None => (text, Beta::None),
            Some((numbers, beta)) => {
                let beta = number(beta.strip_prefix("beta.")?)?;
                (numbers, Beta::Numbered((beta > 0).then_some(beta)?))
            }
        };
        let mut numbers = numbers.split('.').map(number);
        let read = [numbers.next()??, numbers.next()??, numbers.next()??];
        numbers.next().is_none().then_some(Self {
            numbers: read,
            beta,
        })
    }

    /// Whether `self`, as the newest there is, is offered to who has `this`: it is newer, and a beta is
    /// for who has a beta. GitHub passes over what is marked as one; this holds where a mark was
    /// forgotten.
    pub fn is_offered_to(self, this: Self) -> bool {
        self > this && (self.beta == Beta::None || this.beta != Beta::None)
    }
}

/// The number `text` writes in five digits at most, with no zero before it.
fn number(text: &str) -> Option<u32> {
    let plain = (1..=5).contains(&text.len())
        && text.bytes().all(|b| b.is_ascii_digit())
        && (text == "0" || !text.starts_with('0'));
    plain.then(|| text.parse().ok()).flatten()
}

impl fmt::Display for Released {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [major, minor, patch] = self.numbers;
        write!(f, "{major}.{minor}.{patch}")?;
        match self.beta {
            Beta::Numbered(beta) => write!(f, "-beta.{beta}"),
            Beta::None => Ok(()),
        }
    }
}

/// What the file says, each field as [`Latest::read`] takes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Latest")]
pub struct Latest {
    pub version: String,
    /// The day it was released, as `2027-02-14`.
    pub date: String,
    /// What is new, in lines to be drawn as they are.
    pub news: Vec<String>,
    /// The lowest protocol of a holder that the version speaks, as `1.0`.
    pub holder: String,
}

crate::object::objects!(Latest);

/// Why a file is no answer. It quotes nothing of the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unusable {
    TooBig,
    NotJson,
    Version,
    Date,
    News,
    Holder,
}

impl Unusable {
    /// It in words, after "the file".
    pub fn as_str(self) -> &'static str {
        match self {
            Self::TooBig => "is too big",
            Self::NotJson => "isn't one this Bazhen can read",
            Self::Version => "names no version this Bazhen can read",
            Self::Date => "has no date this Bazhen can read",
            Self::News => "has news this Bazhen can't show",
            Self::Holder => "names no holder protocol this Bazhen can read",
        }
    }
}

impl Latest {
    /// The file's `bytes` read.
    ///
    /// # Errors
    ///
    /// The first thing that makes it no answer.
    pub fn read(bytes: &[u8]) -> Result<Self, Unusable> {
        if bytes.len() > LATEST_MAX_BYTES {
            return Err(Unusable::TooBig);
        }
        let read: Self = serde_json::from_slice(bytes).map_err(|_| Unusable::NotJson)?;
        read.checked().map(|_| read)
    }

    /// The version, where every field is as [`Self::read`] takes it.
    ///
    /// # Errors
    ///
    /// The first field that isn't.
    pub fn checked(&self) -> Result<Released, Unusable> {
        let version = Released::parse(&self.version).ok_or(Unusable::Version)?;
        if !is_day(&self.date) {
            return Err(Unusable::Date);
        }
        if self.news.len() > NEWS_MAX_LINES || !self.news.iter().all(|line| is_news(line)) {
            return Err(Unusable::News);
        }
        let holder = self.holder.split_once('.');
        if !holder.is_some_and(|(major, minor)| number(major).is_some() && number(minor).is_some())
        {
            return Err(Unusable::Holder);
        }
        Ok(version)
    }
}

/// Whether `text` is a day the calendar has, as `2027-02-14`.
fn is_day(text: &str) -> bool {
    timestamp_ms(&format!("{text}T00:00:00Z")).is_some()
}

fn is_news(line: &str) -> bool {
    !line.is_empty()
        && trim(line) == line
        && line.chars().count() <= NEWS_MAX_CHARS
        && title_safe(line)
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn version(text: &str) -> Released {
        Released::parse(text).unwrap_or_else(|| panic!("{text} is a version"))
    }

    fn file(with: impl FnOnce(&mut Value)) -> Vec<u8> {
        let mut file = json!({
            "version": "0.3.0",
            "date": "2027-02-14",
            "news": ["Update Bazhen with one press.", "Agents start twice as fast."],
            "holder": "1.0",
        });
        with(&mut file);
        file.to_string().into_bytes()
    }

    fn with(field: &str, value: Value) -> Result<Latest, Unusable> {
        Latest::read(&file(|file| {
            file[field] = value;
        }))
    }

    #[test]
    fn orders_betas_by_number_and_before_their_release() {
        let rising = [
            "0.1.0-beta.1",
            "0.1.0-beta.2",
            "0.1.0-beta.10",
            "0.1.0",
            "0.1.1-beta.1",
            "0.1.1",
            "0.2.0",
            "0.10.0",
            "1.0.0",
        ];
        let read = rising.map(version);
        assert!(read.is_sorted_by(|a, b| a < b), "{read:?}");
        assert_eq!(read.map(|v| v.to_string()), rising);
    }

    #[test]
    fn offers_what_is_newer_and_a_beta_only_to_who_has_one() {
        let offered = |new: &str, this: &str| version(new).is_offered_to(version(this));
        for (new, this) in [
            ("0.1.0-beta.2", "0.1.0-beta.1"),
            ("0.1.0-beta.10", "0.1.0-beta.9"),
            ("0.1.0", "0.1.0-beta.1"),
            ("0.1.0", "0.1.0-beta.10"),
            ("0.2.0-beta.1", "0.1.0-beta.1"),
            ("0.2.0", "0.1.0"),
        ] {
            assert!(offered(new, this), "{new} to {this}");
            assert!(!offered(this, new), "{this} to {new}");
        }
        assert!(!offered("0.2.0-beta.1", "0.1.0"));
        assert!(!offered("0.1.0", "0.1.0"));
    }

    #[test]
    fn takes_no_other_form_for_a_version() {
        for text in [
            "",
            "0.3",
            "0.3.0.1",
            "v0.3.0",
            " 0.3.0",
            "0.3.0\n",
            "00.3.0",
            "0.03.0",
            "0.3.-1",
            "+0.3.0",
            "0.3.+1",
            "0.3.0-dev",
            "0.1.0-dev+abc",
            "0.3.0-beta",
            "0.3.0-beta.",
            "0.3.0-beta.0",
            "0.3.0-beta.01",
            "0.3.0-beta.1.2",
            "0.3.0-rc.1",
            "0.3.0+1",
            "0.3.100000",
            "0.3.٣",
            "0.3.0-beta.1-beta.2",
        ] {
            assert_eq!(Released::parse(text), None, "{text:?}");
        }
        assert!(Released::parse("0.3.99999-beta.99999").is_some());
    }

    #[test]
    fn reads_a_file_and_passes_over_a_field_it_doesnt_know() {
        let read = Latest::read(&file(|file| file["size"] = json!({"mac": 1}))).unwrap();
        assert_eq!(read.checked(), Ok(version("0.3.0")));
        assert_eq!(
            (read.date.as_str(), read.news.len(), read.holder.as_str()),
            ("2027-02-14", 2, "1.0")
        );
        assert_eq!(with("news", json!([])).map(|read| read.news), Ok(vec![]));
        assert!(with("date", json!("2028-02-29")).is_ok());
    }

    #[test]
    fn refuses_a_file_with_one_field_that_isnt_of_its_form() {
        let long = "x".repeat(NEWS_MAX_CHARS);
        assert!(with("news", json!([long, "é".repeat(NEWS_MAX_CHARS)])).is_ok());
        let cases = [
            ("version", json!("0.3.0-dev"), Unusable::Version),
            ("version", json!("0.3.0 `x`"), Unusable::Version),
            ("version", json!(3), Unusable::NotJson),
            ("version", json!(null), Unusable::NotJson),
            ("date", json!("2027-02-29"), Unusable::Date),
            ("date", json!("2027-2-14"), Unusable::Date),
            ("date", json!("14 February"), Unusable::Date),
            ("news", json!("one line"), Unusable::NotJson),
            (
                "news",
                json!(["a", "b", "c", "d", "e", "f"]),
                Unusable::News,
            ),
            ("news", json!([format!("{long}x")]), Unusable::News),
            ("news", json!([""]), Unusable::News),
            ("news", json!([" padded"]), Unusable::News),
            ("news", json!(["two\nlines"]), Unusable::News),
            ("news", json!(["\u{1b}[31mred"]), Unusable::News),
            ("news", json!(["a\u{202e}b"]), Unusable::News),
            ("news", json!(["a\u{200b}b"]), Unusable::News),
            ("news", json!(["a\u{e0041}b"]), Unusable::News),
            ("holder", json!("1"), Unusable::Holder),
            ("holder", json!("1.09"), Unusable::Holder),
            ("holder", json!("1.9.1"), Unusable::Holder),
            ("holder", json!("one"), Unusable::Holder),
        ];
        for (field, value, why) in cases {
            assert_eq!(with(field, value.clone()), Err(why), "{field}: {value}");
        }
    }

    #[test]
    fn refuses_what_is_no_file_of_ours() {
        let cut = file(|_| ());
        let cut = cut.get(..cut.len() - 1).unwrap();
        for bytes in [&b""[..], b"[]", b"null", b"Not Found", b"\xff\xfe{}", cut] {
            assert_eq!(Latest::read(bytes), Err(Unusable::NotJson), "{bytes:?}");
        }
        let mut padded = file(|_| ());
        padded.resize(LATEST_MAX_BYTES, b' ');
        assert!(Latest::read(&padded).is_ok());
        padded.push(b' ');
        assert_eq!(Latest::read(&padded), Err(Unusable::TooBig));
    }

    #[test]
    fn checks_again_what_was_read_before() {
        let read = Latest::read(&file(|_| ())).unwrap();
        let changed = Latest {
            news: vec!["a\u{202e}b".to_owned()],
            ..read.clone()
        };
        assert_eq!(
            (read.checked(), changed.checked()),
            (Ok(version("0.3.0")), Err(Unusable::News))
        );
    }

    proptest::proptest! {
        #[test]
        fn the_schema_s_pattern_takes_exactly_the_versions_that_are_released(
            text in r"[01v]?[0-9]{0,6}\.[0-9]{1,2}\.[0-9]{1,2}(\.1)?(-(beta|dev)(\.[0-9]{0,2})?)?\n?",
        ) {
            let pattern = regex_automata::meta::Regex::new(RELEASED_PATTERN).unwrap();
            proptest::prop_assert_eq!(
                pattern.is_match(&text),
                Released::parse(&text).is_some(),
                "{}",
                text
            );
        }
    }
}
