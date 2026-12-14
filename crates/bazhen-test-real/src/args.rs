//! What a run is asked to do: its suites in order, falsify's base, for the holder's mutants their
//! group, shard and narrowing, and for the gallery whether its baselines are brought back. Everything it refuses, it refuses here, before an image is
//! built for a run that would refuse it later.

use regex_automata::meta::Regex;

use crate::Refused;

/// A suite test-real runs, each in a container of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Suite {
    Api,
    E2e,
    Gallery,
    Falsify,
    Rust,
    Holder,
    Mutants,
    Soak,
}

impl Suite {
    /// Every suite test-real can run, in the order its usage names them.
    pub const ALL: [Self; 8] = [
        Self::Api,
        Self::E2e,
        Self::Gallery,
        Self::Falsify,
        Self::Rust,
        Self::Holder,
        Self::Mutants,
        Self::Soak,
    ];

    /// The suites a run with none named runs: all but those that judge or sweep a branch, the
    /// soak, the gallery's screenshots, which CI's gallery job compares, and the holder's, whose
    /// tests the Rust suite runs among its own.
    pub const DEFAULT: [Self; 3] = [Self::Api, Self::E2e, Self::Rust];

    /// Its name on the command line, and in its container's name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Api => "api",
            Self::E2e => "e2e",
            Self::Gallery => "gallery",
            Self::Falsify => "falsify",
            Self::Rust => "rust",
            Self::Holder => "holder",
            Self::Mutants => "mutants",
            Self::Soak => "soak",
        }
    }

    /// The make target its container runs.
    #[must_use]
    pub fn target(self) -> &'static str {
        match self {
            Self::Api => "test-api",
            Self::E2e => "test-e2e",
            Self::Gallery => "test-gallery",
            Self::Falsify => "test-falsify",
            Self::Rust => "test-rust-all",
            Self::Holder => "test-holder",
            Self::Mutants => "test-mutants-holder",
            Self::Soak => "test-soak",
        }
    }

    fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|suite| suite.name() == name)
    }
}

/// Falsify's base when none is given.
pub const DEFAULT_BASE: &str = "origin/main";

/// What falsify's base is called inside the image, whatever it was called here.
pub const BASE_REF: &str = "refs/remotes/origin/main";

/// The groups of the holder's mutants, as `scripts/xtask.sh holder-mutants` names them, whose code
/// the container's Linux compiles: its `macos` group is left out.
pub const MUTANT_GROUPS: [&str; 3] = ["signal", "lifecycle", "rest"];

/// Which of the holder's mutants the `mutants` suite runs: a group, a shard of it, and of those
/// only the ones a regex names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MutantsPart {
    pub group: String,
    pub shard: Option<String>,
    pub only: Option<String>,
}

/// A run's request, as its command line reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// The suites named, once each and in order, or the default set.
    pub suites: Vec<Suite>,
    pub base: String,
    /// Given exactly when `suites` holds the mutants suite.
    pub mutants: Option<MutantsPart>,
    /// Print the docker commands the run would start, and start none.
    pub dry_run: bool,
    /// Bring the baselines the gallery suite writes back into the worktree, in place of its own.
    /// Set only when the gallery is the one suite named.
    pub update: bool,
    /// Print the image's build arguments, and run nothing. Set only when it is the one argument.
    pub pins: bool,
}

/// The one-line usage every refusal of the command line ends with.
#[must_use]
pub fn usage() -> String {
    let names: Vec<&str> = Suite::ALL.into_iter().map(Suite::name).collect();
    format!(
        "usage: make test-real ARGS='[{}]… [--base <ref>] [--group <g> [--shard k/n] [--only \
         <regex>]] [--update] [--dry-run]', or ARGS=--pins",
        names.join("|")
    )
}

const BASE: &str = "--base";
const GROUP: &str = "--group";
const SHARD: &str = "--shard";
const ONLY: &str = "--only";
const DRY_RUN: &str = "--dry-run";
const UPDATE: &str = "--update";
const PINS: &str = "--pins";
/// What `--update` has the gallery's Playwright do: write every story's baseline afresh.
const UPDATE_SNAPSHOTS: &str = "--update-snapshots=all";
const OPTIONS: [&str; 4] = [BASE, GROUP, SHARD, ONLY];

/// Reads a run's command line. An option takes the word after it as its value, even one that is
/// then missing because it starts with `-`; the last of an option given twice counts.
///
/// # Errors
///
/// A suite it doesn't know, an option with no value, the mutants suite without a group or a group
/// without it, a group the container can't run, an `--only` that is no regex, `--update` with
/// any suite but the gallery alone, or `--pins` with anything.
pub fn parse_args(args: &[String]) -> Result<Request, Refused> {
    let mut values: [Option<Option<&str>>; 4] = [None; 4];
    let mut names: Vec<&str> = Vec::new();
    let (mut dry_run, mut update, mut pins) = (false, false, false);
    let mut words = args.iter().map(String::as_str);
    while let Some(word) = words.next() {
        if word == DRY_RUN {
            dry_run = true;
        } else if word == UPDATE {
            update = true;
        } else if word == PINS {
            pins = true;
        } else if let Some(at) = OPTIONS.iter().position(|option| *option == word) {
            let value = words.next().filter(|value| !value.starts_with('-'));
            if let Some(slot) = values.get_mut(at) {
                *slot = Some(value);
            }
        } else {
            names.push(word);
        }
    }
    if pins && args.len() > 1 {
        return Err(Refused::PinsAlone);
    }
    let unknown: Vec<&str> = names
        .iter()
        .copied()
        .filter(|name| Suite::named(name).is_none())
        .collect();
    if !unknown.is_empty() {
        return Err(Refused::UnknownSuite(unknown.join(", ")));
    }
    if values.iter().any(|value| matches!(value, Some(None))) {
        return Err(Refused::Usage);
    }
    let [base, group, shard, only] = values.map(Option::flatten);
    let mut suites: Vec<Suite> = Vec::new();
    for suite in names.iter().filter_map(|name| Suite::named(name)) {
        if !suites.contains(&suite) {
            suites.push(suite);
        }
    }
    if update && suites != [Suite::Gallery] {
        return Err(Refused::UpdateOptions);
    }
    if suites.is_empty() {
        suites = Suite::DEFAULT.to_vec();
    }
    let has_mutants = suites.contains(&Suite::Mutants);
    if group.is_some() != has_mutants || ((shard.is_some() || only.is_some()) && group.is_none()) {
        return Err(Refused::MutantsOptions);
    }
    let mutants = match group {
        None => None,
        Some(group) => {
            if !MUTANT_GROUPS.contains(&group) {
                return Err(Refused::UnknownGroup(group.to_owned()));
            }
            if let Some(why) = only.and_then(regex_error) {
                return Err(Refused::Only(why));
            }
            Some(MutantsPart {
                group: group.to_owned(),
                shard: shard.map(str::to_owned),
                only: only.map(str::to_owned),
            })
        }
    };
    Ok(Request {
        suites,
        base: base.unwrap_or(DEFAULT_BASE).to_owned(),
        mutants,
        dry_run,
        update,
        pins,
    })
}

/// Why `text` can't narrow the holder's mutants, or nothing. It is read as Rust's regex syntax,
/// which refuses lookaround and backreferences.
fn regex_error(text: &str) -> Option<String> {
    if text.is_empty() {
        return Some("it is empty".to_owned());
    }
    Regex::new(text).err().map(|error| error.to_string())
}

/// What a suite's container runs for `request`. Falsify judges against the base the image carries,
/// and then, as CI does, has the base's falsify judge a branch that changes falsify; the gallery
/// writes its baselines afresh when they are to be brought back.
///
/// # Errors
///
/// The mutants suite without its part.
pub fn suite_command(suite: Suite, request: &Request) -> Result<Vec<String>, Refused> {
    match suite {
        Suite::Mutants => {
            let part = request.mutants.as_ref().ok_or(Refused::MutantsOptions)?;
            let mut args = vec![GROUP.to_owned(), part.group.clone()];
            if let Some(shard) = &part.shard {
                args.extend([SHARD.to_owned(), shard.clone()]);
            }
            if let Some(only) = &part.only {
                args.extend([ONLY.to_owned(), only.clone()]);
            }
            Ok(make_run(suite.target(), &args))
        }
        Suite::Falsify => {
            let base = format!("ARGS='{BASE} {BASE_REF}'");
            Ok(vec![
                "sh".to_owned(),
                "-c".to_owned(),
                format!(
                    "make {} {base} && make test-falsify-base {base}",
                    suite.target()
                ),
            ])
        }
        Suite::Gallery if request.update => {
            Ok(make_run(suite.target(), &[UPDATE_SNAPSHOTS.to_owned()]))
        }
        _ => Ok(make_run(suite.target(), &[])),
    }
}

/// `make` of a target, with the arguments its command takes in ARGS, which its shell reads back.
fn make_run(target: &str, args: &[String]) -> Vec<String> {
    let mut run = vec!["make".to_owned(), target.to_owned()];
    if !args.is_empty() {
        let words: Vec<String> = args.iter().map(|arg| shell_word(arg)).collect();
        run.push(format!("ARGS={}", words.join(" ")));
    }
    run
}

/// A word as a shell reads it back: as it is when plain, else in single quotes.
#[must_use]
pub fn shell_word(word: &str) -> String {
    let plain = !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_@%+=:,./-".contains(c));
    if plain {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Request, Refused> {
        parse_args(&args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>())
    }

    fn words(words: &[&str]) -> Vec<String> {
        words.iter().map(|word| (*word).to_owned()).collect()
    }

    #[test]
    fn runs_the_suites_it_is_given_once_each_and_in_order_or_all_but_falsify() {
        use Suite::{Api, E2e, Falsify, Rust, Soak};
        assert_eq!(parse(&[]).unwrap().suites, [Api, E2e, Rust]);
        assert_eq!(
            parse(&["falsify", "api", "falsify"]).unwrap().suites,
            [Falsify, Api]
        );
        assert_eq!(parse(&["soak"]).unwrap().suites, [Soak]);
        assert_eq!(
            suite_command(Soak, &parse(&["soak"]).unwrap()).unwrap(),
            words(&["make", "test-soak"])
        );
    }

    #[test]
    fn names_each_suite_by_the_make_target_its_container_runs() {
        let targets: Vec<(&str, &str)> = Suite::ALL
            .into_iter()
            .map(|suite| (suite.name(), suite.target()))
            .collect();
        assert_eq!(
            targets,
            [
                ("api", "test-api"),
                ("e2e", "test-e2e"),
                ("gallery", "test-gallery"),
                ("falsify", "test-falsify"),
                ("rust", "test-rust-all"),
                ("holder", "test-holder"),
                ("mutants", "test-mutants-holder"),
                ("soak", "test-soak"),
            ]
        );
    }

    #[test]
    fn judges_falsify_against_main_or_the_base_it_is_given() {
        assert_eq!(parse(&["falsify"]).unwrap().base, "origin/main");
        assert_eq!(
            parse(&["falsify", "--base", "gz/below"]).unwrap(),
            Request {
                suites: vec![Suite::Falsify],
                base: "gz/below".to_owned(),
                mutants: None,
                dry_run: false,
                update: false,
                pins: false,
            }
        );
    }

    #[test]
    fn runs_falsify_against_the_images_base_then_the_bases_falsify() {
        let base = "ARGS='--base refs/remotes/origin/main'";
        assert_eq!(
            suite_command(Suite::Falsify, &parse(&["falsify"]).unwrap()).unwrap(),
            words(&[
                "sh",
                "-c",
                &format!("make test-falsify {base} && make test-falsify-base {base}"),
            ])
        );
    }

    #[test]
    fn runs_the_holders_mutants_by_the_group_it_is_given_and_a_shard_of_it() {
        let request = parse(&["mutants", "--group", "signal", "--shard", "1/3"]).unwrap();
        let part = MutantsPart {
            group: "signal".to_owned(),
            shard: Some("1/3".to_owned()),
            only: None,
        };
        assert_eq!(request.suites, [Suite::Mutants]);
        assert_eq!(request.mutants.as_ref(), Some(&part));
        assert_eq!(
            suite_command(Suite::Mutants, &request).unwrap(),
            words(&[
                "make",
                "test-mutants-holder",
                "ARGS=--group signal --shard 1/3"
            ])
        );
    }

    #[test]
    fn passes_on_only_quoted_for_the_shell_that_reads_args_back() {
        let only = r"^crates/bazhen-holder/src/ring\.rs:(?:10|12):";
        let request = parse(&["mutants", "--group", "rest", "--only", only]).unwrap();
        let part = request.mutants.as_ref().unwrap();
        assert_eq!(part.only.as_deref(), Some(only));
        assert_eq!(
            suite_command(Suite::Mutants, &request).unwrap(),
            words(&[
                "make",
                "test-mutants-holder",
                r"ARGS=--group rest --only '^crates/bazhen-holder/src/ring\.rs:(?:10|12):'",
            ])
        );
    }

    #[test]
    fn quotes_a_word_only_when_a_shell_would_read_it_otherwise() {
        assert_eq!(shell_word("a/b.c:1,2@%+=-_"), "a/b.c:1,2@%+=-_");
        assert_eq!(shell_word("a b"), "'a b'");
        assert_eq!(shell_word(""), "''");
        assert_eq!(shell_word("it's"), r"'it'\''s'");
        assert_eq!(shell_word("é"), "'é'");
    }

    #[test]
    fn refuses_a_mutant_group_the_container_cant_run_before_building_anything() {
        for group in ["everything", "macos"] {
            assert_eq!(
                parse(&["mutants", "--group", group]),
                Err(Refused::UnknownGroup(group.to_owned()))
            );
        }
    }

    #[test]
    fn refuses_the_mutants_suite_without_a_group_and_a_group_or_shard_without_it() {
        for args in [
            &["mutants"][..],
            &["api", "--group", "rest"],
            &["--shard", "1/2"],
            &["--only", "x"],
            &["mutants", "--shard", "1/2"],
        ] {
            assert_eq!(parse(args), Err(Refused::MutantsOptions), "{args:?}");
        }
        assert_eq!(
            suite_command(Suite::Mutants, &parse(&["api"]).unwrap()),
            Err(Refused::MutantsOptions)
        );
    }

    #[test]
    fn refuses_an_only_that_is_empty_or_no_regex() {
        for only in ["", "(", "["] {
            assert!(
                matches!(
                    parse(&["mutants", "--group", "rest", "--only", only]),
                    Err(Refused::Only(_))
                ),
                "{only:?}"
            );
        }
    }

    #[test]
    fn refuses_a_suite_it_does_not_know_or_an_option_without_a_value_rather_than_running_none() {
        assert_eq!(
            parse(&["api", "nope", "also"]),
            Err(Refused::UnknownSuite("nope, also".to_owned()))
        );
        for args in [&["--base"][..], &["falsify", "--base", "--group"]] {
            assert_eq!(parse(args), Err(Refused::Usage), "{args:?}");
        }
    }

    #[test]
    fn takes_dry_run_anywhere_as_a_flag_with_no_value() {
        let request = parse(&["--dry-run", "falsify", "--base", "x"]).unwrap();
        assert!(request.dry_run);
        assert_eq!(request.suites, [Suite::Falsify]);
        assert!(!parse(&["api"]).unwrap().dry_run);
    }

    #[test]
    fn runs_the_gallery_only_when_named_and_writes_its_baselines_afresh_only_with_update() {
        assert!(!parse(&[]).unwrap().suites.contains(&Suite::Gallery));
        let plain = parse(&["gallery"]).unwrap();
        assert_eq!(
            (plain.suites.as_slice(), plain.update),
            (&[Suite::Gallery][..], false)
        );
        assert_eq!(
            suite_command(Suite::Gallery, &plain).unwrap(),
            words(&["make", "test-gallery"])
        );
        let update = parse(&["--update", "gallery"]).unwrap();
        assert_eq!(
            (update.suites.as_slice(), update.update),
            (&[Suite::Gallery][..], true)
        );
        assert_eq!(
            suite_command(Suite::Gallery, &update).unwrap(),
            words(&["make", "test-gallery", "ARGS=--update-snapshots=all"])
        );
    }

    #[test]
    fn refuses_update_with_any_suite_but_the_gallery_alone() {
        for args in [
            &["--update"][..],
            &["api", "--update"],
            &["gallery", "e2e", "--update"],
            &["mutants", "--group", "rest", "--update"],
        ] {
            assert_eq!(parse(args), Err(Refused::UpdateOptions), "{args:?}");
        }
        assert!(parse(&["gallery", "gallery", "--update"]).unwrap().update);
    }

    #[test]
    fn takes_pins_only_as_the_one_argument() {
        let request = parse(&["--pins"]).unwrap();
        assert!(request.pins);
        assert!(!parse(&["api"]).unwrap().pins);
        for args in [
            &["--pins", "api"][..],
            &["gallery", "--pins"],
            &["--pins", "--dry-run"],
            &["--pins", "--update"],
            &["--pins", "--base", "main"],
            &["--pins", "--pins"],
            &["--pins", "lint"],
        ] {
            assert_eq!(parse(args), Err(Refused::PinsAlone), "{args:?}");
        }
    }
}
