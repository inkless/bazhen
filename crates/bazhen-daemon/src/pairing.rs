//! The one live pairing code, held as its hash. Nothing here is persisted: a restarted daemon has
//! no code until `bazhen devices pair` asks for one.
//!
//! A code isn't guarded against guessing but by its length: at 10,000 tries a second it would be
//! guessed once in 375 million codes. Tries aren't counted, so whoever sends wrong codes can't keep
//! the person who types the right one from pairing.

use std::io::Read as _;

/// How long a code works.
pub(crate) const CODE_LIFETIME_MS: i64 = 5 * 60 * 1000;
/// The code's letters: base32's, so each random byte's low five bits pick one without bias.
const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
const CODE_LENGTH: usize = bazhen_protocol::notices::PAIRING_CODE_LENGTH;

#[derive(Debug)]
struct LiveCode {
    /// The code's SHA-256, as hex.
    hash: String,
    expires_at: i64,
}

/// The live code. Times are milliseconds on a clock that only runs forward, given by the caller,
/// so stepping the wall clock doesn't stretch it.
#[derive(Debug, Default)]
pub(crate) struct PairingCodes {
    live: Option<LiveCode>,
}

fn digest(code: &str) -> String {
    crate::devices::hash_token(code)
}

/// Equal in time whatever the text, for two hashes of one length: `subtle` compares every byte
/// behind an optimization barrier, so the comparison says nothing of where they differ.
pub(crate) fn same(a: &str, b: &str) -> bool {
    use subtle::ConstantTimeEq as _;
    bool::from(a.as_bytes().ct_eq(b.as_bytes()))
}

/// What a person might type for a code: any case, with spaces or dashes between the groups. The
/// spaces are JavaScript's `\s`, which is Unicode's white space and the BOM.
pub(crate) fn normalize_code(typed: &str) -> String {
    typed
        .chars()
        .filter(|&c| c != '-' && !c.is_whitespace() && c != '\u{feff}')
        .flat_map(char::to_uppercase)
        .collect()
}

/// A fresh code, from `random`'s bytes.
fn code_from(random: [u8; CODE_LENGTH]) -> String {
    random
        .iter()
        .filter_map(|&b| ALPHABET.get(usize::from(b & 31)).copied().map(char::from))
        .collect()
}

pub(crate) fn random_bytes<const N: usize>() -> std::io::Result<[u8; N]> {
    let mut bytes = [0u8; N];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes)
}

impl PairingCodes {
    /// A new code, replacing any earlier one.
    pub(crate) fn issue(&mut self, now: i64) -> std::io::Result<String> {
        Ok(self.issue_from(now, random_bytes()?))
    }

    fn issue_from(&mut self, now: i64, random: [u8; CODE_LENGTH]) -> String {
        let code = code_from(random);
        self.live = Some(LiveCode {
            hash: digest(&code),
            expires_at: now + CODE_LIFETIME_MS,
        });
        code
    }

    /// Whether `typed` is the live code, which a match uses up.
    pub(crate) fn take(&mut self, typed: &str, now: i64) -> bool {
        // Hashing both sides gives equal lengths, so the comparison's time says nothing of the
        // code.
        let typed = digest(&normalize_code(typed));
        let matches = self
            .live
            .as_ref()
            .is_some_and(|live| now < live.expires_at && same(&typed, &live.hash));
        if matches {
            self.live = None;
        }
        matches
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: i64 = 1_800_000_000_000;

    fn issued() -> (PairingCodes, String) {
        let mut codes = PairingCodes::default();
        let code = codes.issue_from(T0, [0, 1, 2, 3, 4, 27, 28, 29, 30, 31]);
        (codes, code)
    }

    #[test]
    fn a_code_is_ten_letters_of_base32_read_from_each_bytes_low_bits() {
        assert_eq!(
            (issued().1, code_from([32, 255, 64, 96, 0, 0, 0, 0, 0, 0])),
            ("ABCDE34567".to_owned(), "A7AAAAAAAA".to_owned())
        );
    }

    #[test]
    fn a_code_works_once_and_lives_five_minutes() {
        let taken = |at: &[i64]| {
            let (mut codes, code) = issued();
            at.iter()
                .map(|at| codes.take(&code, T0 + at))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            [
                taken(&[0, 1]),
                taken(&[CODE_LIFETIME_MS - 1]),
                taken(&[CODE_LIFETIME_MS])
            ],
            [vec![true, false], vec![true], vec![false]]
        );
    }

    #[test]
    fn a_code_is_read_in_any_case_with_spaces_or_dashes_between_its_groups() {
        let (mut codes, _) = issued();
        assert_eq!(
            (
                normalize_code(" abcde-34\u{a0}567\t"),
                codes.take("abcde-34567", T0),
            ),
            ("ABCDE34567".to_owned(), true)
        );
    }

    #[test]
    fn a_new_code_replaces_the_old_one() {
        let (mut codes, old) = issued();
        let new = codes.issue_from(T0, [9; CODE_LENGTH]);
        assert_eq!([codes.take(&old, T0), codes.take(&new, T0)], [false, true]);
    }

    #[test]
    fn no_code_issued_fails_every_attempt() {
        assert!(!PairingCodes::default().take("AAAAAAAAAA", T0));
    }

    #[test]
    fn a_right_code_is_taken_after_any_number_of_wrong_ones() {
        let (mut codes, code) = issued();
        for wrong in 0..1000 {
            assert!(!codes.take(&format!("WRONG{wrong}"), T0));
        }
        assert!(codes.take(&code, T0));
    }

    #[test]
    fn hashes_compare_equal_only_when_every_byte_does() {
        let a = digest("A");
        let mut b = a.clone();
        b.replace_range(63.., if a.ends_with('0') { "1" } else { "0" });
        assert_eq!(
            (
                same(&a, &a),
                same(&a, &b),
                same(&a, a.get(1..).unwrap_or_default())
            ),
            (true, false, false)
        );
    }
}
