//! A browser to pair, as a test plays one: a key of its own, and the proofs it signs.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use graviola::hashing::Sha256;
use graviola::key_agreement::p256::StaticPrivateKey;
use graviola::signing::ecdsa::{P256, SigningKey};
use serde_json::{Value, json};

use super::Failed;
use crate::proof::PublicKey;

/// A browser's key.
pub struct Browser(SigningKey<P256>);

impl std::fmt::Debug for Browser {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Browser").finish_non_exhaustive()
    }
}

fn failed(err: graviola::Error) -> Failed {
    format!("the browser's key: {err:?}").into()
}

impl Browser {
    /// One with a key no other has.
    ///
    /// # Errors
    ///
    /// Making the key.
    pub fn try_new() -> Result<Self, Failed> {
        let private_key = StaticPrivateKey::new_random().map_err(failed)?;
        Ok(Self(SigningKey { private_key }))
    }

    #[must_use]
    pub fn public_key(&self) -> PublicKey {
        self.0.private_key.public_key_uncompressed()
    }

    /// The `DPoP` header of a `POST` to `url`, for `nonce`.
    ///
    /// # Errors
    ///
    /// Signing it.
    pub fn proof(&self, url: &str, nonce: &str) -> Result<String, Failed> {
        self.proof_where(url, nonce, |_, _| ())
    }

    /// The same, its header and its claims changed by `edit` before it is signed.
    pub(crate) fn proof_where(
        &self,
        url: &str,
        nonce: &str,
        edit: impl FnOnce(&mut Value, &mut Value),
    ) -> Result<String, Failed> {
        let key = self.public_key();
        let [x, y] = [&key[1..33], &key[33..]].map(|half| URL_SAFE_NO_PAD.encode(half));
        let mut header = json!({
            "typ": "dpop+jwt", "alg": "ES256",
            "jwk": { "kty": "EC", "crv": "P-256", "x": x, "y": y },
        });
        let mut claims = json!({
            "jti": "1", "htm": "POST", "htu": url, "iat": 1_800_000_000, "nonce": nonce,
        });
        edit(&mut header, &mut claims);
        let signed = [header, claims]
            .map(|part| URL_SAFE_NO_PAD.encode(part.to_string()))
            .join(".");
        let mut signature = [0; 64];
        self.0
            .sign::<Sha256>(&[signed.as_bytes()], &mut signature)
            .map_err(failed)?;
        Ok(format!("{signed}.{}", URL_SAFE_NO_PAD.encode(signature)))
    }
}
