//! What a run is asked to do: its suites in order, falsify's base, for the holder's mutants their
//! group, shard and narrowing, and for the Rust and holder suites the tests they run. Everything it
//! refuses, it refuses here, before an image is built for a run that would refuse it later.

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
    Fleet,
    Computers,
    Page,
    Desktop,
}

impl Suite {
    /// Every suite test-real can run, in the order its usage names them.
    pub const ALL: [Self; 12] = [
        Self::Api,
        Self::E2e,
        Self::Gallery,
        Self::Falsify,
        Self::Rust,
        Self::Holder,
        Self::Mutants,
        Self::Soak,
        Self::Fleet,
        Self::Computers,
        Self::Page,
        Self::Desktop,
    ];

    /// The suites a run with none named runs: all but those that judge or sweep a branch, the
    /// soak, the fleet, the two computers', the carried page's, the gallery's screenshots, which CI's gallery job compares, the holder's, whose
    /// tests the Rust suite runs among its own, and the desktop app's, which has an image of its own.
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
            Self::Fleet => "fleet",
            Self::Computers => "computers",
            Self::Page => "page",
            Self::Desktop => "desktop",
        }
    }

    /// The make target its container runs.
    #[must_use]
    pub fn target(self) -> &'static str {
        match self {
            Self::Api => "test-api",
            Self::E2e => "test-e2e",
            Self::Gallery => "test-gallery-in-renderer",
            Self::Falsify => "test-falsify",
            Self::Rust => "test-rust-all",
            Self::Holder => "test-holder",
            Self::Mutants => "test-mutants-holder",
            Self::Soak => "test-soak",
            Self::Fleet => "test-fleet",
            Self::Computers => "test-computers",
            Self::Page => "test-page",
            Self::Desktop => "test-desktop",
        }
    }

    /// The stage of tests/real/Dockerfile its image is built from, `None` for the last one, which
    /// the other suites share.
    #[must_use]
    pub fn stage(self) -> Option<&'static str> {
        (self == Self::Desktop).then_some("desktop")
    }

    /// The user its container starts as, `None` for the image's own: the two computers' script
    /// makes a user and starts sshd, and the page's makes a folder of root's, each running its suite
    /// as the image's.
    #[must_use]
    pub fn user(self) -> Option<&'static str> {
        matches!(self, Self::Computers | Self::Page).then_some("root")
    }

    fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|suite| suite.name() == name)
    }
}

/// Falsify's base when none is given.
pub const DEFAULT_BASE: &str = "origin/main";

/// What falsify's base is called inside the image, whatever it was called here.
pub const BASE_REF: &str = "refs/remotes/origin/main";

/// The user tests/real/Dockerfile's images run their suites as.
const IMAGE_USER: &str = "node";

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
    /// The names the Rust and holder suites run only the tests whose paths contain, all of their
    /// tests when empty. Both suites take every name, so with both named, names only one of them
    /// has tests for fail the other with no tests to run.
    pub tests: Vec<String>,
    /// The api suite runs on fish 3.x, the version CI's runner has, rather than the image's default.
    pub fish3: bool,
    /// The words after `--`, which the e2e, gallery and desktop suites hand to Playwright, running all of
    /// their tests when empty.
    pub browser: Vec<String>,
    /// Print the docker commands the run would start, and start none.
    pub dry_run: bool,
    /// Print the image's build arguments, and run nothing. Set only when it is the one argument.
    pub pins: bool,
}

/// The one-line usage every refusal of the command line ends with.
#[must_use]
pub fn usage() -> String {
    let names: Vec<&str> = Suite::ALL.into_iter().map(Suite::name).collect();
    format!(
        "usage: make test-real ARGS='[{}]… [--base <ref>] [--group <g> [--shard k/n] [--only \
         <regex>]] [--test <name>,…] [--fish 3|4, api only] [--dry-run] [-- <playwright args>, e2e, gallery \
         and desktop only]', or ARGS=--pins; rust and holder named together each take every --test name, and either \
         fails when it has a test for none",
        names.join("|")
    )
}

const BASE: &str = "--base";
const GROUP: &str = "--group";
const SHARD: &str = "--shard";
const ONLY: &str = "--only";
const TEST: &str = "--test";
const FISH: &str = "--fish";
const DRY_RUN: &str = "--dry-run";
/// What drew the gallery's baselines before `make gallery-baselines` did, refused with a pointer
/// to it.
const UPDATE: &str = "--update";
const PINS: &str = "--pins";
const DASHES: &str = "--";
const OPTIONS: [&str; 6] = [BASE, GROUP, SHARD, ONLY, TEST, FISH];

/// The fish the image's `fish` is, and the other one it carries: the version of Ubuntu 24.04's,
/// which CI's api job runs on. tests/real/Dockerfile builds it into this prefix.
pub const FISH3_BIN: &str = "/opt/fish-3/bin";

/// Refuses a suite with an image of its own beside another, as a run builds one image.
fn one_image(suites: &[Suite]) -> Result<(), Refused> {
    if suites.len() > 1 && suites.iter().any(|suite| suite.stage().is_some()) {
        return Err(Refused::OwnImage);
    }
    Ok(())
}

/// Reads a run's command line. An option takes the word after it as its value, even one that is
/// then missing because it starts with `-`; the last of an option given twice counts.
///
/// # Errors
///
/// A suite it doesn't know, an option with no value, the mutants suite without a group or a group
/// without it, a group the container can't run, an `--only` that is no regex, `--test` without the
/// Rust or holder suite named or with a name a test gate refuses, `--fish 3` without the api
/// suite or a version other than 3 or 4, the desktop suite beside another, `--` without the e2e,
/// gallery or desktop suite named, with nothing
/// after it or with a word holding a line break, `--update`, which
/// `make gallery-baselines` took over, or `--pins` with anything.
pub fn parse_args(args: &[String]) -> Result<Request, Refused> {
    let mut values: [Option<Option<&str>>; 6] = [None; 6];
    let mut names: Vec<&str> = Vec::new();
    let (mut dry_run, mut pins) = (false, false);
    let dashes = args.iter().position(|word| word == DASHES);
    let (own, browser) = args.split_at(dashes.unwrap_or(args.len()));
    let browser = browser.get(1..).unwrap_or_default();
    let mut words = own.iter().map(String::as_str);
    while let Some(word) = words.next() {
        if word == DRY_RUN {
            dry_run = true;
        } else if word == UPDATE {
            return Err(Refused::Update);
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
    let [base, group, shard, only, test, fish] = values.map(Option::flatten);
    let mut suites: Vec<Suite> = Vec::new();
    for suite in names.iter().filter_map(|name| Suite::named(name)) {
        if !suites.contains(&suite) {
            suites.push(suite);
        }
    }
    let fish3 = match fish {
        Some(_) if !suites.contains(&Suite::Api) => return Err(Refused::FishOption),
        Some("3") => true,
        None | Some("4") => false,
        Some(other) => return Err(Refused::FishVersion(other.to_owned())),
    };
    let tests = match test {
        None => Vec::new(),
        Some(_) if !suites.iter().any(|suite| TESTED.contains(suite)) => {
            return Err(Refused::TestOptions);
        }
        Some(test) => test_names(test)?,
    };
    if dashes.is_some() {
        if !suites.iter().any(|suite| BROWSER.contains(suite)) {
            return Err(Refused::BrowserSuite);
        }
        if browser.is_empty() || browser.iter().any(|word| word.contains(['\n', '\r'])) {
            return Err(Refused::BrowserWords);
        }
    }
    one_image(&suites)?;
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
        tests,
        fish3,
        browser: browser.to_vec(),
        dry_run,
        pins,
    })
}

/// The suites whose make targets hand the words after `--` to Playwright.
const BROWSER: [Suite; 3] = [Suite::E2e, Suite::Gallery, Suite::Desktop];

/// The suites `--test` narrows: those whose make targets hand test names to nextest.
const TESTED: [Suite; 2] = [Suite::Rust, Suite::Holder];

/// The comma-separated names in `text`, each one a test gate takes.
fn test_names(text: &str) -> Result<Vec<String>, Refused> {
    text.split(',')
        .map(|name| {
            bazhen_rails::is_test_name(name)
                .then(|| name.to_owned())
                .ok_or_else(|| Refused::TestName(text.to_owned()))
        })
        .collect()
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
/// and then, as CI does, has the base's falsify judge a branch that changes falsify. The Rust and
/// holder suites run the tests the request names, and the e2e, gallery and desktop suites get the
/// words after `--`.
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
        Suite::Rust | Suite::Holder => Ok(make_run(suite.target(), &request.tests)),
        Suite::E2e | Suite::Gallery | Suite::Desktop => {
            Ok(make_run(suite.target(), &request.browser))
        }
        Suite::Computers => {
            let mut run = vec!["tests/computers/other.sh".to_owned(), IMAGE_USER.to_owned()];
            run.extend(make_run(suite.target(), &[]));
            Ok(run)
        }
        Suite::Page => Ok(vec![
            "tests/page/owned-by-root.sh".to_owned(),
            IMAGE_USER.to_owned(),
        ]),
        Suite::Api if request.fish3 => Ok(vec![
            "sh".to_owned(),
            "-c".to_owned(),
            format!(
                "set -e; PATH={FISH3_BIN}:$PATH; export PATH; fish --version | grep '^fish, version 3\\.'; \
                 make {}",
                suite.target()
            ),
        ]),
        _ => Ok(make_run(suite.target(), &[])),
    }
}

/// `make` of a target, with the arguments its command takes in ARGS, which its shell reads back.
pub(crate) fn make_run(target: &str, args: &[String]) -> Vec<String> {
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
                ("gallery", "test-gallery-in-renderer"),
                ("falsify", "test-falsify"),
                ("rust", "test-rust-all"),
                ("holder", "test-holder"),
                ("mutants", "test-mutants-holder"),
                ("soak", "test-soak"),
                ("fleet", "test-fleet"),
                ("computers", "test-computers"),
                ("page", "test-page"),
                ("desktop", "test-desktop"),
            ]
        );
    }

    #[test]
    fn makes_the_other_computer_as_root_and_runs_its_tests_as_the_images_user() {
        assert_eq!(
            suite_command(Suite::Computers, &parse(&["computers"]).unwrap()).unwrap(),
            words(&["tests/computers/other.sh", "node", "make", "test-computers"])
        );
    }

    #[test]
    fn runs_the_pages_script_as_root_which_builds_and_tests_as_the_images_user() {
        assert_eq!(
            suite_command(Suite::Page, &parse(&["page"]).unwrap()).unwrap(),
            words(&["tests/page/owned-by-root.sh", "node"])
        );
        let as_root: Vec<Suite> = Suite::ALL
            .into_iter()
            .filter(|suite| suite.user() == Some("root"))
            .collect();
        assert_eq!(as_root, [Suite::Computers, Suite::Page]);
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
                tests: Vec::new(),
                fish3: false,
                browser: Vec::new(),
                dry_run: false,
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
    fn runs_only_the_tests_named_in_the_rust_and_holder_suites_and_every_test_without_names() {
        let request = parse(&["api", "rust", "holder", "--test", "a_test,daemon::b_test"]).unwrap();
        assert_eq!(request.tests, ["a_test", "daemon::b_test"]);
        for (suite, target) in [
            (Suite::Rust, "test-rust-all"),
            (Suite::Holder, "test-holder"),
        ] {
            assert_eq!(
                suite_command(suite, &request).unwrap(),
                words(&["make", target, "ARGS=a_test daemon::b_test"]),
            );
            assert_eq!(
                suite_command(suite, &parse(&["rust", "holder"]).unwrap()).unwrap(),
                words(&["make", target]),
            );
        }
        assert_eq!(
            suite_command(Suite::Api, &request).unwrap(),
            words(&["make", "test-api"])
        );
        assert_eq!(parse(&["rust"]).unwrap().tests, [] as [String; 0]);
    }

    #[test]
    fn runs_the_api_suite_on_the_images_fish_unless_asked_for_fish_3() {
        for args in [&["api"][..], &["api", "--fish", "4"]] {
            let request = parse(args).unwrap();
            assert!(!request.fish3);
            assert_eq!(
                suite_command(Suite::Api, &request).unwrap(),
                words(&["make", "test-api"])
            );
        }
        let request = parse(&["holder", "api", "--fish", "3"]).unwrap();
        assert!(request.fish3);
        assert_eq!(
            suite_command(Suite::Api, &request).unwrap(),
            words(&[
                "sh",
                "-c",
                "set -e; PATH=/opt/fish-3/bin:$PATH; export PATH; fish --version | grep '^fish, version 3\\.'; \
                 make test-api"
            ])
        );
        assert_eq!(
            suite_command(Suite::Holder, &request).unwrap(),
            words(&["make", "test-holder"])
        );
    }

    #[test]
    fn refuses_fish_3_without_the_api_suite_and_any_other_version() {
        assert!(matches!(
            parse(&["rust", "--fish", "3"]),
            Err(Refused::FishOption)
        ));
        assert!(matches!(
            parse(&["rust", "--fish", "4"]),
            Err(Refused::FishOption)
        ));
        assert!(matches!(parse(&["--fish", "3"]), Err(Refused::FishOption)));
        assert!(matches!(
            parse(&["api", "--fish", "5"]),
            Err(Refused::FishVersion(version)) if version == "5"
        ));
        assert!(matches!(parse(&["api", "--fish"]), Err(Refused::Usage)));
    }

    #[test]
    fn refuses_test_unless_the_rust_or_holder_suite_is_named() {
        for args in [
            &["--test", "a_test"][..],
            &["api", "--test", "a_test"],
            &["mutants", "--group", "rest", "--test", "a_test"],
        ] {
            assert_eq!(parse(args), Err(Refused::TestOptions), "{args:?}");
        }
        for args in [
            &["holder", "--test", "a_test"][..],
            &["api", "rust", "--test", "a_test"],
        ] {
            assert!(parse(args).is_ok(), "{args:?}");
        }
    }

    #[test]
    fn refuses_a_test_name_a_test_gate_would_refuse_before_building_anything() {
        for test in ["", "a,,b", "a,", "a b", "a;b", "a,-x", "a*", "package(a)"] {
            assert_eq!(
                parse(&["rust", "--test", test]),
                Err(Refused::TestName(test.to_owned())),
                "{test:?}"
            );
        }
        assert_eq!(parse(&["rust", "--test", "-x"]), Err(Refused::Usage));
        assert_eq!(
            parse(&["rust", "--test", "a::b,c"]).unwrap().tests,
            ["a::b", "c"]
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
    fn runs_the_gallery_only_when_named_and_as_its_tests_alone() {
        assert!(!parse(&[]).unwrap().suites.contains(&Suite::Gallery));
        let plain = parse(&["gallery"]).unwrap();
        assert_eq!(plain.suites, [Suite::Gallery]);
        assert_eq!(
            suite_command(Suite::Gallery, &plain).unwrap(),
            words(&["make", "test-gallery-in-renderer"])
        );
    }

    #[test]
    fn runs_the_desktop_suite_only_when_named_and_alone_as_its_image_is_its_own() {
        assert!(!Suite::DEFAULT.contains(&Suite::Desktop));
        assert_eq!(parse(&["desktop"]).unwrap().suites, [Suite::Desktop]);
        for args in [&["desktop", "gallery"][..], &["api", "desktop"]] {
            assert_eq!(parse(args), Err(Refused::OwnImage), "{args:?}");
        }
    }

    #[test]
    fn refuses_update_wherever_it_is_and_points_at_what_draws_the_baselines() {
        for args in [
            &["--update"][..],
            &["gallery", "--update"],
            &["--update", "gallery"],
            &["--pins", "--update"],
        ] {
            assert_eq!(parse(args), Err(Refused::Update), "{args:?}");
        }
        assert!(
            Refused::Update
                .to_string()
                .contains("make gallery-baselines"),
            "{}",
            Refused::Update
        );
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
            &["--pins", "--base", "main"],
            &["--pins", "--pins"],
            &["--pins", "lint"],
        ] {
            assert_eq!(parse(args), Err(Refused::PinsAlone), "{args:?}");
        }
    }

    #[test]
    fn hands_the_words_after_dashes_to_the_browser_suite_it_names() {
        for (suite, target) in [
            (Suite::E2e, "test-e2e"),
            (Suite::Gallery, "test-gallery-in-renderer"),
            (Suite::Desktop, "test-desktop"),
        ] {
            let request =
                parse(&[suite.name(), "--", "tasks.spec.ts", "-g", "shows the rail"]).unwrap();
            assert_eq!(request.suites, [suite]);
            assert_eq!(request.browser, ["tasks.spec.ts", "-g", "shows the rail"]);
            assert_eq!(
                suite_command(suite, &request).unwrap(),
                words(&["make", target, "ARGS=tasks.spec.ts -g 'shows the rail'"])
            );
        }
    }

    #[test]
    fn leaves_option_words_after_dashes_to_playwright() {
        let request = parse(&["e2e", "--", "--dry-run", "--base", "--", "lint"]).unwrap();
        assert_eq!(request.browser, ["--dry-run", "--base", "--", "lint"]);
        assert!(!request.dry_run);
        assert_eq!(request.base, DEFAULT_BASE);
    }

    #[test]
    fn runs_the_other_suites_named_beside_a_browser_suite_whole() {
        let request = parse(&["api", "e2e", "rust", "--", "a.spec.ts"]).unwrap();
        assert_eq!(
            suite_command(Suite::Api, &request).unwrap(),
            words(&["make", "test-api"])
        );
        assert_eq!(
            suite_command(Suite::Rust, &request).unwrap(),
            words(&["make", "test-rust-all"])
        );
    }

    #[test]
    fn refuses_words_for_playwright_without_a_browser_suite_named() {
        for args in [
            &["--", "a.spec.ts"][..],
            &["api", "rust", "--", "a.spec.ts"],
        ] {
            assert_eq!(parse(args), Err(Refused::BrowserSuite), "{args:?}");
        }
    }

    #[test]
    fn refuses_dashes_with_nothing_after_them_rather_than_running_every_test() {
        for args in [&["e2e", "--"][..], &["gallery", "--"]] {
            assert_eq!(parse(args), Err(Refused::BrowserWords), "{args:?}");
        }
    }

    #[test]
    fn refuses_a_word_with_a_line_break_which_make_would_read_as_another_command() {
        for word in ["a\nb", "a\rb"] {
            assert_eq!(
                parse(&["e2e", "--", "-g", word]),
                Err(Refused::BrowserWords),
                "{word:?}"
            );
        }
    }

    #[test]
    fn reaches_playwright_through_the_repositorys_recipes_as_the_same_words() {
        let typed = [
            "a b",
            "it's",
            "\"q\"",
            "$HOME",
            "$(id)",
            "$$",
            "`id`",
            "a;b|c&d",
            "#x",
            "a\\",
            "*",
            "",
            "X=Y",
            "--grep=a b",
            "-n",
            "a\tb",
        ];
        let mut args = vec!["e2e", "gallery", "--"];
        args.extend(typed);
        let request = parse(&args).unwrap();
        let expected = format!("[{}]\n", typed.join("]\n["));
        let repository = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
        for (suite, recipe) in [
            (Suite::E2e, "playwright test "),
            (Suite::Gallery, "playwright test -c gallery.config.ts "),
        ] {
            let command = suite_command(suite, &request).unwrap();
            let printed = std::process::Command::new("make")
                .args(["-n", "-C", repository])
                .args(&command[1..])
                .output()
                .unwrap();
            let printed = String::from_utf8(printed.stdout).unwrap();
            let (_, words) = printed.split_once(recipe).unwrap();
            let words = words.split("\nmake").next().unwrap().trim_end_matches('\n');
            let read = std::process::Command::new("sh")
                .args(["-c", &format!("printf '[%s]\\n' {words}")])
                .output()
                .unwrap();
            assert_eq!(
                String::from_utf8(read.stdout).unwrap(),
                expected,
                "{suite:?}"
            );
        }
    }
}
