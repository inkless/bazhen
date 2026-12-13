//! What the content tests share: a value that holds a human's or an agent's text shows how long it
//! is, never the text.

/// Asserts that neither `{:?}` nor `{:#?}` of `value` shows `s3cret`, the secret each test puts in
/// the text it hides, and that `{:?}` shows each of `shows`, so a `Debug` that showed nothing fails
/// too. `{:#?}` breaks a field over lines, so it is checked only for the secret.
pub(crate) fn hides_the_secret(value: &impl std::fmt::Debug, shows: &[&str]) {
    let flat = format!("{value:?}");
    for text in [&flat, &format!("{value:#?}")] {
        assert!(!text.contains("s3cret"), "{text}");
    }
    for part in shows {
        assert!(flat.contains(part), "{part} in {flat}");
    }
}
