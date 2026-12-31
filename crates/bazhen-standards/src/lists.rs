//! The allow-lists under `standards/`, which every tool that checks the standards reads. Each is
//! held to its shape before any rule reads it: a list that can't be read fails the check rather
//! than reading as one that allows nothing.

use std::collections::BTreeMap;
use std::num::NonZeroU32;

use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::finding::Finding;
use crate::tree::Tree;

/// Entries by name, each with why it is listed.
pub type Reasons = BTreeMap<String, String>;

/// A signal allowed outside a chokepoint. Its patterns are JavaScript regexes, as the
/// TypeScript scan of TypeScript files reads them.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AllowedSignal {
    pub code: String,
    pub at: Option<String>,
    pub why: String,
    pub count: Option<NonZeroU32>,
    pub fixture: Option<bool>,
}

/// A macro of another crate whose expansion a review read, with each crate read at its version.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ForeignMacro {
    pub read: BTreeMap<String, ReadCrate>,
    pub reason: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadCrate {
    pub version: String,
    pub checksum: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HarnessWord {
    pub free: bool,
    pub why: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HarnessNamed {
    pub names: Vec<String>,
    pub why: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkflowNamed {
    pub names: Vec<String>,
    pub why: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CrateDeps {
    pub deps: Vec<String>,
    /// What the crate never takes, as the end of "It never takes".
    pub never: String,
    /// The only crates that take it, where the entry names them; any may where it doesn't.
    pub taken_by: Option<Vec<String>>,
}

/// What a crate has that only one other may name.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NamedByOne {
    /// The crate that may.
    pub by: String,
    /// Each name, a path from the crate's root. A module stands for all in it.
    pub names: Vec<String>,
    pub why: String,
}

/// A line limit of a crate's own, in place of the default.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LinesMax {
    pub max: Max,
    pub why: String,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(
    untagged,
    expecting = "`max` is a number of lines, or \"none\" for no limit"
)]
pub enum Max {
    Lines(usize),
    Unlimited(Unlimited),
}

#[derive(Debug, Clone, Copy, Deserialize)]
pub enum Unlimited {
    #[serde(rename = "none")]
    None,
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Renamed {
    pub was: String,
    pub why: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkflowTable {
    pub columns: Vec<String>,
    pub why: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Signals {
    #[serde(rename = "PRODUCT_CHOKEPOINTS")]
    pub product_chokepoints: Vec<String>,
    #[serde(rename = "SIGNAL_CHOKEPOINTS")]
    pub signal_chokepoints: Reasons,
    #[serde(rename = "ALLOWED_SIGNALS")]
    pub allowed_signals: BTreeMap<String, Vec<AllowedSignal>>,
    #[serde(rename = "NON_SIGNALLING_CLOSES")]
    pub non_signalling_closes: Reasons,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Decoders {
    #[serde(rename = "FOREIGN_MACROS")]
    pub foreign_macros: BTreeMap<String, ForeignMacro>,
    #[serde(rename = "FUZZED_DECODERS")]
    pub fuzzed_decoders: Reasons,
    #[serde(rename = "NOT_DECODERS")]
    pub not_decoders: Reasons,
    #[serde(rename = "PUBLIC_BYTE_FIELDS")]
    pub public_byte_fields: Reasons,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Crates {
    #[serde(rename = "HEAVY_CRATES")]
    pub heavy_crates: Vec<String>,
    #[serde(rename = "UNSAFE_MODULES")]
    pub unsafe_modules: Reasons,
    #[serde(rename = "CFG_ALLOWED")]
    pub cfg_allowed: Reasons,
    #[serde(rename = "CFG_VALUES")]
    pub cfg_values: BTreeMap<String, Vec<String>>,
    #[serde(rename = "MACRO_MODULES")]
    pub macro_modules: Reasons,
    #[serde(rename = "PANIC_HOOK_EXEMPT")]
    pub panic_hook_exempt: Reasons,
    #[serde(rename = "RUST_FLAG_EXEMPT")]
    pub rust_flag_exempt: Reasons,
    #[serde(rename = "HEAVY_ALLOWED")]
    pub heavy_allowed: Reasons,
    #[serde(rename = "HARNESS_CRATES")]
    pub harness_crates: Reasons,
    #[serde(rename = "HARNESS_VOCABULARY")]
    pub harness_vocabulary: BTreeMap<String, HarnessWord>,
    #[serde(rename = "HARNESS_NAMED")]
    pub harness_named: BTreeMap<String, HarnessNamed>,
    #[serde(rename = "CORE_CRATES")]
    pub core_crates: Reasons,
    #[serde(rename = "OUTSIDE_CORE")]
    pub outside_core: Reasons,
    #[serde(rename = "CRATE_DEPS")]
    pub crate_deps: BTreeMap<String, CrateDeps>,
    #[serde(rename = "NAMED_BY_ONE")]
    pub named_by_one: BTreeMap<String, NamedByOne>,
    #[serde(rename = "CRATE_LINES_DEFAULT")]
    pub crate_lines_default: usize,
    #[serde(rename = "CRATE_LINES_MAX")]
    pub crate_lines_max: BTreeMap<String, LinesMax>,
    #[serde(rename = "WORKFLOW_WORDS")]
    pub workflow_words: Reasons,
    #[serde(rename = "WORKFLOW_NAMED")]
    pub workflow_named: BTreeMap<String, WorkflowNamed>,
    #[serde(rename = "WORKFLOW_FREE")]
    pub workflow_free: BTreeMap<String, Reasons>,
    #[serde(rename = "WORKFLOW_TABLES")]
    pub workflow_tables: BTreeMap<String, WorkflowTable>,
    #[serde(rename = "WORKFLOW_RENAMED")]
    pub workflow_renamed: BTreeMap<String, BTreeMap<String, Renamed>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tests {
    #[serde(rename = "COUNTED_KILLS_TARGETS")]
    pub counted_kills_targets: Vec<String>,
    #[serde(rename = "COVERED_ELSEWHERE")]
    pub covered_elsewhere: Reasons,
    #[serde(rename = "APPENDED")]
    pub appended: Reasons,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Content {
    #[serde(rename = "NOT_CONTENT")]
    pub not_content: Reasons,
    #[serde(rename = "EXEMPT_CRATES")]
    pub exempt_crates: Reasons,
}

/// Every list, by the file that holds it.
#[derive(Debug)]
pub struct Lists {
    pub signals: Signals,
    pub decoders: Decoders,
    pub crates: Crates,
    pub tests: Tests,
    pub content: Content,
}

impl Lists {
    /// # Errors
    ///
    /// A file under `standards/` is missing, isn't TOML, holds a table no rule reads or lacks
    /// one, or holds an entry of the wrong shape: the finding names the file and why.
    pub fn read(tree: &dyn Tree) -> Result<Self, Finding> {
        Ok(Self {
            signals: one(tree, "standards/signals.toml")?,
            decoders: one(tree, "standards/decoders.toml")?,
            crates: one(tree, "standards/crates.toml")?,
            tests: one(tree, "standards/tests.toml")?,
            content: one(tree, "standards/content.toml")?,
        })
    }
}

fn one<T: DeserializeOwned>(tree: &dyn Tree, file: &str) -> Result<T, Finding> {
    let unreadable = |why: String| Finding::new("lists.unreadable", file, why);
    if !tree.paths().contains(file) {
        return Err(unreadable(
            "is missing, and the checks read their lists from it.".into(),
        ));
    }
    let bytes = tree
        .read(file)
        .map_err(|error| unreadable(format!("can't be read: {error}")))?;
    let text = String::from_utf8(bytes).map_err(|_| unreadable("isn't UTF-8.".into()))?;
    toml::from_str(&text)
        .map_err(|error| unreadable(format!("isn't a list the checks can read: {error}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::MemTree;

    const SIGNALS: &str = r#"
PRODUCT_CHOKEPOINTS = ["crates/a/src/end.rs"]
[SIGNAL_CHOKEPOINTS]
"crates/a/src/end.rs" = "why"
[ALLOWED_SIGNALS]
"scripts/x.ts" = [{ code = "end\\(", why = "why", count = 2 }]
[NON_SIGNALLING_CLOSES]
"#;
    const DECODERS: &str = r#"
[FOREIGN_MACROS.m]
reason = "read"
read = { c = { version = "1.0.0", checksum = "ab" } }
[FUZZED_DECODERS]
[NOT_DECODERS]
[PUBLIC_BYTE_FIELDS]
"#;
    const CRATES: &str = r#"
HEAVY_CRATES = ["tokio"]
CRATE_LINES_DEFAULT = 9
[UNSAFE_MODULES]
[CFG_ALLOWED]
[CFG_VALUES]
target_os = ["linux"]
[MACRO_MODULES]
[PANIC_HOOK_EXEMPT]
[RUST_FLAG_EXEMPT]
"scripts/xtask.sh" = "why"
[HEAVY_ALLOWED]
[HARNESS_CRATES]
[HARNESS_VOCABULARY]
claude = { free = false, why = "why" }
[HARNESS_NAMED]
"crates/h/src/lib.rs" = { names = ["claude"], why = "why" }
[CORE_CRATES]
[CRATE_DEPS]
[NAMED_BY_ONE]
[CRATE_LINES_MAX.a]
max = 12
why = "why"
[CRATE_LINES_MAX.b]
max = "none"
why = "why"
[OUTSIDE_CORE]
[WORKFLOW_WORDS]
[WORKFLOW_NAMED]
[WORKFLOW_FREE]
[WORKFLOW_TABLES]
[WORKFLOW_RENAMED]
"#;
    const TESTS: &str = r#"
COUNTED_KILLS_TARGETS = ["test-falsify"]
[COVERED_ELSEWHERE]
[APPENDED]
"#;
    const CONTENT: &str = r#"
[NOT_CONTENT]
"crates/a/src/lib.rs::Page.body" = "why"
[EXEMPT_CRATES]
"crates/x" = "why"
"#;

    fn tree(edit: impl FnOnce(&mut MemTree)) -> MemTree {
        let mut tree: MemTree = [
            ("standards/signals.toml", SIGNALS),
            ("standards/decoders.toml", DECODERS),
            ("standards/crates.toml", CRATES),
            ("standards/tests.toml", TESTS),
            ("standards/content.toml", CONTENT),
        ]
        .into_iter()
        .collect();
        edit(&mut tree);
        tree
    }

    fn refusal(tree: &MemTree) -> String {
        Lists::read(tree).unwrap_err().to_string()
    }

    #[test]
    fn reads_each_list_from_its_file() {
        let lists = Lists::read(&tree(|_| {})).unwrap();
        assert_eq!(
            (
                lists.signals.allowed_signals["scripts/x.ts"][0]
                    .count
                    .map(NonZeroU32::get),
                lists.decoders.foreign_macros["m"].read["c"]
                    .checksum
                    .as_str(),
                lists
                    .crates
                    .rust_flag_exempt
                    .keys()
                    .map(String::as_str)
                    .collect::<Vec<_>>(),
                lists.crates.harness_named["crates/h/src/lib.rs"]
                    .names
                    .clone(),
                lists.tests.counted_kills_targets.clone(),
            ),
            (
                Some(2),
                "ab",
                vec!["scripts/xtask.sh"],
                vec!["claude".to_owned()],
                vec!["test-falsify".to_owned()],
            )
        );
    }

    #[test]
    fn refuses_a_missing_file_naming_it() {
        let tree = tree(|t| t.remove("standards/tests.toml"));
        assert!(refusal(&tree).starts_with("standards/tests.toml: is missing"));
    }

    #[test]
    fn refuses_a_table_no_rule_reads_and_a_missing_one() {
        let extra = tree(|t| t.insert("standards/tests.toml", format!("{TESTS}[ELSEWHERE]\n")));
        let short = tree(|t| t.insert("standards/tests.toml", "COUNTED_KILLS_TARGETS = []\n"));
        assert!(refusal(&extra).contains("ELSEWHERE"), "{}", refusal(&extra));
        assert!(
            refusal(&short).contains("COVERED_ELSEWHERE"),
            "{}",
            refusal(&short)
        );
    }

    #[test]
    fn refuses_an_entry_of_the_wrong_shape() {
        for (file, from, to) in [
            ("standards/signals.toml", "count = 2", "count = 0"),
            (
                "standards/signals.toml",
                "why = \"why\", count",
                "why = 1, count",
            ),
            ("standards/signals.toml", "count = 2", "count = 2, near = 1"),
            ("standards/crates.toml", "free = false", "free = \"no\""),
            ("standards/crates.toml", "max = 12", "max = \"some\""),
            (
                "standards/crates.toml",
                "max = 12\nwhy = \"why\"",
                "max = 12",
            ),
            (
                "standards/crates.toml",
                "max = \"none\"\nwhy = \"why\"",
                "max = \"none\"",
            ),
            (
                "standards/crates.toml",
                "\"scripts/xtask.sh\" = \"why\"",
                "\"scripts/xtask.sh\" = []",
            ),
            (
                "standards/decoders.toml",
                "checksum = \"ab\"",
                "sum = \"ab\"",
            ),
        ] {
            let source = match file {
                "standards/signals.toml" => SIGNALS,
                "standards/crates.toml" => CRATES,
                _ => DECODERS,
            };
            assert!(source.contains(from), "{from}");
            let tree = tree(|t| t.insert(file, source.replace(from, to)));
            assert!(
                refusal(&tree).starts_with(&format!("{file}: isn't a list")),
                "{to}"
            );
        }
    }

    #[test]
    fn refuses_a_file_that_isnt_toml() {
        let tree = tree(|t| t.insert("standards/crates.toml", "[RUST_FLAG_EXEMPT\n"));
        assert!(refusal(&tree).starts_with("standards/crates.toml: isn't a list"));
    }
}
