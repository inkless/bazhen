//! How the daemon makes a secret, what it keeps of one, and how it compares two: the same four
//! functions for a device's token, an agent's, a shell's, a view's and a pairing code. Whose a
//! secret is, where it is kept and what it opens are its users' to say.

use std::fmt::Write as _;
use std::io::Read as _;

use base64::Engine as _;
use sha2::{Digest as _, Sha256};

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

/// A fresh token, as unpadded base64url.
pub fn token_of(random: [u8; 32]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(random)
}

/// What is kept of a token: its SHA-256, in lowercase hex. It takes any text, so what a person
/// confirmed of a plugin is told from a change of it by the same.
pub fn hash_token(token: &str) -> String {
    Sha256::digest(token.as_bytes())
        .iter()
        .fold(String::with_capacity(64), |mut hex, b| {
            let _ = write!(hex, "{b:02x}");
            hex
        })
}

/// Equal in time whatever the text, for two hashes of one length: `subtle` compares every byte
/// behind an optimization barrier, so the comparison says nothing of where they differ.
pub fn same(a: &str, b: &str) -> bool {
    use subtle::ConstantTimeEq as _;
    bool::from(a.as_bytes().ct_eq(b.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_other_bytes_each_time() {
        let drawn = [(); 2].map(|()| random_bytes::<32>().unwrap());
        assert_ne!(drawn[0], drawn[1]);
    }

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
    fn hashes_compare_equal_only_when_every_byte_does() {
        let a = hash_token("A");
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
