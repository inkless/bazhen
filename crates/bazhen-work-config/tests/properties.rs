//! What holds over any role files and any role file's bytes.

use std::collections::BTreeSet;

use bazhen_core::roles::RoleBook;
use bazhen_protocol::names::Role;
use bazhen_protocol::roles::{RoleDefinition, RoleSource};
use bazhen_protocol::text::trim;
use bazhen_work_config::role_file::{FILE_MAX, PROMPT_MAX, RoleFile, parse_role};
use bazhen_work_config::roles::{UserRole, resolve_roles};
use proptest::prelude::*;

/// A role file's text, which bytes at random almost never are: a title near the cap of 80, and a
/// prompt that is empty, blank, short, or near the cap of `PROMPT_MAX`.
fn role_text() -> impl Strategy<Value = Vec<u8>> {
    let prompt = prop_oneof![
        "[ \t\n]{0,3}".prop_map(String::from),
        "[ \n]{0,2}[a-z]{1,8}".prop_map(String::from),
        (PROMPT_MAX - 3..PROMPT_MAX + 3).prop_map(|n| "x".repeat(n)),
    ];
    ("[A-Za-z0-9]([A-Za-z0-9 ]{0,90}[A-Za-z0-9])?", prompt)
        .prop_map(|(title, prompt)| format!("---\ntitle: {title}\n---\n{prompt}").into_bytes())
}

proptest! {
    #[test]
    fn reads_any_bytes_without_panicking_and_keeps_only_what_a_role_may_be(
        bytes in prop_oneof![prop::collection::vec(any::<u8>(), 0..2048), role_text()],
    ) {
        if let Ok(RoleFile { role, .. }) = parse_role("tester", &bytes, RoleSource::User) {
            prop_assert!(role.title.chars().count() <= 80);
            prop_assert!(role.prompt.encode_utf16().count() <= PROMPT_MAX);
            prop_assert!(!role.prompt.is_empty());
        }
    }

    #[test]
    fn reads_any_front_matter_without_panicking(
        front in "[-a-zA-Z0-9 :\\[\\]{}'\",#&*!|>~.\n\t]{0,200}",
        body in "[a-z \n]{0,20}",
    ) {
        let text = format!("---\n{front}\n---\n{body}");
        prop_assert!(text.len() < FILE_MAX);
        if let Ok(RoleFile { role, .. }) = parse_role("tester", text.as_bytes(), RoleSource::User) {
            prop_assert!(!trim(&role.title).is_empty());
        }
    }

    #[test]
    fn keeps_a_role_whatever_its_priority_icon_and_color_say_and_tells_of_each_it_goes_without(
        [priority, icon, color] in prop::array::uniform3(prop_oneof![
            "[a-zA-Z0-9.~]{0,8}",
            "-?[0-9]{1,20}",
            "\\[[a-z0-9]{0,4}\\]",
            prop::sample::select(vec!["flag", "purple"]).prop_map(String::from),
        ]),
    ) {
        let text = format!(
            "---\ntitle: T\npriority: {priority}\nicon: {icon}\ncolor: {color}\n---\nWork."
        );
        let read = parse_role("tester", text.as_bytes(), RoleSource::User);
        prop_assert!(read.is_ok(), "{read:?}");
        if let Ok(RoleFile { role, notices }) = read {
            for (key, written, taken) in [("icon", icon, role.icon), ("color", color, role.color)] {
                let is_told = notices.iter().any(|notice| notice.contains(&format!(": {key} must be ")));
                let is_null = ["", "~", "null", "Null", "NULL"].contains(&written.as_str());
                prop_assert_eq!(taken.is_none(), is_told || is_null);
                prop_assert!(taken.is_none_or(|name| name == written));
            }
        }
    }

    #[test]
    fn resolves_any_role_files_to_a_book_with_no_grant_undefined_and_no_way_back_but_a_built_in_s_own(
        grants in prop::collection::vec(prop::collection::vec(0..7_usize, 0..3), 0..6),
    ) {
        const KEYS: [&str; 7] = ["manager", "lead", "worker", "reviewer", "a", "b", "ghost"];
        let user: Vec<UserRole> = grants
            .iter()
            .enumerate()
            .filter_map(|(i, granted)| {
                let key = KEYS.get(i)?;
                let grants = granted.iter().filter_map(|&g| Role::parse(KEYS.get(g)?)).collect();
                Some(UserRole { file: format!("roles/{key}.md"), role: role(key, grants) })
            })
            .collect();
        let (book, problems) = resolve_roles(&builtins(), &user);
        for role in book.roles() {
            prop_assert!(role.grants.iter().all(|g| book.get(g).is_some()));
            if role.source == RoleSource::User {
                prop_assert!(!reaches(&book, &role.key, role.key.as_str() == "lead"));
            }
        }
        let skipped: BTreeSet<&str> = problems.iter().map(|p| p.file.as_str()).collect();
        prop_assert_eq!(skipped.len(), problems.len());
    }
}

fn role(key: &str, grants: Vec<Role>) -> RoleDefinition {
    RoleDefinition {
        key: Role::parse(key).unwrap_or_default(),
        title: key.to_owned(),
        description: String::new(),
        grants,
        single_per_task: false,
        max_active_tasks: None,
        needs: Vec::new(),
        priority: 0,
        icon: None,
        color: None,
        prompt: format!("Be a {key}."),
        source: RoleSource::User,
    }
}

fn builtins() -> Vec<RoleDefinition> {
    let parse = |k: &str| Role::parse(k).unwrap_or_default();
    [
        ("manager", vec![parse("lead"), parse("worker")]),
        ("lead", vec![parse("lead"), parse("worker")]),
        ("worker", vec![]),
        ("reviewer", vec![]),
    ]
    .into_iter()
    .map(|(key, grants)| RoleDefinition {
        source: RoleSource::Builtin,
        ..role(key, grants)
    })
    .collect()
}

/// Whether `key` can be granted back through the roles it grants, leaving out its own grant of
/// itself when it `may_grant_itself`.
fn reaches(book: &RoleBook, key: &Role, may_grant_itself: bool) -> bool {
    let mut seen = BTreeSet::new();
    let mut frontier = vec![key.clone()];
    while let Some(at) = frontier.pop() {
        for granted in book.rules(&at).grants {
            if granted == key {
                if may_grant_itself && at == *key {
                    continue;
                }
                return true;
            }
            if seen.insert(granted.as_str().to_owned()) {
                frontier.push(granted.clone());
            }
        }
    }
    false
}
