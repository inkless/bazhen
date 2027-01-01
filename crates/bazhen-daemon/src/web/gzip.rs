//! Negotiation and the checkout's compressed copies of build assets.
use std::collections::HashMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use axum::body::Bytes;
use axum::http::{HeaderMap, header};
use flate2::{Compression, write::GzEncoder};
use sha2::{Digest as _, Sha256};

/// An explicit coding takes precedence over a wildcard across all header lines.
pub(super) fn accepts_gzip(headers: &HeaderMap) -> bool {
    let (mut named, mut wildcard) = (None, None);
    for line in headers.get_all(header::ACCEPT_ENCODING) {
        let Ok(line) = line.to_str() else {
            return false;
        };
        for item in line.split(',') {
            let (name, weight) = item
                .split_once(';')
                .map_or((item, None), |(n, q)| (n, Some(q)));
            let name = name.trim();
            let slot = if name.eq_ignore_ascii_case("gzip") || name.eq_ignore_ascii_case("x-gzip") {
                &mut named
            } else if name == "*" {
                &mut wildcard
            } else {
                continue;
            };
            *slot = Some(slot.unwrap_or(true) && weight.is_none_or(positive));
        }
    }
    named.or(wildcard).unwrap_or(false)
}

/// A positive HTTP qvalue has at most three fractional digits and is at most one.
fn positive(weight: &str) -> bool {
    let Some((q, value)) = weight.trim().split_once('=') else {
        return false;
    };
    let (whole, fraction) = value.split_once('.').unwrap_or((value, ""));
    q.eq_ignore_ascii_case("q")
        && fraction.len() <= 3
        && fraction.bytes().all(|b| b.is_ascii_digit())
        && match whole {
            "0" => fraction.bytes().any(|b| b != b'0'),
            "1" => fraction.bytes().all(|b| b == b'0'),
            _ => false,
        }
}

const LIMIT: usize = 8 * 1024 * 1024;

/// The trait keeps the decoder check from treating every user of Bundle as a reader of cached bytes.
pub(super) trait Cache: std::fmt::Debug + Send + Sync {
    fn packed(&self, path: &Path, plain: &[u8]) -> Option<Bytes>;
}

pub(super) fn cache() -> Arc<dyn Cache> {
    Arc::new(Copies::default())
}

struct Entry {
    digest: [u8; 32],
    bytes: Bytes,
}

#[derive(Default)]
struct Copies(Mutex<HashMap<PathBuf, Entry>>);

impl std::fmt::Debug for Copies {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Cache").finish_non_exhaustive()
    }
}

impl Cache for Copies {
    /// Only reuse bytes after the ordinary read and trust checks, even for a hashed filename.
    fn packed(&self, path: &Path, plain: &[u8]) -> Option<Bytes> {
        let digest = Sha256::digest(plain).into();
        if let Some(old) = self.0.lock().ok()?.get(path)
            && old.digest == digest
        {
            return Some(old.bytes.clone());
        }
        // Racing requests can both compress, without holding up readers of other files.
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(plain).ok()?;
        let bytes = Bytes::from(encoder.finish().ok()?.into_boxed_slice());
        let mut files = self.0.lock().ok()?;
        files.remove(path);
        if files.values().map(|e| e.bytes.len()).sum::<usize>() + bytes.len() > LIMIT {
            files.clear();
        }
        if bytes.len() <= LIMIT {
            files.insert(
                path.to_owned(),
                Entry {
                    digest,
                    bytes: bytes.clone(),
                },
            );
        }
        Some(bytes)
    }
}
