//! What the address of a file below the folder served names.

use std::path::PathBuf;

/// The path below the folder that `raw`, as it was sent, names: each segment decoded once, then
/// a plain name. `None` for any other.
pub fn below(raw: &str) -> Option<PathBuf> {
    raw.split('/')
        .map(|segment| decoded(segment).filter(|name| plain_name(name)))
        .collect()
}

/// `segment` with each `%XX` decoded once, or `None` where an escape is cut short or isn't hex, or
/// what it decodes to isn't UTF-8.
fn decoded(segment: &str) -> Option<String> {
    let hex = |b: Option<u8>| {
        b.and_then(|b| char::from(b).to_digit(16))
            .and_then(|d| u8::try_from(d).ok())
    };
    let mut bytes = Vec::with_capacity(segment.len());
    let mut rest = segment.bytes();
    while let Some(b) = rest.next() {
        if b == b'%' {
            let high = hex(rest.next())?;
            let low = hex(rest.next())?;
            bytes.push(high << 4 | low);
        } else {
            bytes.push(b);
        }
    }
    String::from_utf8(bytes).ok()
}

/// A name that can name only an entry inside the directory it is in, and no hidden one: not
/// empty, no leading `.` (so neither `.` nor `..`), and no `/`, `\` or NUL. A segment as it was
/// sent can hold neither of the last two, but one decoded from it can.
pub fn plain_name(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('.') && !name.contains(['/', '\\', '\0'])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_a_segment_once_and_refuses_an_escape_cut_short_or_bytes_that_arent_text() {
        assert_eq!(
            [
                "a%20b",
                "%2541",
                "%2e%2E",
                "%e2%9c%93",
                "%",
                "%4",
                "%g1",
                "%ff"
            ]
            .map(decoded),
            [
                Some("a b".to_owned()),
                Some("%41".to_owned()),
                Some("..".to_owned()),
                Some("✓".to_owned()),
                None,
                None,
                None,
                None,
            ]
        );
    }
}
