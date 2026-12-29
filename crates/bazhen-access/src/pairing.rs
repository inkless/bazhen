//! The one live pairing code, held as its hash. Nothing here is persisted: a restarted daemon has
//! no code until `bazhen devices pair` asks for one.
//!
//! A code isn't guarded against guessing but by its length: at 10,000 tries a second it would be
//! guessed once in 375 million codes. Tries aren't counted, so whoever sends wrong codes can't keep
//! the person who types the right one from pairing.

use std::collections::VecDeque;
use std::io::Read as _;

/// How long a code works.
pub const CODE_LIFETIME_MS: i64 = 5 * 60 * 1000;
/// The code's letters: base32's, so each random byte's low five bits pick one without bias.
const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
const CODE_LENGTH: usize = bazhen_protocol::notices::PAIRING_CODE_LENGTH;

#[derive(Debug)]
struct LiveCode {
    /// The code's SHA-256, as hex.
    hash: String,
    expires_at: i64,
}

/// How many codes before the live one are still told from a wrong one.
const REMEMBERED: usize = 8;
/// How long a code was in the builds before this one's.
const OLDER_LENGTH: usize = 8;

/// Why a code pairs nothing, in the words the pairing form shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NotTaken {
    #[error(
        "No code is waiting at this Bazhen. Yours may be from another computer: run `bazhen devices \
         pair` on the one this page comes from, and enter the code it prints."
    )]
    NoneWaiting,
    #[error(
        "That code ran out: it works for 5 minutes. Run `bazhen devices pair` again for a new one."
    )]
    RanOut,
    #[error("That code was used already. Run `bazhen devices pair` again for a new one.")]
    Used,
    #[error(
        "A newer code took that one's place. Enter the last one that `bazhen devices pair` printed."
    )]
    Replaced,
    #[error(
        "That code has 8 characters, as an older Bazhen's do, and this one's have 10. Run `bazhen \
         devices pair` on the computer this page comes from."
    )]
    Older,
    #[error(
        "That isn't the code this Bazhen gave. Compare it with the last one that `bazhen devices \
         pair` printed on the computer this page comes from."
    )]
    Wrong,
}

impl NotTaken {
    /// The same for the log.
    pub fn logged(self) -> &'static str {
        match self {
            Self::NoneWaiting => "no code is waiting here, so its code may be another computer's",
            Self::RanOut => "its code ran out",
            Self::Used => "its code was used already",
            Self::Replaced => "a newer code took the place of its code",
            Self::Older => "its code is as long as those of an older Bazhen",
            Self::Wrong => "its code isn't the one given here",
        }
    }
}

/// The live code, and what became of the last ones before it. Times are milliseconds on a clock
/// that only runs forward, given by the caller, so stepping the wall clock doesn't stretch it.
#[derive(Debug, Default)]
pub struct PairingCodes {
    live: Option<LiveCode>,
    /// Each by its hash, the newest last.
    past: VecDeque<(String, NotTaken)>,
}

fn digest(code: &str) -> String {
    crate::devices::hash_token(code)
}

/// Equal in time whatever the text, for two hashes of one length: `subtle` compares every byte
/// behind an optimization barrier, so the comparison says nothing of where they differ.
pub fn same(a: &str, b: &str) -> bool {
    use subtle::ConstantTimeEq as _;
    bool::from(a.as_bytes().ct_eq(b.as_bytes()))
}

/// What a person might type for a code: any case, with spaces or dashes between the groups, and the
/// digits no code has for the letters they look like. The spaces are JavaScript's `\s`, which is
/// Unicode's white space and the BOM.
pub(crate) fn normalize_code(typed: &str) -> String {
    typed
        .chars()
        .filter(|&c| !is_dash(c) && !c.is_whitespace() && c != '\u{feff}')
        .flat_map(char::to_uppercase)
        .map(|c| match c {
            '0' => 'O',
            '1' => 'I',
            '8' => 'B',
            c => c,
        })
        .collect()
}

/// Whether `c` is a dash of any length: a phone's keyboard may put a longer one than was typed.
fn is_dash(c: char) -> bool {
    matches!(
        c,
        '-' | '\u{ad}' | '\u{2010}'
            ..='\u{2015}' | '\u{2212}' | '\u{fe58}' | '\u{fe63}' | '\u{ff0d}'
    )
}

/// A fresh code, from `random`'s bytes.
fn code_from(random: [u8; CODE_LENGTH]) -> String {
    random
        .iter()
        .filter_map(|&b| ALPHABET.get(usize::from(b & 31)).copied().map(char::from))
        .collect()
}

/// `N` random bytes, from the system.
///
/// # Errors
///
/// The system's, when it gives none.
pub fn random_bytes<const N: usize>() -> std::io::Result<[u8; N]> {
    let mut bytes = [0u8; N];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes)
}

impl PairingCodes {
    /// A new code, replacing any earlier one.
    ///
    /// # Errors
    ///
    /// The system's, when it gives no random bytes.
    pub fn issue(&mut self, now: i64) -> std::io::Result<String> {
        Ok(self.issue_from(now, random_bytes()?))
    }

    fn issue_from(&mut self, now: i64, random: [u8; CODE_LENGTH]) -> String {
        let code = code_from(random);
        if let Some(old) = self.live.take() {
            let end = if now < old.expires_at {
                NotTaken::Replaced
            } else {
                NotTaken::RanOut
            };
            self.remember(old.hash, end);
        }
        self.live = Some(LiveCode {
            hash: digest(&code),
            expires_at: now + CODE_LIFETIME_MS,
        });
        code
    }

    fn remember(&mut self, hash: String, end: NotTaken) {
        self.past.push_back((hash, end));
        if self.past.len() > REMEMBERED {
            self.past.pop_front();
        }
    }

    /// Takes `typed` where it is the live code, which that uses up.
    ///
    /// # Errors
    ///
    /// Why the code isn't taken.
    pub fn take(&mut self, typed: &str, now: i64) -> Result<(), NotTaken> {
        let typed = normalize_code(typed);
        // Hashing both sides gives equal lengths, so the comparison's time says nothing of the
        // code.
        let hash = digest(&typed);
        let is_waiting = match &self.live {
            Some(live) if same(&hash, &live.hash) => {
                if now >= live.expires_at {
                    return Err(NotTaken::RanOut);
                }
                self.live = None;
                self.remember(hash, NotTaken::Used);
                return Ok(());
            }
            Some(live) => now < live.expires_at,
            None => false,
        };
        if let Some((_, end)) = self.past.iter().find(|(past, _)| same(&hash, past)) {
            return Err(*end);
        }
        Err(if typed.chars().count() == OLDER_LENGTH {
            NotTaken::Older
        } else if is_waiting {
            NotTaken::Wrong
        } else {
            NotTaken::NoneWaiting
        })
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
            [
                vec![Ok(()), Err(NotTaken::Used)],
                vec![Ok(())],
                vec![Err(NotTaken::RanOut)]
            ]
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
            ("ABCDE34567".to_owned(), Ok(()))
        );
    }

    #[test]
    fn a_new_code_replaces_the_old_one() {
        let (mut codes, old) = issued();
        let new = codes.issue_from(T0, [9; CODE_LENGTH]);
        assert_eq!(
            [codes.take(&old, T0), codes.take(&new, T0)],
            [Err(NotTaken::Replaced), Ok(())]
        );
    }

    #[test]
    fn no_code_issued_fails_every_attempt() {
        assert_eq!(
            PairingCodes::default().take("AAAAAAAAAA", T0),
            Err(NotTaken::NoneWaiting)
        );
    }

    #[test]
    fn a_right_code_is_taken_after_any_number_of_wrong_ones() {
        let (mut codes, code) = issued();
        for wrong in 0..1000 {
            assert!(codes.take(&format!("WRONG{wrong}"), T0).is_err());
        }
        assert_eq!(codes.take(&code, T0), Ok(()));
    }

    #[test]
    fn a_code_is_read_with_any_dash_and_with_the_digits_it_has_none_of_as_letters() {
        for dash in "-\u{ad}\u{2010}\u{2011}\u{2012}\u{2013}\u{2014}\u{2015}\u{2212}\u{fe58}\u{fe63}\u{ff0d}".chars() {
            assert_eq!(normalize_code(&format!("ABCDE{dash}34567")), "ABCDE34567", "{dash:?}");
        }
        assert_eq!(normalize_code("0i18b-23456"), "OIIBB23456");
    }

    /// The code typed is another Bazhen's in each.
    #[test]
    fn a_code_never_given_here_is_told_by_whether_one_waits_and_by_its_length() {
        let (mut codes, _) = issued();
        let mut none = PairingCodes::default();
        assert_eq!(
            [
                codes.take("ZZZZZ-ZZZZZ", T0),
                codes.take("ZZZZZ-ZZZZZ", T0 + CODE_LIFETIME_MS),
                none.take("ZZZZZ-ZZZZZ", T0),
                codes.take("ZZZZ-ZZZZ", T0),
                none.take("zzzz-zzzz", T0),
            ]
            .map(Result::unwrap_err),
            [
                NotTaken::Wrong,
                NotTaken::NoneWaiting,
                NotTaken::NoneWaiting,
                NotTaken::Older,
                NotTaken::Older,
            ]
        );
    }

    #[test]
    fn the_last_codes_given_are_told_from_a_wrong_one_and_older_ones_are_forgotten() {
        let mut codes = PairingCodes::default();
        let given: Vec<String> = (0..10)
            .map(|n| codes.issue_from(T0, [n; CODE_LENGTH]))
            .collect();
        let late = T0 + CODE_LIFETIME_MS;
        let last = codes.issue_from(late, [20; CODE_LENGTH]);
        let ends: Vec<_> = given.iter().map(|code| codes.take(code, late)).collect();
        assert_eq!(
            ends,
            [
                vec![Err(NotTaken::Wrong); 2],
                vec![Err(NotTaken::Replaced); 7],
                vec![Err(NotTaken::RanOut)],
            ]
            .concat()
        );
        assert_eq!(codes.take(&last, late), Ok(()));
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
