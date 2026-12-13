//! What the content tests share: a value that holds text a person or an agent wrote, or bytes a
//! terminal carried, shows how long it is, never the text.

/// Asserts that neither `{:?}` nor `{:#?}` of `value` shows `s3cret`, the secret each test puts in
/// what it hides, as text or as a derive would show its bytes, and that `{:?}` shows each of
/// `shows`, so a `Debug` that showed nothing fails too.
pub(crate) fn hides_the_secret(value: &impl std::fmt::Debug, shows: &[&str]) {
    let flat = format!("{value:?}");
    for text in [&flat, &format!("{value:#?}")] {
        let squashed: String = text.split_whitespace().collect();
        assert!(!squashed.contains("115,51,99,114,101,116"), "{text}");
        assert!(!text.contains("s3cret"), "{text}");
    }
    for part in shows {
        assert!(flat.contains(part), "{part} in {flat}");
    }
}
