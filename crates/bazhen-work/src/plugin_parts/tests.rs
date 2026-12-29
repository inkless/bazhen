use super::*;

/// What a `[links]` of `text` is refused for.
fn links_of(text: &str) -> Result<(), String> {
    Links::of(&text.parse().unwrap()).map(drop)
}

const PATTERNS: &str = "patterns = [\"https://github.com/*/*/pull/*\"]\n";

#[test]
fn links_are_read_every_1_to_1440_minutes() {
    assert_eq!(links_of(PATTERNS), Ok(()));
    for minutes in ["1", "1440"] {
        let text = format!("{PATTERNS}every_minutes = {minutes}\n");
        assert_eq!(links_of(&text), Ok(()), "{minutes}");
    }
    for wrong in ["0", "1441", "-5", "5.0", "\"5\""] {
        let text = format!("{PATTERNS}every_minutes = {wrong}\n");
        let rule = "its every_minutes is a whole number from 1 to 1440";
        assert_eq!(links_of(&text), Err(rule.to_owned()), "{wrong}");
    }
}

#[test]
fn patterns_are_one_or_more_web_addresses_with_nothing_that_isnt_looked_at() {
    let two = "patterns = [\"https://example.atlassian.net/browse/*\", \"http://a/**/b\"]";
    assert_eq!(links_of(two), Ok(()));
    for wrong in [
        "",
        "patterns = []",
        "patterns = \"https://a/*\"",
        "patterns = [7]",
        "patterns = [\"https://a/*\", \"a/*\"]",
        "patterns = [\"https://a/*?b\"]",
        "patterns = [\"https://a/*#b\"]",
        "patterns = [\"https://a/\\u202e\"]",
    ] {
        let why = links_of(wrong).err().unwrap_or_default();
        assert!(
            why.starts_with("its patterns is a list of"),
            "{wrong}: {why}"
        );
    }
}

#[test]
fn a_page_takes_no_key_of_its_own() {
    let page = PARTS.iter().find(|part| part.name == "page").unwrap();
    assert_eq!(page.keys, [""; 0]);
}

#[test]
fn the_example_jira_links_is_taken_with_the_site_its_script_asks() {
    let folder = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/examples/plugins/jira-links"
    );
    let read = |file: &str| std::fs::read_to_string(format!("{folder}/{file}")).unwrap();
    let about = read("plugin.toml");
    let taken = bazhen_daemon::plugins::toml::parse(&about, &PARTS);
    assert_eq!(taken.map(|contents| contents.parts.len()), Ok(1));
    let script = read("links.sh");
    let site = script
        .lines()
        .find_map(|line| line.strip_prefix("site="))
        .unwrap();
    let table: Table = about.parse().unwrap();
    let pattern = format!("{site}/browse/*");
    assert_eq!(table["links"]["patterns"], Value::from(vec![pattern]));
}

#[test]
fn links_are_read_every_5_minutes_unless_it_says_otherwise() {
    let every = |rest: &str| {
        let table = format!("{PATTERNS}{rest}").parse().unwrap();
        Links::of(&table).unwrap().every
    };
    assert_eq!(every(""), Duration::from_mins(5));
    assert_eq!(every("every_minutes = 60"), Duration::from_mins(60));
}

#[test]
fn a_link_is_wanted_that_fits_a_pattern_whatever_follows_a_question_mark_or_a_hash() {
    let table = "patterns = [\"https://a.example/*/x\", \"https://b.example/**\"]";
    let links = Links::of(&table.parse().unwrap()).unwrap();
    for (address, wanted) in [
        ("https://a.example/1/x", true),
        ("https://a.example/1/x?tab=2/3#4", true),
        ("https://a.example/1/x#4", true),
        ("https://a.example/1/2/x", false),
        ("https://a.example/1/x/", false),
        ("http://a.example/1/x", false),
        ("https://b.example/1/2/3", true),
        ("https://b.example", true),
        ("https://b.example.org/1", false),
        ("https://c.example/?https://b.example/1", false),
    ] {
        assert_eq!(links.wants(address), wanted, "{address}");
    }
}

#[test]
fn the_example_github_links_wants_a_pull_request_and_its_pages_and_no_issue() {
    let about = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/examples/plugins/github-links/plugin.toml"
    );
    let about: Table = std::fs::read_to_string(about).unwrap().parse().unwrap();
    let links = Links::of(about["links"].as_table().unwrap()).unwrap();
    for (rest, wanted) in [
        ("lark/nest/pull/7", true),
        ("lark/nest/pull/7/files", true),
        ("lark/nest/pull/7#issuecomment-1", true),
        ("lark/nest/issues/7", false),
        ("lark/nest", false),
    ] {
        let address = format!("https://github.com/{rest}");
        assert_eq!(links.wants(&address), wanted, "{address}");
    }
}

/// Whether the `[links]` of two plugins, with one pattern each, can want the same link.
fn both_want(one: &str, other: &str) -> bool {
    let links = PARTS.iter().find(|part| part.name == LINKS).unwrap();
    let table = |pattern: &str| format!("patterns = [\"{pattern}\"]").parse().unwrap();
    (links.both_want)(&table(one), &table(other))
}

#[test]
fn two_want_the_same_link_where_an_address_fits_both() {
    for (one, other, shared) in [
        ("a/*/pull/*", "a/*/pull/*", true),
        ("lark/**", "*/*/pull/*", true),
        ("lark/nest/pull/7", "*/*/pull/*", true),
        ("browse/AB-*", "browse/*-1", true),
        // One's end is all in what the other's wildcard takes.
        ("**/a/b", "c/d/e/**", true),
        ("*ab", "cde*", true),
        ("**/a*/b", "c/**/b*", true),
        ("browse/AB-*", "browse/CD-*", false),
        ("*/*/pull/*", "*/*/issues/*", false),
        ("*/*/pull/*", "*/*/pull/*/files", false),
        ("**/a", "b/**/c", false),
        ("*a", "b*c", false),
    ] {
        let at = |rest: &str| format!("https://example.com/{rest}");
        for (one, other) in [(one, other), (other, one)] {
            assert_eq!(both_want(&at(one), &at(other)), shared, "{one} and {other}");
        }
    }
    assert!(!both_want("https://a.example/**", "https://b.example/**"));
}

/// Every text of up to `most` of `a` and `b`.
fn words(most: usize) -> Vec<String> {
    let mut all = vec![String::new()];
    let mut last = all.clone();
    for _ in 0..most {
        let longer = |word: &String| ["a", "b"].map(|c| format!("{word}{c}"));
        last = last.iter().flat_map(longer).collect();
        all.extend_from_slice(&last);
    }
    all
}

/// Every text of one part of up to 8 letters, and of up to 4 parts of up to 2, by its parts. If two of
/// [`pattern`] share any, they share one of these.
fn texts() -> Vec<Vec<String>> {
    let mut all: Vec<_> = words(8).into_iter().map(|word| vec![word]).collect();
    let short = words(2);
    let mut last: Vec<_> = short.iter().map(|word| vec![word.clone()]).collect();
    for _ in 1..4 {
        let longer = |text: &Vec<String>| {
            let text = text.clone();
            short
                .iter()
                .map(move |word| [text.clone(), vec![word.clone()]].concat())
        };
        last = last.iter().flat_map(longer).collect();
        all.extend_from_slice(&last);
    }
    all
}

/// A pattern of one part of up to 4 characters, or of up to 3 parts, each `**` or up to 2.
fn pattern() -> impl proptest::strategy::Strategy<Value = Vec<String>> {
    use proptest::prelude::*;
    let part = prop_oneof![1 => Just("**".to_owned()), 2 => "[ab*]{0,2}"];
    prop_oneof![
        "[ab*]{0,4}".prop_map(|part| vec![part]),
        proptest::collection::vec(part, 1..=3),
    ]
}

proptest::proptest! {
    #![proptest_config(proptest::prelude::ProptestConfig::with_cases(1_000))]

    #[test]
    fn two_patterns_share_an_address_just_where_a_text_fits_both(
        one in pattern(),
        other in pattern(),
    ) {
        static TEXTS: std::sync::LazyLock<Vec<Vec<String>>> = std::sync::LazyLock::new(texts);
        let found = TEXTS.iter().find(|text| {
            let text: Vec<&str> = text.iter().map(String::as_str).collect();
            among(&one, &text) && among(&other, &text)
        });
        proptest::prop_assert_eq!(share(&one, &other), found.is_some(), "{:?}", found);
        proptest::prop_assert_eq!(share(&other, &one), found.is_some(), "{:?}", found);
    }
}
