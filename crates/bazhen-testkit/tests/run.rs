//! A program the kit runs gets exactly the environment it was given.

use bazhen_testkit::run::Launch;

#[test]
fn starts_a_program_with_the_environment_it_was_given_and_none_of_its_callers() {
    // The test's own environment has a HOME and a PATH at least, which the program must not get.
    assert!(std::env::var_os("HOME").is_some());
    let words: Vec<String> = ["BAZHEN_HOME=/h", "SPACED=a b", "--", "/usr/bin/env"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    let out = Launch::parse(&words).unwrap().command().output().unwrap();
    assert!(out.status.success(), "{out:?}");
    let mut seen: Vec<String> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    seen.sort();
    assert_eq!(seen, ["BAZHEN_HOME=/h", "SPACED=a b"]);
}
