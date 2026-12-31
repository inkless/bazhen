use super::*;
use crate::lists::{CrateDeps, Renamed, WorkflowNamed, WorkflowTable};
use crate::metadata::tests::{dep, meta, pkg};
use crate::test_code::test_only_files;
use crate::tree::MemTree;

/// Lists with `core` the core, the words `task` and `role`, and `named`, `free`, `renamed`,
/// `tables` and `taken_by` as given.
#[derive(Default)]
struct Given<'a> {
    core: &'a [&'a str],
    outside: &'a [&'a str],
    named: Vec<(&'a str, &'a [&'a str])>,
    free: &'a [(&'a str, &'a str)],
    renamed: &'a [(&'a str, &'a str, &'a str)],
    tables: &'a [(&'a str, &'a [&'a str])],
    taken_by: &'a [(&'a str, &'a str)],
}

fn reasons<'a>(keys: impl IntoIterator<Item = &'a str>) -> Reasons {
    keys.into_iter()
        .map(|k| (k.to_owned(), "why".to_owned()))
        .collect()
}

fn crates(given: &Given<'_>) -> Crates {
    let mut free: BTreeMap<String, Reasons> = BTreeMap::new();
    for &(c, name) in given.free {
        free.entry(c.to_owned())
            .or_default()
            .insert(name.to_owned(), "why".to_owned());
    }
    let mut renamed: BTreeMap<String, BTreeMap<String, Renamed>> = BTreeMap::new();
    for &(c, new, was) in given.renamed {
        let rename = Renamed {
            was: was.to_owned(),
            why: "why".to_owned(),
        };
        renamed
            .entry(c.to_owned())
            .or_default()
            .insert(new.to_owned(), rename);
    }
    Crates {
        heavy_crates: Vec::new(),
        unsafe_modules: Reasons::new(),
        cfg_allowed: Reasons::new(),
        cfg_values: BTreeMap::new(),
        macro_modules: Reasons::new(),
        panic_hook_exempt: Reasons::new(),
        rust_flag_exempt: Reasons::new(),
        heavy_allowed: Reasons::new(),
        harness_crates: Reasons::new(),
        harness_vocabulary: BTreeMap::new(),
        harness_named: BTreeMap::new(),
        core_crates: reasons(given.core.iter().copied()),
        outside_core: reasons(given.outside.iter().copied()),
        crate_deps: given
            .taken_by
            .iter()
            .map(|&(c, by)| {
                let entry = CrateDeps {
                    deps: Vec::new(),
                    taken_by: Some(vec![by.to_owned()]),
                    never: "anything".to_owned(),
                };
                (c.to_owned(), entry)
            })
            .collect(),
        named_by_one: BTreeMap::new(),
        crate_lines_default: usize::MAX,
        crate_lines_max: BTreeMap::new(),
        workflow_words: reasons(["task", "role"]),
        workflow_named: given
            .named
            .iter()
            .map(|&(c, names)| {
                let entry = WorkflowNamed {
                    names: names.iter().map(|&n| n.to_owned()).collect(),
                    why: "why".to_owned(),
                };
                (c.to_owned(), entry)
            })
            .collect(),
        workflow_free: free,
        workflow_tables: given
            .tables
            .iter()
            .map(|&(t, columns)| {
                let entry = WorkflowTable {
                    columns: columns.iter().map(|&n| n.to_owned()).collect(),
                    why: "why".to_owned(),
                };
                (t.to_owned(), entry)
            })
            .collect(),
        workflow_renamed: renamed,
    }
}

fn messages(found: &[Finding]) -> Vec<String> {
    found.iter().map(ToString::to_string).collect()
}

mod edges {
    use super::*;

    /// `core` the core; `a` depends on `w` by an edge of `kind`, and on `b`, serde and itself.
    fn found(core: &[&str], kind: Option<&str>) -> Vec<String> {
        let workspace = meta(vec![
            pkg(
                "a",
                vec![],
                vec![
                    dep("b", None),
                    dep("serde", None),
                    dep("a", Some("dev")),
                    dep("w", kind),
                ],
            ),
            pkg("b", vec![], vec![]),
            pkg("w", vec![], vec![]),
        ]);
        messages(&edge_failures(&workspace, &reasons(core.iter().copied())))
    }

    #[test]
    fn refuses_each_kind_of_edge_from_the_core_to_a_crate_outside_it() {
        for (kind, shown) in [
            (None, "normal"),
            (Some("build"), "build"),
            (Some("dev"), "dev"),
        ] {
            let found = found(&["a", "b"], kind);
            assert_eq!(found.len(), 1, "{found:?}");
            assert!(
                found[0].starts_with(&format!(
                    "crates/a/Cargo.toml: a depends on w ({shown}), which CORE_CRATES doesn't list"
                )),
                "{found:?}"
            );
        }
    }

    #[test]
    fn takes_an_edge_to_a_listed_crate_or_from_a_crate_outside_the_core() {
        assert_eq!(found(&["a", "b", "w"], None), Vec::<String>::new());
        assert_eq!(found(&["b"], None), Vec::<String>::new());
    }

    #[test]
    fn refuses_an_edge_from_a_core_crate_any_core_crate_reaches() {
        let workspace = meta(vec![
            pkg("top", vec![], vec![dep("mid", None)]),
            pkg("mid", vec![], vec![dep("w", None)]),
            pkg("w", vec![], vec![]),
        ]);
        let found = messages(&edge_failures(&workspace, &reasons(["top", "mid"])));
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("mid depends on w (normal)"), "{found:?}");
    }

    /// Cargo's own report of an optional, a target's and a renamed dependency: each names the
    /// package, so each is an edge.
    #[test]
    fn reads_optional_target_and_renamed_edges_by_their_package() {
        let report = br#"{"workspace_root": "/repo", "packages": [
            {"name": "a", "manifest_path": "/repo/crates/a/Cargo.toml", "targets": [],
             "dependencies": [
               {"name": "w1", "req": "*", "kind": null, "path": "/repo/crates/w1",
                "optional": true, "rename": null, "target": null, "features": []},
               {"name": "w2", "req": "*", "kind": null, "path": "/repo/crates/w2",
                "optional": false, "rename": null, "target": "cfg(unix)", "features": []},
               {"name": "w3", "req": "*", "kind": "dev", "path": "/repo/crates/w3",
                "optional": false, "rename": "core_looking", "target": null, "features": []}
             ]},
            {"name": "w1", "manifest_path": "/repo/crates/w1/Cargo.toml", "targets": [], "dependencies": []},
            {"name": "w2", "manifest_path": "/repo/crates/w2/Cargo.toml", "targets": [], "dependencies": []},
            {"name": "w3", "manifest_path": "/repo/crates/w3/Cargo.toml", "targets": [], "dependencies": []}
        ]}"#;
        let workspace = Metadata::parse(report).unwrap();
        let found = messages(&edge_failures(&workspace, &reasons(["a", "core_looking"])));
        let edges: Vec<&str> = found
            .iter()
            .filter_map(|m| m.split(": a depends on ").nth(1))
            .filter_map(|m| m.split(", which").next())
            .collect();
        assert_eq!(edges, ["w1 (normal)", "w2 (normal)", "w3 (dev)"]);
    }
}

mod names {
    use super::*;

    const CODE: &str = "\
/// A Task in a comment, and `Task` in a doc, aren't definitions.
pub struct TaskView { pub role: u8, plain: u8 }
pub enum Kind { Assigned, TaskDone { task_id: u8 } }
pub union Raw { roles: u8 }
pub trait Tasks { type TaskOut; const ROLE_MAX: u8; }
impl Tasks for u8 { type TaskOut = u8; const ROLE_MAX: u8 = 1; }
pub type TaskAlias = u8;
const MAX_TASKS: u8 = 1;
static ROLE_FILE: u8 = 1;
mod task_verbs { pub struct Inner { pub tasks: u8 } }
use std::fmt::Display as TaskShow;
extern crate core as role_core;
fn task_named_fn() { let task = 1; let _ = (task, \"Task in a string\"); }
#[cfg(test)]
mod tests { struct TaskInTests; }
#[cfg(test)]
const TEST_TASK: u8 = 1;
";

    /// What the names rule finds in crate `a`, whose lib.rs is `code`, and in a file only its
    /// tests compile, with `given`'s lists.
    fn found(code: &str, given: &Given<'_>) -> Vec<String> {
        let tree: MemTree = [
            (
                "crates/a/src/lib.rs",
                format!("{code}#[cfg(test)]\nmod checks;\n"),
            ),
            (
                "crates/a/src/checks.rs",
                "pub struct TaskOnlyTests;\n".to_owned(),
            ),
            (
                "crates/a/tests/it.rs",
                "pub struct TaskInATest;\n".to_owned(),
            ),
            (
                "crates/z/src/lib.rs",
                "pub struct TaskOutsideTheCore;\n".to_owned(),
            ),
        ]
        .into_iter()
        .collect();
        let sources = Sources::read(&tree);
        let test_only = test_only_files(&sources);
        messages(&name_failures(&sources, &test_only, &crates(given)))
    }

    fn defined(found: &[String]) -> Vec<&str> {
        found
            .iter()
            .filter_map(|m| m.split(": defines ").nth(1))
            .filter_map(|m| m.split(',').next())
            .collect()
    }

    /// Each item `CODE` defines whose name holds a word, by its key.
    const ALL: &[&str] = &[
        "Kind::TaskDone",
        "Kind::TaskDone.task_id",
        "MAX_TASKS",
        "Raw.roles",
        "role_core",
        "ROLE_FILE",
        "task_verbs",
        "task_verbs::Inner.tasks",
        "TaskAlias",
        "Tasks",
        "Tasks::ROLE_MAX",
        "Tasks::TaskOut",
        "TaskShow",
        "TaskView",
        "TaskView.role",
        "u8::ROLE_MAX",
        "u8::TaskOut",
    ];

    /// `ALL`'s names, as `WORKFLOW_NAMED` lists them: one entry for each name.
    const NAMES: &[&str] = &[
        "MAX_TASKS",
        "role",
        "ROLE_FILE",
        "role_core",
        "ROLE_MAX",
        "roles",
        "task_id",
        "task_verbs",
        "TaskAlias",
        "TaskDone",
        "TaskOut",
        "tasks",
        "Tasks",
        "TaskShow",
        "TaskView",
    ];

    #[test]
    fn finds_each_kind_of_definition_that_holds_a_word_in_core_product_code() {
        let found = found(
            CODE,
            &Given {
                core: &["a"],
                ..Given::default()
            },
        );
        let mut names = defined(&found);
        names.sort_unstable_by_key(|n| n.to_lowercase());
        assert_eq!(names, ALL, "{found:#?}");
        assert!(
            found.iter().any(|m| m.starts_with(
                "crates/a/src/lib.rs:2: defines TaskView, which holds the workflow word `task`"
            )),
            "{found:#?}"
        );
    }

    #[test]
    fn takes_the_names_its_crate_lists_or_frees() {
        let named: Vec<&str> = NAMES.iter().copied().filter(|n| *n != "roles").collect();
        let given = Given {
            core: &["a"],
            named: vec![("a", &named)],
            free: &[("a", "Raw.roles")],
            ..Given::default()
        };
        assert_eq!(found(CODE, &given), Vec::<String>::new());
    }

    #[test]
    fn refuses_a_listed_or_freed_name_the_crate_no_longer_defines() {
        let given = Given {
            core: &["a"],
            named: vec![("a", &["TaskView", "Gone", "task_named_fn"])],
            free: &[("a", "Left")],
            ..Given::default()
        };
        let found = found("pub struct TaskView;\n", &given);
        assert_eq!(
            found
                .iter()
                .filter_map(|m| m.split(" lists ").nth(1))
                .filter_map(|m| m.split(" for ").next())
                .collect::<Vec<_>>(),
            ["Gone", "task_named_fn", "Left"],
            "{found:#?}"
        );
    }

    const OWNERS: &str = "\
pub struct Owner { tasks: u8 }
pub struct Other { tasks: u8 }
mod tasks {}
";

    #[test]
    fn frees_only_the_item_its_key_names() {
        let free = Given {
            core: &["a"],
            free: &[("a", "Owner.tasks")],
            ..Given::default()
        };
        assert_eq!(defined(&found(OWNERS, &free)), ["Other.tasks", "tasks"]);
        let module = Given {
            core: &["a"],
            free: &[("a", "tasks")],
            ..Given::default()
        };
        assert_eq!(
            defined(&found(OWNERS, &module)),
            ["Owner.tasks", "Other.tasks"]
        );
        let named = Given {
            core: &["a"],
            named: vec![("a", &["tasks"])],
            free: &[("a", "Owner.tasks")],
            ..Given::default()
        };
        assert_eq!(found(OWNERS, &named), Vec::<String>::new());
    }

    #[test]
    fn refuses_a_listed_name_whose_only_items_are_freed() {
        let given = Given {
            core: &["a"],
            named: vec![("a", &["tasks"])],
            free: &[("a", "Owner.tasks")],
            ..Given::default()
        };
        let found = found("pub struct Owner { tasks: u8 }\n", &given);
        assert_eq!(found.len(), 1, "{found:#?}");
        assert!(
            found[0].contains("WORKFLOW_NAMED lists tasks for a"),
            "{found:#?}"
        );
    }

    /// A file that parses whole fails `rust.unparsed` instead; this one's tokens, once its tests
    /// are taken out, are set to what no file parses as.
    #[test]
    fn refuses_a_core_file_that_doesnt_parse_less_its_tests() {
        let tree: MemTree = [("crates/a/src/lib.rs", "pub struct TaskView;\n")]
            .into_iter()
            .collect();
        let mut sources = Sources::read(&tree);
        for source in sources.parsed.values_mut() {
            source.lexed.tokens = "pub struct ;".parse().unwrap();
        }
        let given = Given {
            core: &["a"],
            ..Given::default()
        };
        let found = messages(&name_failures(&sources, &BTreeSet::new(), &crates(&given)));
        assert!(
            found.iter().any(|m| m
                .starts_with("crates/a/src/lib.rs: doesn't parse once its tests are taken out")),
            "{found:#?}"
        );
    }

    #[test]
    fn matches_a_word_in_any_case_and_across_underscores() {
        let words = reasons(["pullrequest"]);
        for name in ["PullRequest", "pull_request_id", "OPEN_PULL_REQUESTS"] {
            assert_eq!(word_in(name, &words), Some("pullrequest"), "{name}");
        }
        assert_eq!(word_in("pull_requested_by_none", &reasons(["task"])), None);
    }
}

mod members {
    use super::*;

    #[test]
    fn refuses_a_member_placed_nowhere_or_twice_and_an_outside_entry_for_no_member() {
        let workspace = meta(vec![
            pkg("a", vec![], vec![]),
            pkg("o", vec![], vec![]),
            pkg("u", vec![], vec![]),
            pkg("b", vec![], vec![]),
        ]);
        let lists = crates(&Given {
            core: &["a", "b"],
            outside: &["o", "b", "gone"],
            ..Given::default()
        });
        assert_eq!(
            messages(&member_failures(&workspace, &lists))
                .iter()
                .map(|m| m.split(", with why").next().unwrap_or_default())
                .collect::<Vec<_>>(),
            [
                "crates/u/Cargo.toml: u is a workspace member, which neither CORE_CRATES nor \
                 OUTSIDE_CORE lists: place it in one",
                "crates/b/Cargo.toml: b is a workspace member, which both CORE_CRATES and \
                 OUTSIDE_CORE list: it is in one",
                "standards/crates.toml: OUTSIDE_CORE lists gone, which is no workspace member. \
                 Drop it.",
            ]
        );
    }
}

mod lists {
    use super::*;

    #[test]
    fn refuses_a_core_crate_with_no_manifest_an_entry_outside_the_core_and_a_bad_word() {
        let tree: MemTree = [("crates/a/Cargo.toml", "")].into_iter().collect();
        let mut lists = crates(&Given {
            core: &["a", "gone"],
            named: vec![("z", &[])],
            free: &[("z", "x")],
            renamed: &[("z", "y", "x")],
            ..Given::default()
        });
        lists.workflow_words = reasons(["task", "Pull_Request", ""]);
        let found = messages(&list_failures(&tree, &lists));
        assert_eq!(
            found
                .iter()
                .map(|m| m
                    .split(": ")
                    .nth(1)
                    .unwrap_or_default()
                    .split(' ')
                    .next()
                    .unwrap_or_default())
                .collect::<Vec<_>>(),
            [
                "CORE_CRATES",
                "WORKFLOW_NAMED",
                "WORKFLOW_FREE",
                "WORKFLOW_RENAMED",
                "WORKFLOW_WORDS",
                "WORKFLOW_WORDS"
            ],
            "{found:#?}"
        );
    }
}

mod shrink {
    use super::*;

    const BASE: &str = r#"
[WORKFLOW_WORDS]
task = "why"
role = "why"

[WORKFLOW_NAMED]
a = { names = ["Task", "bank", "bank_dir"], why = "why" }

[WORKFLOW_TABLES]
tasks = { columns = ["task_id"], why = "why" }
"#;

    fn found(base: Result<&str, &str>, given: &Given<'_>) -> Vec<String> {
        let tree = base.map(|text| -> MemTree { [(LIST, text)].into_iter().collect() });
        let base = match &tree {
            Ok(tree) => Ok(tree as &dyn Tree),
            Err(why) => Err(*why),
        };
        let now: MemTree = [("crates/a/Cargo.toml", ""), ("crates/kept/Cargo.toml", "")]
            .into_iter()
            .collect();
        messages(&shrink_failures(&now, base, &crates(given)))
    }

    fn given<'a>(named: &'a [&'a str], renamed: &'a [(&'a str, &'a str, &'a str)]) -> Given<'a> {
        Given {
            core: &["a"],
            named: vec![("a", named)],
            renamed,
            tables: &[("tasks", &["task_id"])],
            ..Given::default()
        }
    }

    #[test]
    fn takes_a_list_that_shrinks_or_stays() {
        assert_eq!(
            found(Ok(BASE), &given(&["Task", "bank", "bank_dir"], &[])),
            Vec::<String>::new()
        );
        assert_eq!(
            found(Ok(BASE), &given(&["bank"], &[])),
            Vec::<String>::new()
        );
    }

    #[test]
    fn refuses_a_name_main_didnt_list() {
        let found = found(
            Ok(BASE),
            &given(&["Task", "TaskId", "bank", "bank_dir"], &[]),
        );
        assert_eq!(found.len(), 1, "{found:#?}");
        assert!(
            found[0].contains("WORKFLOW_NAMED adds TaskId to a, which main's list doesn't hold"),
            "{found:#?}"
        );
    }

    /// The core's crates a, b and c, each with the names its list now holds.
    fn across<'a>(named: &[(&'a str, &'a [&'a str])]) -> Given<'a> {
        Given {
            core: &["a", "b", "c"],
            named: named.to_vec(),
            ..given(&[], &[])
        }
    }

    #[test]
    fn takes_a_name_that_moves_to_another_crate_of_the_core() {
        let moved = across(&[("a", &["Task", "bank_dir"]), ("b", &["bank"])]);
        assert_eq!(found(Ok(BASE), &moved), Vec::<String>::new());
    }

    /// Main's lists, which place the crates a, b and c.
    fn placed() -> String {
        format!("{BASE}\n[CORE_CRATES]\na = \"why\"\nb = \"why\"\n[OUTSIDE_CORE]\nc = \"why\"\n")
    }

    /// a, which keeps every name main lists for it, beside `to`, which lists `name` and which
    /// `by` takes; d is new.
    fn beside_a(to: &str, name: &str, by: &str) -> Vec<String> {
        let names = [name];
        let mut lists = across(&[("a", &["Task", "bank", "bank_dir"]), (to, &names)]);
        let taken_by = [(to, by)];
        lists.core = &["a", "b", "c", "d"];
        lists.taken_by = &taken_by;
        found(Ok(&placed()), &lists)
    }

    #[test]
    fn takes_a_name_that_a_new_crate_shares_with_the_one_it_was_cut_from() {
        assert_eq!(beside_a("d", "bank", "a"), Vec::<String>::new());
    }

    #[test]
    fn refuses_a_new_crate_a_name_its_taker_never_held_and_an_older_crate_any() {
        for (to, name, by) in [
            ("d", "TaskId", "a"),
            ("d", "bank", "b"),
            ("b", "bank", "a"),
            ("c", "bank", "a"),
        ] {
            let found = beside_a(to, name, by);
            let adds = format!("WORKFLOW_NAMED adds {name} to {to}, which");
            assert_eq!(found.len(), 1, "{to} {name} {by}: {found:#?}");
            assert!(found[0].contains(&adds), "{found:#?}");
        }
    }

    #[test]
    fn refuses_a_name_no_core_crate_gives_up_for_it() {
        let kept = across(&[("a", &["Task", "bank", "bank_dir"]), ("b", &["bank"])]);
        let twice = across(&[
            ("a", &["Task", "bank_dir"]),
            ("b", &["bank"]),
            ("c", &["bank"]),
        ]);
        let mut renamed = across(&[("a", &["Task", "bank_dir", "notebook"]), ("b", &["bank"])]);
        renamed.renamed = &[("a", "notebook", "bank")];
        let mut outside = across(&[("b", &["bank"])]);
        outside.core = &["b", "c"];
        outside.outside = &["a"];
        let refused = [kept, twice, renamed, outside].map(|lists| found(Ok(BASE), &lists));
        let adds = |to: &str| format!("WORKFLOW_NAMED adds bank to {to}, which");
        for (found, to) in refused
            .iter()
            .zip([&["b"][..], &["b", "c"], &["b"], &["b"]])
        {
            assert_eq!(found.len(), to.len(), "{found:#?}");
            for (message, to) in found.iter().zip(to) {
                assert!(message.contains(&adds(to)), "{message}");
            }
        }
    }

    #[test]
    fn refuses_a_table_or_a_column_main_didnt_list() {
        let mut lists = given(&["Task", "bank", "bank_dir"], &[]);
        lists.tables = &[("tasks", &["task_id", "role"]), ("roles", &[])];
        let found = found(Ok(BASE), &lists);
        assert_eq!(found.len(), 2, "{found:#?}");
        assert!(found[0].contains("adds table roles"), "{found:#?}");
        assert!(found[1].contains("adds tasks.role"), "{found:#?}");
    }

    #[test]
    fn refuses_a_word_main_listed_that_is_gone() {
        let base = BASE.replace("role = \"why\"\n", "role = \"why\"\nfleet = \"why\"\n");
        let found = found(Ok(&base), &given(&["Task", "bank", "bank_dir"], &[]));
        assert_eq!(found.len(), 1, "{found:#?}");
        assert!(found[0].contains("no longer lists `fleet`"), "{found:#?}");
    }

    #[test]
    fn holds_nothing_to_a_main_without_the_lists_and_says_when_there_is_no_main() {
        assert_eq!(
            found(Ok("[OTHER]\n"), &given(&["New"], &[])),
            Vec::<String>::new()
        );
        let found = found(Err("shallow clone"), &given(&["Task"], &[]));
        assert_eq!(found.len(), 1, "{found:#?}");
        assert!(
            found[0].contains("no merge base with main") && found[0].ends_with("shallow clone"),
            "{found:#?}"
        );
    }

    #[test]
    fn takes_a_rename_of_a_name_main_listed_that_is_gone() {
        let renamed = &[("a", "notebook", "bank"), ("a", "notebook_dir", "bank_dir")];
        assert_eq!(
            found(
                Ok(BASE),
                &given(&["Task", "notebook", "notebook_dir"], renamed)
            ),
            Vec::<String>::new()
        );
    }

    #[test]
    fn refuses_a_rename_whose_old_name_is_still_listed_or_main_never_listed() {
        let still = found(
            Ok(BASE),
            &given(
                &["Task", "bank", "bank_dir", "notebook"],
                &[("a", "notebook", "bank")],
            ),
        );
        assert_eq!(still.len(), 1, "{still:#?}");
        assert!(
            still[0].contains("renames bank to notebook in a, which the lists still hold"),
            "{still:#?}"
        );
        let never = found(
            Ok(BASE),
            &given(&["Task", "notebook"], &[("a", "notebook", "pad")]),
        );
        assert_eq!(never.len(), 1, "{never:#?}");
        assert!(
            never[0].contains("renames pad to notebook in a, which main's list doesn't hold there"),
            "{never:#?}"
        );
    }

    #[test]
    fn refuses_a_rename_to_a_second_new_name() {
        let renamed = &[("a", "notebook", "bank"), ("a", "notebook_too", "bank")];
        let found = found(
            Ok(BASE),
            &given(&["Task", "bank_dir", "notebook", "notebook_too"], renamed),
        );
        assert_eq!(found.len(), 1, "{found:#?}");
        assert!(
            found[0].contains("renames bank to both notebook and notebook_too in a"),
            "{found:#?}"
        );
    }

    /// Main's lists once `bank` is renamed to `notebook` in a, the rename's entry still there.
    fn main_after_the_rename() -> String {
        let named = BASE.replace("\"bank\", \"bank_dir\"", "\"notebook\", \"bank_dir\"");
        format!("{named}\n[WORKFLOW_RENAMED.a]\nnotebook = {{ was = \"bank\", why = \"why\" }}\n")
    }

    fn landed(base: &str, given: &Given<'_>) -> Vec<String> {
        let base: MemTree = [(LIST, base)].into_iter().collect();
        renames_landed(&base, &crates(given))
    }

    #[test]
    fn takes_a_rename_on_its_branch_on_main_and_after_until_the_table_is_next_edited() {
        let entry = &[("a", "notebook", "bank")];
        let renamed = given(&["Task", "notebook", "bank_dir"], entry);
        assert_eq!(found(Ok(BASE), &renamed), Vec::<String>::new());
        assert_eq!(landed(BASE, &renamed), Vec::<String>::new());

        let main = main_after_the_rename();
        assert_eq!(found(Ok(&main), &renamed), Vec::<String>::new());
        assert_eq!(landed(&main, &renamed), ["a notebook"]);

        let later = given(&["Task", "notebook"], entry);
        assert_eq!(found(Ok(&main), &later), Vec::<String>::new());
        assert_eq!(landed(&main, &later), ["a notebook"]);

        let named = &["Task", "notebook", "notebook_dir"];
        let edits = given(
            named,
            &[("a", "notebook", "bank"), ("a", "notebook_dir", "bank_dir")],
        );
        let found_edits = found(Ok(&main), &edits);
        assert_eq!(found_edits.len(), 1, "{found_edits:#?}");
        assert!(
            found_edits[0].contains(
                "renames to notebook in a, which main's list holds already: the rename has landed"
            ),
            "{found_edits:#?}"
        );
        assert_eq!(landed(&main, &edits), Vec::<String>::new());
        let dropped = given(named, &[("a", "notebook_dir", "bank_dir")]);
        assert_eq!(found(Ok(&main), &dropped), Vec::<String>::new());

        let name_gone = found(Ok(&main), &given(&["Task", "bank_dir"], entry));
        assert_eq!(name_gone.len(), 1, "{name_gone:#?}");
        assert!(
            name_gone[0].contains("renames to notebook in a, which WORKFLOW_NAMED doesn't hold"),
            "{name_gone:#?}"
        );
        assert_eq!(
            found(Ok(&main), &given(&["Task", "bank_dir"], &[])),
            Vec::<String>::new()
        );
    }

    #[test]
    fn counts_any_change_to_main_s_renames_as_an_edit_of_the_table() {
        let main = format!(
            "{}notebook_dir = {{ was = \"bank_dir\", why = \"why\" }}\n",
            main_after_the_rename().replace(
                "\"notebook\", \"bank_dir\"",
                "\"notebook\", \"notebook_dir\""
            )
        );
        let named = &["Task", "notebook", "notebook_dir"];
        let both = &[("a", "notebook", "bank"), ("a", "notebook_dir", "bank_dir")];
        assert_eq!(found(Ok(&main), &given(named, both)), Vec::<String>::new());
        assert_eq!(
            landed(&main, &given(named, both)),
            ["a notebook", "a notebook_dir"]
        );

        let one_dropped = found(Ok(&main), &given(named, &[("a", "notebook", "bank")]));
        assert_eq!(one_dropped.len(), 1, "{one_dropped:#?}");
        assert!(
            one_dropped[0].contains("renames to notebook in a"),
            "{one_dropped:#?}"
        );

        let mut why_changed = crates(&given(named, both));
        if let Some(rename) = why_changed
            .workflow_renamed
            .get_mut("a")
            .and_then(|r| r.get_mut("notebook"))
        {
            rename.why = "a reason reworded".to_owned();
        }
        let base: MemTree = [(LIST, main.as_str())].into_iter().collect();
        let now: MemTree = [("crates/a/Cargo.toml", "")].into_iter().collect();
        let found = messages(&shrink_failures(&now, Ok(&base), &why_changed));
        assert_eq!(found.len(), 2, "{found:#?}");
        assert_eq!(renames_landed(&base, &why_changed), Vec::<String>::new());
    }

    #[test]
    fn refuses_a_rename_main_has_landed_or_the_list_doesnt_hold() {
        let landed = BASE.replace("\"bank\", \"bank_dir\"", "\"notebook\", \"bank_dir\"");
        let found_landed = found(
            Ok(&landed),
            &given(
                &["Task", "notebook", "bank_dir"],
                &[("a", "notebook", "bank")],
            ),
        );
        assert_eq!(found_landed.len(), 1, "{found_landed:#?}");
        assert!(
            found_landed[0].contains("which main's list holds already, so it renames nothing"),
            "{found_landed:#?}"
        );
        let unlisted = found(
            Ok(BASE),
            &given(&["Task", "bank_dir"], &[("a", "notebook", "bank")]),
        );
        assert_eq!(unlisted.len(), 1, "{unlisted:#?}");
        assert!(
            unlisted[0].contains("which WORKFLOW_NAMED doesn't hold"),
            "{unlisted:#?}"
        );
    }

    #[test]
    fn refuses_a_crate_main_holds_in_the_core_that_leaves_it_but_not_the_workspace() {
        let base = format!("{BASE}\n[CORE_CRATES]\na = \"why\"\nkept = \"why\"\ngone = \"why\"\n");
        let found = found(Ok(&base), &given(&["Task", "bank", "bank_dir"], &[]));
        assert_eq!(found.len(), 1, "{found:#?}");
        assert!(
            found[0].contains("CORE_CRATES no longer lists kept"),
            "{found:#?}"
        );
    }

    #[test]
    fn refuses_a_rename_whose_old_name_an_item_workflow_free_takes_still_holds() {
        let mut lists = crates(&given(
            &["Task", "bank", "notebook_dir"],
            &[("a", "notebook_dir", "bank_dir")],
        ));
        lists
            .workflow_free
            .insert("a".to_owned(), reasons(["Paths.bank_dir"]));
        let base: MemTree = [(LIST, BASE)].into_iter().collect();
        let now: MemTree = [("crates/a/Cargo.toml", "")].into_iter().collect();
        let found = messages(&shrink_failures(&now, Ok(&base), &lists));
        assert_eq!(found.len(), 1, "{found:#?}");
        assert!(
            found[0].contains("which the lists still hold"),
            "{found:#?}"
        );
    }

    #[test]
    fn names_each_workflow_free_entry_main_doesnt_hold() {
        let base: MemTree = [(LIST, "[WORKFLOW_FREE]\na = { \"Owner.tasks\" = \"why\" }\n")]
            .into_iter()
            .collect();
        let lists = crates(&Given {
            free: &[
                ("a", "Owner.tasks"),
                ("a", "Other.tasks"),
                ("b", "Kind::Role"),
            ],
            ..Given::default()
        });
        assert_eq!(free_added(&base, &lists), ["a Other.tasks", "b Kind::Role"]);
    }
}
