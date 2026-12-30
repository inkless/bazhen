//! What lets a paired device's requests in: the nonces its proofs are made for, the passes given
//! for them, and the tickets that open one file by a link. All of it is in memory only, so a
//! restart ends every one. A pass and a ticket are 32 random bytes, kept as their hash.
//!
//! Times are milliseconds on a clock that only runs forward, given by the caller.

use std::collections::HashMap;
use std::fmt;
use std::io;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use bazhen_protocol::ids::DeviceId;
use bazhen_secret::{hash_token, random_bytes, token_of};
use graviola::hashing::{Sha256, hmac::Hmac};

use crate::identity::Caller;

/// How long a pass lets its device in.
pub const PASS_LIFETIME_MS: u32 = 10 * 60 * 1000;
/// How long a nonce waits for its proof.
const NONCE_LIFETIME_MS: i64 = 30 * 1000;
/// How long a ticket opens its file. The page asks for another before then.
const TICKET_LIFETIME_MS: i64 = 60 * 1000;

/// A nonce's parts: random bytes that make it one of a kind, when it was given, and the code that
/// says this daemon gave it.
const UNIQUE: usize = 16;
const GIVEN: usize = 8;

/// The nonces, passes and tickets in force.
#[derive(Clone, Default)]
pub struct Passes(Arc<Mutex<InForce>>);

#[derive(Default)]
struct InForce {
    /// Makes the code this daemon's nonces are told by, of a secret drawn as the first is asked for.
    codes: Option<Hmac<Sha256>>,
    /// The nonces used and not yet too old, each with when it is. None is kept before its use, so
    /// asking for many fills nothing.
    used: HashMap<String, i64>,
    passes: HashMap<String, (Held, i64)>,
    /// The file each ticket opens.
    tickets: HashMap<String, (String, i64)>,
}

/// Whoever reads one of these may use it, so none is shown.
impl fmt::Debug for Passes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Passes").finish_non_exhaustive()
    }
}

/// Whose a pass is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    pub device: DeviceId,
    /// The one origin it counts at; any, for the desktop app's, here or on another computer.
    pub origin: Option<String>,
}

impl Passes {
    fn in_force(&self) -> MutexGuard<'_, InForce> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Forgets all of it, as a restart does.
    #[cfg(feature = "testing")]
    pub fn forget(&self) {
        *self.in_force() = InForce::default();
    }

    /// A nonce for one proof. Not to be called where `proof::can_check` is false.
    ///
    /// # Errors
    ///
    /// The system's, when it gives no random bytes.
    pub fn nonce(&self, now: i64) -> io::Result<String> {
        let mut in_force = self.in_force();
        let mut code = match &in_force.codes {
            Some(codes) => codes.clone(),
            None => in_force
                .codes
                .insert(Hmac::new(random_bytes::<32>()?))
                .clone(),
        };
        let mut nonce = random_bytes::<UNIQUE>()?.to_vec();
        nonce.extend(now.to_be_bytes());
        code.update(&nonce);
        nonce.extend(code.finish().as_ref());
        Ok(URL_SAFE_NO_PAD.encode(nonce))
    }

    /// Uses `nonce` up, and says whether it counted: this daemon gave it, not too long ago, and it
    /// wasn't used before. Not to be called where `proof::can_check` is false.
    pub fn spend(&self, nonce: &str, now: i64) -> bool {
        let Ok(nonce) = URL_SAFE_NO_PAD.decode(nonce) else {
            return false;
        };
        let mut in_force = self.in_force();
        let (Some(mut code), Some((said, told))) = (
            in_force.codes.clone(),
            nonce.split_at_checked(UNIQUE + GIVEN),
        ) else {
            return false;
        };
        code.update(said);
        if code.verify(told).is_err() {
            return false;
        }
        let Some(given) = said.last_chunk::<GIVEN>().copied().map(i64::from_be_bytes) else {
            return false;
        };
        let ends = given.saturating_add(NONCE_LIFETIME_MS);
        in_force.used.retain(|_, ends| now < *ends);
        // Encoded anew, so one nonce has one text here however it was sent.
        let used = URL_SAFE_NO_PAD.encode(&nonce);
        now < ends && in_force.used.insert(used, ends).is_none()
    }

    /// A pass for `held`.
    ///
    /// # Errors
    ///
    /// The system's, when it gives no random bytes.
    pub fn give(&self, held: Held, now: i64) -> io::Result<String> {
        let pass = token_of(random_bytes()?);
        let mut in_force = self.in_force();
        in_force.passes.retain(|_, (_, ends)| now < *ends);
        let ends = now.saturating_add(i64::from(PASS_LIFETIME_MS));
        in_force.passes.insert(hash_token(&pass), (held, ends));
        Ok(pass)
    }

    /// Whose `pass` is, while it is good.
    pub fn held(&self, pass: &str, now: i64) -> Option<Held> {
        let in_force = self.in_force();
        let (held, ends) = in_force.passes.get(&hash_token(pass))?;
        (now < *ends).then(|| held.clone())
    }

    /// Whose `pass` is, while it is good, and the caller its request has: the human.
    #[must_use]
    pub fn lets_in(&self, pass: &str, now: i64) -> Option<(Held, Caller)> {
        self.held(pass, now).map(|held| (held, Caller(None)))
    }

    /// The caller of a request for the file at `address` by `ticket`, while the ticket opens it: the
    /// human.
    #[must_use]
    pub fn lets_fetch(&self, ticket: &str, address: &str, now: i64) -> Option<Caller> {
        self.opens(ticket, address, now).then_some(Caller(None))
    }

    /// A ticket to the file at `address`, as a request's path names it.
    ///
    /// # Errors
    ///
    /// The system's, when it gives no random bytes.
    pub fn ticket(&self, address: &str, now: i64) -> io::Result<String> {
        let ticket = token_of(random_bytes()?);
        let mut in_force = self.in_force();
        in_force.tickets.retain(|_, (_, ends)| now < *ends);
        let ends = now.saturating_add(TICKET_LIFETIME_MS);
        in_force
            .tickets
            .insert(hash_token(&ticket), (address.to_owned(), ends));
        Ok(ticket)
    }

    /// Whether `ticket` opens the file at `address`, which it does as often as asked while good: a
    /// browser may fetch a link twice.
    pub fn opens(&self, ticket: &str, address: &str, now: i64) -> bool {
        self.in_force()
            .tickets
            .get(&hash_token(ticket))
            .is_some_and(|(theirs, ends)| theirs == address && now < *ends)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: i64 = 1_000_000;

    fn phone() -> Held {
        Held {
            device: DeviceId::mint(1, [7; 16]),
            origin: Some("https://bazhen.example.com".to_owned()),
        }
    }

    #[test]
    fn takes_a_nonce_once_and_within_30_seconds() {
        let passes = Passes::default();
        let [first, late] = [0, 1].map(|_| passes.nonce(T0).unwrap());
        assert_ne!(first, late);
        let end = T0 + NONCE_LIFETIME_MS;
        assert_eq!(
            [
                passes.spend(&first, end - 1),
                passes.spend(&first, end - 1),
                passes.spend(&late, end),
            ],
            [true, false, false]
        );
    }

    #[test]
    fn takes_no_nonce_another_start_gave_or_that_was_changed() {
        let passes = Passes::default();
        let nonce = passes.nonce(T0).unwrap();
        let theirs = Passes::default().nonce(T0).unwrap();
        // The bytes that say when it was given, a day on.
        let mut later = URL_SAFE_NO_PAD.decode(&nonce).unwrap();
        later[UNIQUE + 3] ^= 1;
        let later = URL_SAFE_NO_PAD.encode(later);
        let short = nonce.get(..70).unwrap();
        for bad in [theirs.as_str(), &later, "", "n", short] {
            assert!(!passes.spend(bad, T0), "{bad}");
        }
        assert!(passes.spend(&nonce, T0));
    }

    #[test]
    fn keeps_no_nonce_before_its_use_and_forgets_a_used_one_once_too_old() {
        let passes = Passes::default();
        let nonces: Vec<_> = (0..9).map(|_| passes.nonce(T0).unwrap()).collect();
        assert_eq!(passes.in_force().used.len(), 0);
        for nonce in &nonces {
            assert!(passes.spend(nonce, T0));
        }
        assert_eq!(passes.in_force().used.len(), 9);
        let next = passes.nonce(T0 + NONCE_LIFETIME_MS).unwrap();
        assert!(passes.spend(&next, T0 + NONCE_LIFETIME_MS));
        assert_eq!(passes.in_force().used.len(), 1);
    }

    #[test]
    fn lets_a_device_in_by_its_pass_for_10_minutes_until_a_restart() {
        let passes = Passes::default();
        let pass = passes.give(phone(), T0).unwrap();
        let end = T0 + i64::from(PASS_LIFETIME_MS);
        assert_eq!(passes.held(&pass, end - 1), Some(phone()));
        assert_eq!(passes.held(&pass, end), None);
        assert_eq!(passes.held("another", T0), None);
        assert_eq!(Passes::default().held(&pass, T0), None);
    }

    #[test]
    fn opens_only_its_own_file_by_a_ticket_and_for_a_minute() {
        let passes = Passes::default();
        let ticket = passes.ticket("a/b.md", T0).unwrap();
        let end = T0 + TICKET_LIFETIME_MS;
        assert_eq!(
            [
                passes.opens(&ticket, "a/b.md", T0),
                passes.opens(&ticket, "a/b.md", end - 1),
                passes.opens(&ticket, "a/b.md", end),
                passes.opens(&ticket, "a/c.md", T0),
                passes.opens("another", "a/b.md", T0),
            ],
            [true, true, false, false, false]
        );
    }

    #[test]
    fn shows_none_of_what_it_keeps() {
        let passes = Passes::default();
        let pass = passes.give(phone(), T0).unwrap();
        passes.ticket(&pass, T0).unwrap();
        assert_eq!(format!("{passes:?}"), "Passes { .. }");
    }
}
