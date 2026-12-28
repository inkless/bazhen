//! An environment as `bazhen-daemon --environment` prints it amid whatever a person's rc files print:
//! between two marks, each entry ended by a NUL, which no entry can hold.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};

/// A mark as it stands before and after the environment: between NULs, which no variable holding
/// it is.
fn fence(mark: &[u8]) -> Vec<u8> {
    [b"\0", mark, b"\0"].concat()
}

/// `env` between two `mark`s, as [`read`] reads it.
#[must_use]
pub fn framed(mark: &[u8], env: impl Iterator<Item = (OsString, OsString)>) -> Vec<u8> {
    let fence = fence(mark);
    let mut out = fence.clone();
    for (name, value) in env {
        out.extend_from_slice(name.as_bytes());
        out.push(b'=');
        out.extend_from_slice(value.as_bytes());
        out.push(0);
    }
    out.extend_from_slice(&fence);
    out
}

/// Whether what a login shell has printed so far holds the whole environment, asked again as more
/// comes: each time only what is new is looked through.
pub struct Whole {
    fence: Vec<u8>,
    looked: usize,
    fences: u8,
}

impl std::fmt::Debug for Whole {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Whole")
            .field("fence", &self.fence.len())
            .field("looked", &self.looked)
            .field("fences", &self.fences)
            .finish()
    }
}

impl Whole {
    #[must_use]
    pub fn new(mark: &[u8]) -> Self {
        Self {
            fence: fence(mark),
            looked: 0,
            fences: 0,
        }
    }

    /// Whether `out`, which begins with all it was given before, has both marks, so [`read`] reads
    /// an environment in it.
    pub fn is_in(&mut self, out: &[u8]) -> bool {
        while self.fences < 2 {
            let new = out.get(self.looked..).unwrap_or_default();
            let Some(at) = new.windows(self.fence.len()).position(|w| w == self.fence) else {
                // The last bytes may begin a fence.
                let begun = self.fence.len().saturating_sub(1);
                self.looked = self.looked.max(out.len().saturating_sub(begun));
                return false;
            };
            self.looked = self
                .looked
                .saturating_add(at)
                .saturating_add(self.fence.len());
            self.fences = self.fences.saturating_add(1);
        }
        true
    }
}

/// The environment between the first two `mark`s of `out`, whatever stands around them, or none
/// where one is missing.
#[must_use]
pub fn read(out: &[u8], mark: &[u8]) -> Option<BTreeMap<OsString, OsString>> {
    let fence = fence(mark);
    let after = |bytes: &[u8]| {
        bytes
            .windows(fence.len())
            .position(|window| window == fence)
    };
    let begins = after(out)?.checked_add(fence.len())?;
    let rest = out.get(begins..)?;
    let entries = rest.get(..after(rest)?)?;
    let env = entries
        .split(|byte| *byte == 0)
        .filter_map(|entry| {
            let at = entry.iter().position(|byte| *byte == b'=')?;
            let (name, value) = (entry.get(..at)?, entry.get(at.checked_add(1)?..)?);
            (!name.is_empty()).then(|| {
                (
                    OsString::from_vec(name.to_vec()),
                    OsString::from_vec(value.to_vec()),
                )
            })
        })
        .collect();
    Some(env)
}
