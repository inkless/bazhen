//! The pages of `docs/` that show `config.toml`, against what reads it: each example is one it takes,
//! each setting it takes is in a page, and a value shown as the default is the default.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::Path;

use bazhen_harness::one_answer_model;
use bazhen_protocol::detach_keys::DetachKeys;
use bazhen_protocol::names::ModelName;
use toml::{Table, Value};

use super::launchers::{KEYS as LAUNCHER_KEYS, REMOTE_KEYS};
use super::schema::PLUGIN_KEYS;
use super::{Config, DEFAULT_PORT, FileConfig, mistakes, parse_config, resolve_config};

const SETTINGS_PAGE: &str = "configuration.md";
const ELSEWHERE_PAGE: &str = "opencode-elsewhere.md";

/// The settings the page doesn't show, each with why.
const NOT_SHOWN: [(&str, &str); 9] = [
    ("bank", "refused: the notebook's former name"),
    ("programs", "does nothing: plugins took its place"),
    ("keys", "has a page of its own, keys.md"),
    ("runtime", "takes only what it is without it"),
    ("web.listen", "takes only what it is without it"),
    ("web.lan_port", "refused: Bazhen serves loopback only"),
    ("web.lan_allow", "refused: Bazhen serves loopback only"),
    ("web.allow_insecure_origins", "refused: https only"),
    ("web.pairing", "refused: every browser pairs"),
];

thread_local! {
    /// The settings the reader took or would have taken, by their paths, in the tables it was given.
    static TAKEN: RefCell<BTreeSet<String>> = const { RefCell::new(BTreeSet::new()) };
}

/// Told by the reader of each table it reads, at `path`: the keys it takes there.
pub(super) fn takes(path: &str, keys: &[&str]) {
    // Every harness's table takes the same keys, so the page shows them once.
    let path = match path.strip_prefix("harnesses.") {
        Some(_) => "harnesses.claude-code",
        None => path,
    };
    let of_table = |key: &&str| match path {
        "" => (*key).to_owned(),
        path => format!("{path}.{key}"),
    };
    TAKEN.with_borrow_mut(|taken| taken.extend(keys.iter().map(of_table)));
}

/// Each example of a TOML file in the page.
fn examples(page: &str) -> Vec<String> {
    let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs");
    let text = std::fs::read_to_string(docs.join(page)).unwrap();
    let blocks = text.split("```toml\n").skip(1);
    blocks
        .map(|block| block.split("```").next().unwrap_or_default().to_owned())
        .collect()
}

/// The path of each key in `table`, one below another, and of each table in a list by its place.
fn paths(prefix: &str, table: &Table, into: &mut BTreeSet<String>) {
    for (key, value) in table {
        let path = format!("{prefix}{key}");
        match value {
            Value::Table(inner) => paths(&format!("{path}."), inner, into),
            Value::Array(items) => {
                for (i, item) in items.iter().enumerate() {
                    if let Value::Table(inner) = item {
                        paths(&format!("{path}.{i}."), inner, into);
                    }
                }
            }
            _ => {}
        }
        into.insert(path);
    }
}

/// The paths of what the page's examples set.
fn shown(page: &str) -> BTreeSet<String> {
    let mut all = BTreeSet::new();
    for example in examples(page) {
        paths("", &example.parse().unwrap(), &mut all);
    }
    all
}

#[test]
fn takes_every_example_of_config_toml_in_the_docs() {
    for (page, least) in [(SETTINGS_PAGE, 2), ("keys.md", 2), (ELSEWHERE_PAGE, 1)] {
        let examples = examples(page);
        assert!(examples.len() >= least, "docs/{page} has {examples:?}");
        for example in examples {
            let found = mistakes(example.as_bytes(), &|_| None);
            assert_eq!(found, [], "docs/{page} shows a mistake in:\n{example}");
        }
    }
}

#[test]
fn the_docs_show_every_setting_there_is() {
    let shown_there = shown(SETTINGS_PAGE);
    for example in examples(SETTINGS_PAGE) {
        parse_config(SETTINGS_PAGE, example.as_bytes()).unwrap();
    }
    let mut taken = TAKEN.take();
    let entry = |table: &str, keys: &[&str]| -> Vec<String> {
        let keys = keys.iter();
        keys.map(|key| format!("{table}.{key}")).collect()
    };
    taken.extend(entry("launchers.gateway", &LAUNCHER_KEYS));
    taken.extend(entry("plugins.status", &PLUGIN_KEYS));
    let excepted: BTreeSet<String> = NOT_SHOWN.iter().map(|(key, _)| (*key).to_owned()).collect();
    let missing: BTreeSet<String> = taken.difference(&shown_there).cloned().collect();
    let lacking: Vec<&String> = missing.difference(&excepted).collect();
    assert_eq!(
        lacking,
        [] as [&str; 0],
        "docs/{SETTINGS_PAGE} lacks these: show each in its example, or give it a place in NOT_SHOWN \
         with why"
    );
    let stale: Vec<&String> = excepted.difference(&missing).collect();
    assert_eq!(stale, [] as [&str; 0], "in NOT_SHOWN for nothing");
    let elsewhere = shown(ELSEWHERE_PAGE);
    let missing: Vec<String> = entry("launchers.devbox", &REMOTE_KEYS)
        .into_iter()
        .filter(|key| !elsewhere.contains(key))
        .collect();
    assert_eq!(
        missing,
        [] as [&str; 0],
        "docs/{ELSEWHERE_PAGE} lacks these"
    );
}

/// The settings that have a default, each with its value; the others the page shows by an example.
/// Each field is named here, so a new one must be given its place.
fn defaults(config: &Config) -> Vec<(&'static str, String)> {
    let Config {
        port,
        login_shell,
        desktop_notifications,
        retype_last_command,
        remind_at,
        start_deadline_ms,
        max_open_terminals,
        history_lines,
        terminal_caps,
        approver,
        worktree_branch,
        // Nothing unless set.
        notebook: _,
        env_rules: _,
        external_origins: _,
        external_origins_from: _,
        shorten_at: _,
        keep: _,
        plugins: _,
        keys: _,
        launchers: _,
        harnesses: _,
        deny_after: _,
        // The environment's alone.
        web_port: _,
    } = config;
    let model = approver.model.as_ref().map(ModelName::as_str);
    let model = model.or(one_answer_model(approver.harness()));
    vec![
        ("daemon.port", port.unwrap_or(DEFAULT_PORT).to_string()),
        ("agents.shell", format!("{login_shell:?}")),
        (
            "agents.start_deadline_seconds",
            format!("{start_deadline_ms} ms"),
        ),
        ("notifications.desktop", desktop_notifications.to_string()),
        (
            "shells.retype_last_command",
            retype_last_command.to_string(),
        ),
        ("memory.remind_at", format!("{remind_at:?}")),
        ("approver.harness", approver.harness().as_str().to_owned()),
        ("approver.model", format!("{model:?}")),
        ("terminals.max_open", max_open_terminals.to_string()),
        ("terminals.history_lines", history_lines.to_string()),
        ("terminals", format!("{terminal_caps:?}")),
        ("worktrees.branch", worktree_branch.as_str().to_owned()),
    ]
}

#[test]
fn the_docs_show_as_a_default_what_is_the_default() {
    let of = |file: &FileConfig| defaults(&resolve_config(file, &|_| None).unwrap());
    let all = examples(SETTINGS_PAGE).pop().unwrap();
    let shown = parse_config(SETTINGS_PAGE, all.as_bytes()).unwrap();
    let both = of(&shown).into_iter().zip(of(&FileConfig::default()));
    let differ: Vec<_> = both.filter(|(shown, real)| shown != real).collect();
    assert_eq!(
        differ,
        [],
        "docs/{SETTINGS_PAGE} shows the first of each pair as the default, and the second is"
    );
    let all: Table = all.parse().unwrap();
    let detach = all["attach"]["detach_keys"].as_str().unwrap();
    assert_eq!(
        DetachKeys::parse(detach),
        Ok(DetachKeys::default()),
        "docs/{SETTINGS_PAGE}"
    );
}
