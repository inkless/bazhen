//! Paired devices as the HTTP listener sees them: the names they may take, and the streams each
//! holds open, which close when it is revoked or lapses.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use axum::extract::ws::close_code;
use base64::Engine as _;
use bazhen_protocol::text::trim;
use sha2::{Digest as _, Sha256};
use tokio_util::sync::CancellationToken;

const DEFAULT_NAME: &str = "Browser";
const NAME_MAX: usize = 64;

/// What is kept of a token: its SHA-256, in lowercase hex.
pub(crate) fn hash_token(token: &str) -> String {
    sha256_hex(token)
}

/// `text`'s SHA-256, in lowercase hex.
pub(crate) fn sha256_hex(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .fold(String::with_capacity(64), |mut hex, b| {
            let _ = write!(hex, "{b:02x}");
            hex
        })
}

/// A fresh token, as unpadded base64url.
pub(crate) fn token_of(random: [u8; 32]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(random)
}

/// A device name as it may be stored and shown: printable, trimmed, and not too long. Control
/// and format characters, bidi overrides among them, and the line and paragraph separators could
/// disguise a name or break the line it is shown on.
pub(crate) fn device_name(requested: Option<&str>) -> String {
    requested
        .and_then(printable_name)
        .unwrap_or_else(|| DEFAULT_NAME.to_owned())
}

/// `requested` as [`device_name`] has it; none where nothing of it shows.
pub(crate) fn printable_name(requested: &str) -> Option<String> {
    let printable: String = requested.chars().filter(|&c| !unprintable(c)).collect();
    let name = whole(trim(&printable), NAME_MAX);
    (!name.is_empty()).then(|| name.to_owned())
}

/// `\p{Cc}`, `\p{Cf}`, `\p{Zl}` and `\p{Zp}`.
pub(crate) fn unprintable(c: char) -> bool {
    control_or_format(c) || matches!(c, '\u{2028}' | '\u{2029}')
}

/// `\p{Cc}` and `\p{Cf}` (as of Unicode 16): control characters, and those that only shape the
/// text around them.
pub(crate) fn control_or_format(c: char) -> bool {
    c.is_control()
        || matches!(c as u32,
            0xad | 0x600..=0x605 | 0x61c | 0x6dd | 0x70f | 0x890..=0x891 | 0x8e2 | 0x180e
            | 0x200b..=0x200f | 0x202a..=0x202e | 0x2060..=0x2064 | 0x2066..=0x206f | 0xfeff
            | 0xfff9..=0xfffb | 0x110bd | 0x110cd | 0x13430..=0x1343f | 0x1bca0..=0x1bca3
            | 0x1d173..=0x1d17a | 0xe0001 | 0xe0020..=0xe007f)
}

/// At most `max` UTF-16 units of `text`, never half a surrogate pair.
pub fn whole(text: &str, max: usize) -> &str {
    let mut units = 0;
    for (at, c) in text.char_indices() {
        units += c.len_utf16();
        if units > max {
            return text.get(..at).unwrap_or(text);
        }
    }
    text
}

/// The streams each device holds open.
#[derive(Debug, Clone, Default)]
pub(crate) struct Holds {
    open: Arc<Mutex<Open>>,
}

#[derive(Debug, Default)]
struct Open {
    streams: HashMap<String, Vec<Cut>>,
    /// The devices revoked since the daemon started. The gate looks a device up before its
    /// stream is held, so one revoked between the two is refused its hold here.
    revoked: HashSet<String>,
}

/// How a device's stream ends: cut, when the device is revoked or lapses, or with the daemon. A
/// stream cut sends its device nothing more but a policy close, though the daemon then stops; one
/// the daemon ended first is never cut after, so it closes as the daemon's other streams do.
#[derive(Debug, Clone)]
pub(crate) struct Cut {
    ended: CancellationToken,
    cut: Arc<AtomicBool>,
}

impl Cut {
    fn new(ended: CancellationToken) -> Self {
        Self {
            ended,
            cut: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Cuts the stream, unless it has already ended.
    fn cut(&self) {
        if !self.ended.is_cancelled() {
            self.cut.store(true, Ordering::Release);
        }
        self.ended.cancel();
    }

    /// Whether the stream's device was revoked or lapsed: once it is, the stream's device is sent
    /// nothing more but its close.
    pub(crate) fn is_cut(&self) -> bool {
        self.cut.load(Ordering::Acquire)
    }

    /// Whether the stream has ended, cut or with the daemon.
    pub(crate) fn has_ended(&self) -> bool {
        self.ended.is_cancelled()
    }

    /// Resolves once the stream has ended, cut or with the daemon.
    pub(crate) async fn ended(&self) {
        self.ended.cancelled().await;
    }

    /// The close an ended stream is sent: a policy close if it was cut, so the page doesn't open
    /// it again, else the daemon's going away.
    pub(crate) fn close_code(&self) -> u16 {
        if self.is_cut() {
            close_code::POLICY
        } else {
            close_code::AWAY
        }
    }
}

/// A stream's place among its device's: dropped as the stream ends.
#[derive(Debug)]
pub(crate) struct Hold {
    cut: Cut,
}

impl Drop for Hold {
    fn drop(&mut self) {
        // A closed stream's entry reads as gone: each change of the map prunes it.
        self.cut.ended.cancel();
    }
}

impl Holds {
    /// A stream `device` opens, ending with `until` or when the device is closed out.
    pub(crate) fn hold(&self, device: &str, until: &CancellationToken) -> Hold {
        let cut = Cut::new(until.child_token());
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        if open.revoked.contains(device) {
            cut.cut();
            return Hold { cut };
        }
        open.streams.retain(|_, streams| {
            streams.retain(|stream| !stream.has_ended());
            !streams.is_empty()
        });
        open.streams
            .entry(device.to_owned())
            .or_default()
            .push(cut.clone());
        Hold { cut }
    }

    /// Ends every stream `device` holds, and any it goes on to open.
    pub(crate) fn revoke(&self, device: &str) {
        let streams = {
            let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
            open.revoked.insert(device.to_owned());
            open.streams.remove(device)
        };
        for stream in streams.unwrap_or_default() {
            stream.cut();
        }
    }

    /// Ends every stream `device` holds, as it lapsed. It may open others once it is paired again.
    pub(crate) fn end(&self, device: &str) {
        let open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        for stream in open.streams.get(device).into_iter().flatten() {
            stream.cut();
        }
    }

    /// The devices holding a stream open.
    pub(crate) fn devices(&self) -> Vec<String> {
        let open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        open.streams
            .iter()
            .filter(|(_, streams)| streams.iter().any(|stream| !stream.has_ended()))
            .map(|(id, _)| id.clone())
            .collect()
    }
}

/// How the stream held for `hold` ends, which it does when the hold does.
impl Hold {
    pub(crate) fn cut(&self) -> &Cut {
        &self.cut
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mints_a_token_as_unpadded_base64url() {
        let mut random = [0u8; 32];
        random[..6].copy_from_slice(&[0xfb, 0xff, 0xbf, 0x00, 0x10, 0x83]);
        random[31] = 0xff;
        let token = token_of(random);
        assert_eq!(
            (token.len(), token.get(..8), token.get(40..),),
            (43, Some("-_-_ABCD"), Some("AP8"))
        );
    }

    #[test]
    fn hashes_a_token_as_sha256_hex() {
        assert_eq!(
            hash_token("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn names_a_device_printably_and_briefly() {
        let long = "é".repeat(70);
        let astral = format!("{}😀", "a".repeat(63));
        assert_eq!(
            [
                device_name(Some("  Phone\u{202e}\u{7}\n ")),
                device_name(Some("\u{200b} \u{feff}")),
                device_name(None),
                device_name(Some(&long)),
                device_name(Some(&astral)),
                device_name(Some("a\u{2028}b\u{ad}c")),
                device_name(Some("\u{85} Tablet \u{85}")),
            ],
            [
                "Phone".to_owned(),
                "Browser".to_owned(),
                "Browser".to_owned(),
                "é".repeat(64),
                "a".repeat(63),
                "abc".to_owned(),
                "Tablet".to_owned(),
            ]
        );
    }

    #[test]
    fn closes_a_devices_streams_as_it_lapses_and_lets_it_open_others_until_it_is_revoked() {
        let holds = Holds::default();
        let stop = CancellationToken::new();
        let lapsed = holds.hold("dev_a", &stop);
        let other = holds.hold("dev_b", &stop);
        holds.end("dev_a");
        let again = holds.hold("dev_a", &stop);
        let after_lapse = [lapsed.cut().has_ended(), again.cut().has_ended()];
        holds.revoke("dev_a");
        assert_eq!(
            (
                after_lapse,
                again.cut().has_ended(),
                other.cut().has_ended(),
                holds.devices()
            ),
            ([true, false], true, false, vec!["dev_b".to_owned()])
        );
    }

    #[test]
    fn a_stream_held_after_its_device_is_revoked_is_ended_as_it_opens() {
        // The gate looked the device up before the revoke; its stream asks to be held after.
        let holds = Holds::default();
        let stop = CancellationToken::new();
        holds.revoke("dev_a");
        let late = holds.hold("dev_a", &stop);
        let other = holds.hold("dev_b", &stop);
        assert_eq!(
            (
                late.cut().has_ended(),
                late.cut().close_code(),
                other.cut().has_ended(),
                holds.devices()
            ),
            (true, close_code::POLICY, false, vec!["dev_b".to_owned()])
        );
    }

    #[test]
    fn closes_a_stream_cut_as_its_device_s_though_the_daemon_stops_after() {
        let holds = Holds::default();
        let stop = CancellationToken::new();
        let revoked = holds.hold("dev_a", &stop);
        let lapsed = holds.hold("dev_b", &stop);
        let late = holds.hold("dev_c", &stop);
        let kept = holds.hold("dev_d", &stop);
        holds.revoke("dev_a");
        holds.end("dev_b");
        stop.cancel();
        holds.revoke("dev_c");
        let closes = [&revoked, &lapsed, &late, &kept].map(|hold| hold.cut().close_code());
        let cut = [&revoked, &lapsed, &late, &kept].map(|hold| hold.cut().is_cut());
        assert_eq!(
            (closes, cut),
            (
                [
                    close_code::POLICY,
                    close_code::POLICY,
                    close_code::AWAY,
                    close_code::AWAY
                ],
                [true, true, false, false]
            )
        );
    }

    #[test]
    fn a_held_stream_ends_with_the_daemon_and_leaves_when_it_ends() {
        let holds = Holds::default();
        let stop = CancellationToken::new();
        let first = holds.hold("dev_a", &stop);
        let second = holds.hold("dev_b", &stop);
        drop(first);
        let after_drop = holds.devices();
        stop.cancel();
        assert_eq!(
            (after_drop, second.cut().has_ended()),
            (vec!["dev_b".to_owned()], true)
        );
    }
}
