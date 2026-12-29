use super::*;

/// What a `[links]` of `text` is refused for.
fn links_of(text: &str) -> Result<(), String> {
    links(&text.parse().unwrap())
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
