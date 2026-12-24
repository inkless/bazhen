//! Programs the human confirms: each is one file, named in `config.toml`, whose text a paired
//! device confirms before the daemon runs its own copy of it.

/// The most characters a program's name holds.
pub const PROGRAM_NAME_MAX: usize = 32;

/// The most programs `config.toml` may name.
pub const PROGRAMS_MAX: usize = 16;

/// The largest file that can be confirmed, in bytes: a person reads all of it.
pub const PROGRAM_TEXT_MAX: usize = 64 * 1024;

/// How long a program may run when its entry doesn't say, and at most, in seconds.
pub const PROGRAM_SECONDS_DEFAULT: u32 = 10;
pub const PROGRAM_SECONDS_MAX: u32 = 120;

/// Whether `name` can name a program: 1 to [`PROGRAM_NAME_MAX`] of `a-z`, `0-9` and `-`.
#[must_use]
pub fn is_program_name(name: &str) -> bool {
    (1..=PROGRAM_NAME_MAX).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_only_short_plain_names() {
        for name in ["notify", "a", "find-box-2", &"x".repeat(PROGRAM_NAME_MAX)] {
            assert!(is_program_name(name), "{name}");
        }
        for name in ["", "Notify", "a_b", "a/b", "..", "é", &"x".repeat(33)] {
            assert!(!is_program_name(name), "{name}");
        }
    }
}
