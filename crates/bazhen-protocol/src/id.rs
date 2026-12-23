//! The protocol this build speaks.

mod files;

use std::sync::LazyLock;

use sha2::{Digest as _, Sha256};

/// The SHA-256, in hex, of every file in packages/protocol/schema/, each `name\0content\0` in
/// name order. A daemon that answers with another is another build, to restart.
///
/// It is hashed here, once a process, and not committed: a committed one would be a line every
/// change to the protocol rewrites, so that any two of them conflict.
#[must_use]
pub fn protocol_id() -> &'static str {
    static ID: LazyLock<String> = LazyLock::new(|| files_id(files::FILES));
    &ID
}

/// The id of `files`, each a name and its content, in the order given.
fn files_id(files: &[(&str, &str)]) -> String {
    let mut hash = Sha256::new();
    for (name, content) in files {
        hash.update(name.as_bytes());
        hash.update([0]);
        hash.update(content.as_bytes());
        hash.update([0]);
    }
    let digit = |n: u8| char::from_digit(u32::from(n), 16).unwrap_or('0');
    hash.finalize()
        .iter()
        .flat_map(|&b| [digit(b >> 4), digit(b & 0x0f)])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_each_name_and_content_in_order() {
        // printf 'A.json\0{}\0B.json\0[]\0' | sha256sum, as filesHash's own test pins it.
        assert_eq!(
            files_id(&[("A.json", "{}"), ("B.json", "[]")]),
            "d369cd33e49c31c1d6c74cf3f2a4646c21f39d4aae5029bccf4c1bb3133166f1"
        );
        assert_ne!(
            files_id(&[("A.jsonB.json", "")]),
            files_id(&[("A.json", "B.json")])
        );
    }
}
