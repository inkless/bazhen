//! A `DPoP` proof (RFC 9449 §4), which a paired device sends to show that it holds its key: a JWT the
//! key signed, for one request and one nonce. Only the one form our own clients send is taken:
//! ES256, with a P-256 key and nothing of its private part.

use std::fmt;
use std::sync::LazyLock;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use graviola::hashing::Sha256;
use graviola::signing::ecdsa::{P256, VerifyingKey};
use serde::Deserialize;
use serde::de::DeserializeOwned;

/// The longest proof read; one of ours is under 600 bytes.
pub const PROOF_MAX: usize = 2048;

/// What a proof that holds says.
#[derive(Clone, PartialEq, Eq)]
pub struct Proof {
    /// The key that signed it, a P-256 point, uncompressed (SEC 1 §2.3.3): 4, then x and y.
    pub key: [u8; 65],
    /// The nonce it was made for. Whoever gave the nonce out says whether it still counts.
    pub nonce: String,
}

impl fmt::Debug for Proof {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Proof").finish_non_exhaustive()
    }
}

/// Why a proof isn't taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("{}", self.why())]
pub enum Refused {
    TooLong,
    Malformed,
    AnotherKind,
    Unsigned,
    AnotherRequest,
}

impl Refused {
    /// The same in words, which quote nothing of the proof.
    #[must_use]
    pub const fn why(self) -> &'static str {
        match self {
            Self::TooLong => "the proof is too long",
            Self::Malformed => "the proof can't be read",
            Self::AnotherKind => "the proof is of a kind Bazhen doesn't take",
            Self::Unsigned => "the proof's signature doesn't hold",
            Self::AnotherRequest => "the proof is for another request",
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    typ: String,
    alg: String,
    jwk: Jwk,
}

/// A key's private part is a field this doesn't know, so a proof that holds one is refused.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Jwk {
    kty: String,
    crv: String,
    x: String,
    y: String,
}

#[derive(Deserialize)]
struct Claims {
    jti: String,
    htm: String,
    htu: String,
    /// Required, and not judged: a device's clock may be wrong, and the nonce says when.
    #[serde(rename = "iat")]
    _iat: serde_json::Number,
    nonce: String,
}

/// Reads and checks `proof` as one for a `POST` to `url`.
///
/// # Errors
///
/// [`Refused`], when it isn't one a device's key signed for that request.
pub fn check(proof: &str, url: &str) -> Result<Proof, Refused> {
    if proof.len() > PROOF_MAX {
        return Err(Refused::TooLong);
    }
    let (signed, signature) = proof.rsplit_once('.').ok_or(Refused::Malformed)?;
    let (header, claims) = signed.split_once('.').ok_or(Refused::Malformed)?;
    let header: Header = part(header, Refused::AnotherKind)?;
    if header.typ != "dpop+jwt" || header.alg != "ES256" {
        return Err(Refused::AnotherKind);
    }
    if header.jwk.kty != "EC" || header.jwk.crv != "P-256" {
        return Err(Refused::AnotherKind);
    }
    let key = point(&header.jwk)?;
    let signature = decoded(signature)?;
    VerifyingKey::<P256>::from_x962_uncompressed(&key)
        .and_then(|by| by.verify::<Sha256>(&[signed.as_bytes()], &signature))
        .map_err(|_| Refused::Unsigned)?;
    let claims: Claims = part(claims, Refused::Malformed)?;
    if claims.jti.is_empty() {
        return Err(Refused::Malformed);
    }
    if claims.htm != "POST" || claims.htu != url {
        return Err(Refused::AnotherRequest);
    }
    Ok(Proof {
        key,
        nonce: claims.nonce,
    })
}

fn decoded(text: &str) -> Result<Vec<u8>, Refused> {
    URL_SAFE_NO_PAD.decode(text).map_err(|_| Refused::Malformed)
}

/// One part of a JWT as `T`, or `otherwise` where it is JSON of another shape.
fn part<T: DeserializeOwned>(text: &str, otherwise: Refused) -> Result<T, Refused> {
    let json = bazhen_json::from_slice(&decoded(text)?).map_err(|_| Refused::Malformed)?;
    serde_json::from_value(json).map_err(|_| otherwise)
}

fn point(jwk: &Jwk) -> Result<[u8; 65], Refused> {
    let (x, y) = (decoded(&jwk.x)?, decoded(&jwk.y)?);
    if x.len() != 32 || y.len() != 32 {
        return Err(Refused::Malformed);
    }
    let bytes: Vec<u8> = [vec![4], x, y].concat();
    bytes.try_into().map_err(|_| Refused::Malformed)
}

/// Whether this computer's processor has the instructions the signature check is written in.
/// Without them the library panics, so nothing here may be called there.
pub fn can_check() -> bool {
    static CAN: LazyLock<bool> = LazyLock::new(has_instructions);
    *CAN
}

#[cfg(target_arch = "x86_64")]
fn has_instructions() -> bool {
    use std::arch::is_x86_feature_detected as has;
    has!("aes")
        && has!("pclmulqdq")
        && has!("bmi1")
        && has!("bmi2")
        && has!("adx")
        && has!("avx")
        && has!("avx2")
}

#[cfg(target_arch = "aarch64")]
fn has_instructions() -> bool {
    use std::arch::is_aarch64_feature_detected as has;
    has!("neon") && has!("aes") && has!("pmull") && has!("sha2")
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    /// Proofs made elsewhere: the RFC's own example, three browsers', and `PyJWT`'s, good and bad.
    fn proofs() -> Value {
        serde_json::from_str(include_str!("proof/proofs.json")).unwrap()
    }

    const PASS: &str = "http://127.0.0.1:7900/v1/pass";
    const PAIRING: &str = "http://127.0.0.1:7900/v1/pairing";

    /// The proof of `made` that is called `name`, for a pass.
    fn made(name: &str) -> Result<Proof, Refused> {
        check(proofs()["made"][name]["proof"].as_str().unwrap(), PASS)
    }

    /// A proof signed after `edit` changed its header or its claims, for a pass.
    fn signed_where(edit: impl FnOnce(&mut Value, &mut Value)) -> Result<Proof, Refused> {
        let browser = crate::testing::Browser::try_new().unwrap();
        check(&browser.proof_where(PASS, "nonce", edit).unwrap(), PASS)
    }

    #[test]
    fn takes_the_proofs_of_three_browsers_each_for_its_own_request() {
        let all = proofs();
        let mut nonces = Vec::new();
        for pair in all["browsers"].as_array().unwrap().chunks(2) {
            let [pairing, pass] = [0, 1].map(|i| pair[i].as_str().unwrap());
            let paired = check(pairing, PAIRING).unwrap();
            let passed = check(pass, PASS).unwrap();
            assert_eq!(paired.key, passed.key);
            assert_eq!(check(pairing, PASS), Err(Refused::AnotherRequest));
            nonces.push(passed.nonce);
        }
        assert_eq!(nonces, ["n-chromium", "n-webkit", "n-firefox"]);
    }

    #[test]
    fn takes_another_librarys_proof() {
        assert_eq!(made("good").unwrap().nonce, "n");
    }

    #[test]
    fn asks_for_a_nonce_which_the_standards_own_example_has_none_of() {
        let all = proofs();
        let url = "https://server.example.com/token";
        assert_eq!(
            check(all["rfc"].as_str().unwrap(), url),
            Err(Refused::Malformed)
        );
    }

    #[test]
    fn refuses_a_proof_for_another_address_or_method() {
        assert_eq!(made("wrong htu"), Err(Refused::AnotherRequest));
        assert_eq!(made("wrong method"), Err(Refused::AnotherRequest));
    }

    #[test]
    fn refuses_every_other_kind_of_token_and_key() {
        for name in [
            "typ JWT",
            "private key inside",
            "alg none",
            "HS256 with the public key",
            "P-384 key, ES384",
        ] {
            assert_eq!(made(name), Err(Refused::AnotherKind), "{name}");
        }
        for (member, says) in [("kty", "OKP"), ("crv", "secp256k1")] {
            assert_eq!(
                signed_where(|header, _| header["jwk"][member] = says.into()),
                Err(Refused::AnotherKind),
                "{member}"
            );
        }
    }

    #[test]
    fn refuses_a_signature_that_isnt_the_keys() {
        assert_eq!(made("another key signed"), Err(Refused::Unsigned));
        assert_eq!(made("zero signature"), Err(Refused::Unsigned));
    }

    #[test]
    fn refuses_a_proof_that_leaves_out_what_the_standard_asks_for() {
        assert_eq!(made("no jti"), Err(Refused::Malformed));
        assert_eq!(made("no iat"), Err(Refused::Malformed));
        let empty = signed_where(|_, claims| claims["jti"] = "".into());
        assert_eq!(empty, Err(Refused::Malformed));
    }

    #[test]
    fn refuses_a_proof_over_2_kb_unread() {
        assert_eq!(made("too long"), Err(Refused::TooLong));
    }

    #[test]
    fn refuses_a_proof_with_any_one_character_changed() {
        let all = proofs();
        let good = all["browsers"][1].as_str().unwrap();
        assert!(check(good, PASS).is_ok());
        for at in 0..good.len() {
            for with in ["A", "_", "."] {
                let mut bad = good.to_owned();
                bad.replace_range(at..=at, with);
                assert!(bad == good || check(&bad, PASS).is_err(), "{at} {with}");
            }
        }
    }

    #[test]
    fn prints_nothing_of_a_proof() {
        let shown = format!("{:?}", made("good").unwrap());
        assert_eq!(shown, "Proof { .. }");
    }

    #[test]
    fn can_check_proofs_on_the_computers_that_test_it() {
        assert!(can_check());
    }
}
