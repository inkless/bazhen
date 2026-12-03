//! The environment a Rust gate runs cargo in, which every caller's flags are kept out of.

use std::ffi::{OsStr, OsString};

use crate::{Env, LINK_VAR, ROOT_VAR};

/// Variables that change what cargo, rustc, clippy, nextest or proptest run, or with which flags,
/// and the root and the link scripts/xtask.sh names, which are xtask's alone.
const REMOVED: [&str; 14] = [
    ROOT_VAR,
    LINK_VAR,
    "PROPTEST_CASES",
    "RUSTFLAGS",
    "RUSTDOCFLAGS",
    "RUSTC",
    "RUSTC_WRAPPER",
    "RUSTC_WORKSPACE_WRAPPER",
    "RUSTDOC",
    "RUSTFMT",
    "RUSTUP_TOOLCHAIN",
    "CARGO",
    "CLIPPY_CONF_DIR",
    "CLIPPY_ARGS",
];

/// The variables a gate keeps although their prefix is removed: how many jobs cargo builds with and
/// how many tests nextest runs at once, which a shared host caps. Neither changes what is built or
/// run, or with which flags.
const KEPT: [&str; 2] = ["CARGO_BUILD_JOBS", "NEXTEST_TEST_THREADS"];

/// Whether a variable is one a gate removes: those in `REMOVED`, and each with a prefix cargo,
/// rustc or nextest read flags from, but for the target directory and those in `KEPT`.
fn removed(name: &OsStr) -> bool {
    let bytes = name.as_encoded_bytes();
    if KEPT.iter().any(|k| k.as_bytes() == bytes) {
        return false;
    }
    let except = |prefix: &[u8], kept: &[u8]| bytes.starts_with(prefix) && bytes != kept;
    REMOVED.iter().any(|r| r.as_bytes() == bytes)
        || except(b"CARGO_BUILD_", b"CARGO_BUILD_TARGET_DIR")
        || except(b"CARGO_TARGET_", b"CARGO_TARGET_DIR")
        || [&b"CARGO_ALIAS_"[..], b"CARGO_PROFILE_", b"NEXTEST_"]
            .iter()
            .any(|p| bytes.starts_with(p))
}

/// The seed every proptest draws its cases from unless the caller gives one, so that a run tests
/// the change and not the draw: the scheduled job in `.github/workflows/fuzz.yml` gives a random
/// one. Changing it changes every property's cases.
pub const PROPTEST_SEED: &str = "1";

/// `seed` if proptest reads it as a seed, a u64; anything else it would replace with a random one.
fn proptest_seed(seed: Option<&OsStr>) -> OsString {
    let seed = seed.and_then(OsStr::to_str).filter(|s| {
        (1..=20).contains(&s.len())
            && s.bytes().all(|b| b.is_ascii_digit())
            && s.parse::<u64>().is_ok()
    });
    OsString::from(seed.unwrap_or(PROPTEST_SEED))
}

/// The environment a gate runs in: the caller's, less everything that changes the build's flags,
/// tools or test cases, with proptest's seed fixed unless the caller gave one.
/// `CARGO_ENCODED_RUSTFLAGS`, set and empty, outranks every other source of rustflags, cargo config
/// in any parent directory included.
pub fn gate_env(env: impl IntoIterator<Item = (OsString, OsString)>) -> Env {
    let env: Env = env.into_iter().collect();
    let seed = proptest_seed(
        env.get(OsStr::new("PROPTEST_RNG_SEED"))
            .map(OsString::as_os_str),
    );
    let mut clean: Env = env.into_iter().filter(|(name, _)| !removed(name)).collect();
    clean.insert("PROPTEST_RNG_SEED".into(), seed);
    clean.insert("CARGO_ENCODED_RUSTFLAGS".into(), OsString::new());
    clean.insert("CARGO_ENCODED_RUSTDOCFLAGS".into(), OsString::new());
    clean
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &[(&str, &str)]) -> Env {
        pairs
            .iter()
            .map(|(k, v)| ((*k).into(), (*v).into()))
            .collect()
    }

    #[test]
    fn drops_every_variable_that_changes_the_builds_flags_tools_or_test_runner() {
        let got = gate_env(env(&[
            ("PATH", "/usr/bin"),
            ("HOME", "/home/u"),
            ("CARGO_TARGET_DIR", "/tmp/target"),
            ("CARGO_BUILD_TARGET_DIR", "/tmp/build-target"),
            ("CARGO_HOME", "/home/u/.cargo"),
            ("RUSTFLAGS", "--cap-lints allow"),
            ("CARGO_ENCODED_RUSTFLAGS", "--cap-lints=allow"),
            ("CARGO_ENCODED_RUSTDOCFLAGS", "--cap-lints=allow"),
            ("RUSTDOCFLAGS", "-A x"),
            ("CARGO_BUILD_RUSTFLAGS", "--cap-lints=allow"),
            (
                "CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS",
                "--cap-lints=allow",
            ),
            ("CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER", "true"),
            ("CARGO_ALIAS_CLIPPY", "check"),
            ("CARGO_PROFILE_DEV_OPT_LEVEL", "3"),
            ("RUSTC", "/fake/rustc"),
            ("RUSTC_WRAPPER", "/bin/true"),
            ("RUSTC_WORKSPACE_WRAPPER", "/bin/true"),
            ("RUSTDOC", "/fake/rustdoc"),
            ("RUSTFMT", "/bin/true"),
            ("RUSTUP_TOOLCHAIN", "nightly"),
            ("CARGO", "/fake/cargo"),
            ("CLIPPY_CONF_DIR", "/tmp"),
            ("CLIPPY_ARGS", "--cap-lints=allow"),
            ("NEXTEST_PROFILE", "lax"),
            ("PROPTEST_CASES", "1"),
            (ROOT_VAR, "/w/repo"),
            (LINK_VAR, "/w/repo/target/xtask/runs/a/bazhen-xtask"),
        ]));
        assert_eq!(
            got,
            env(&[
                ("PATH", "/usr/bin"),
                ("HOME", "/home/u"),
                ("CARGO_TARGET_DIR", "/tmp/target"),
                ("CARGO_BUILD_TARGET_DIR", "/tmp/build-target"),
                ("CARGO_HOME", "/home/u/.cargo"),
                ("CARGO_ENCODED_RUSTFLAGS", ""),
                ("CARGO_ENCODED_RUSTDOCFLAGS", ""),
                ("PROPTEST_RNG_SEED", "1"),
            ])
        );
    }

    #[test]
    fn keeps_the_build_jobs_and_test_threads_a_shared_host_caps() {
        let got = gate_env(env(&[
            ("CARGO_BUILD_JOBS", "4"),
            ("NEXTEST_TEST_THREADS", "4"),
            ("CARGO_BUILD_JOBSX", "4"),
            ("NEXTEST_TEST_THREADS_X", "4"),
            ("NEXTEST_RETRIES", "3"),
        ]));
        assert_eq!(
            got,
            env(&[
                ("CARGO_BUILD_JOBS", "4"),
                ("NEXTEST_TEST_THREADS", "4"),
                ("CARGO_ENCODED_RUSTFLAGS", ""),
                ("CARGO_ENCODED_RUSTDOCFLAGS", ""),
                ("PROPTEST_RNG_SEED", "1"),
            ])
        );
    }

    fn seed(given: Option<&str>) -> OsString {
        let given = given.map_or_else(Env::new, |g| env(&[("PROPTEST_RNG_SEED", g)]));
        gate_env(given)
            .remove(OsStr::new("PROPTEST_RNG_SEED"))
            .unwrap()
    }

    #[test]
    fn fixes_proptests_seed_unless_the_caller_gave_one_it_reads_as_a_seed() {
        for given in [
            None,
            Some(""),
            Some("random"),
            Some("-1"),
            Some("1e3"),
            Some("+1"),
            Some("18446744073709551616"),
        ] {
            assert_eq!(seed(given), PROPTEST_SEED, "{given:?}");
        }
        for given in ["42", "18446744073709551615", "007"] {
            assert_eq!(seed(Some(given)), given);
        }
    }
}
