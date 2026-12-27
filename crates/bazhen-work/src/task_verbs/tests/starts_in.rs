//! Which project a new agent is in, by what its start names, who starts it and where.

use std::collections::BTreeMap;
use std::os::unix::fs::symlink;
use std::path::PathBuf;

use super::*;

/// The daemon user's home, with a folder at each of `below`.
pub(super) fn home(f: &Fixture, below: &[&str]) -> PathBuf {
    let agent = f.to.to_string();
    let repo = on_store(f, move |store| store.reads().agent_cwd(&agent)).unwrap();
    let home = PathBuf::from(repo.unwrap()).parent().unwrap().to_owned();
    for folder in below {
        std::fs::create_dir_all(home.join(folder)).unwrap();
    }
    home
}

/// The project of an agent `by` starts in `cwd`, a person for none, or why its start is refused.
fn starts(
    f: &Fixture,
    by: Option<&AgentId>,
    cwd: &str,
    asked: Option<NameOrNone>,
) -> Result<String, String> {
    let launch = Launch {
        idempotency_key: format!("{}:{cwd}:{asked:?}", by.is_some()),
        harness: HarnessId::ClaudeCode,
        cwd: cwd.to_owned(),
        project: asked,
        name: None,
        cols: None,
        rows: None,
        compact_window_tokens: None,
        model: None,
        effort: None,
        permission_mode: None,
        session: None,
        launcher: None,
        launcher_digest: None,
        prompt: "".into(),
        labels: BTreeMap::new(),
        by: None,
        worktree: Worktree::Folder,
    };
    let launched = f
        .runtime
        .block_on(acting(f, by).launch(launch, |_, _| Ok::<_, std::convert::Infallible>(())));
    let agent = launched
        .map_err(|err| err.to_string())?
        .0
        .agent_id
        .to_string();
    Ok(
        on_store(f, move |store| store.reads().agent_project(&agent))
            .unwrap()
            .unwrap(),
    )
}

fn named(name: &str) -> NameOrNone {
    NameOrNone::Name(name.to_owned())
}

pub(super) fn forget(f: &Fixture, name: &'static str) {
    on_store(f, move |store| {
        store.write(|w| {
            w.connection()
                .execute("DELETE FROM projects WHERE name = ?", [name])
        })
    })
    .unwrap();
}

#[test]
fn is_in_the_project_its_start_names_in_any_case_as_the_project_is_written() {
    let f = fixture();
    with_project(&f, "Lark", "/nowhere");
    assert_eq!(
        [None, Some(&f.to)].map(|by| starts(&f, by, "~/repo", Some(named("lARK")))),
        ["Lark", "Lark"].map(|name| Ok(name.to_owned()))
    );
}

#[test]
fn refuses_a_name_no_project_has_with_those_there_are_and_launches_nothing() {
    let f = fixture();
    with_project(&f, "Lark", "/nowhere");
    let count = |f: &Fixture| {
        on_store(f, |store| store.reads().events(0, 1000).unwrap())
            .iter()
            .filter(|e| e.kind == "agent.launched")
            .count()
    };
    let before = count(&f);
    let some = [None, Some(&f.to)].map(|by| starts(&f, by, "~/repo", Some(named("wren"))));
    forget(&f, "repo");
    forget(&f, "Lark");
    let none = starts(&f, None, "~/repo", Some(named("wren")));
    let refused = "no project is named \"wren\"; the projects are repo, Lark".to_owned();
    assert_eq!(some, [Err(refused.clone()), Err(refused)]);
    assert_eq!(
        none,
        Err("no project is named \"wren\", and there are none".to_owned())
    );
    assert_eq!(count(&f), before);
}

#[test]
fn is_in_none_where_its_start_asks_for_none_whoever_starts_it() {
    let f = fixture();
    assert_eq!(
        [None, Some(&f.to)].map(|by| starts(&f, by, "~/repo", Some(NameOrNone::None))),
        [Ok(String::new()), Ok(String::new())]
    );
}

#[test]
fn is_in_the_project_of_the_agent_that_starts_it_wherever_it_starts_and_in_none_once_forgotten() {
    let f = fixture();
    let atlas = f.launched("launch-3", "worker", "~/repo", Some(named("atlas")));
    home(&f, &["repo/below"]);
    let within = starts(&f, Some(&atlas), "~/repo", None);
    forget(&f, "atlas");
    let after = starts(&f, Some(&atlas), "~/repo/below", None);
    assert_eq!([within, after], [Ok("atlas".to_owned()), Ok(String::new())]);
}

#[test]
fn is_in_the_project_whose_folder_holds_where_a_person_starts_it_the_deepest_of_several() {
    let f = fixture();
    let home = home(&f, &["repo/deep/er", "repository", "work/a"]);
    let path = |below: &str| home.join(below).display().to_string();
    with_project(&f, "deep", &path("repo/deep"));
    with_project(&f, "work", &path("work"));
    with_project(&f, "beside", &path("work"));
    with_project(&f, "gone", "/no-such-folder");
    assert_eq!(
        [
            "~/repo",
            "~/repo/deep",
            "~/repo/deep/er",
            "~/repository",
            "~/work/a",
            "~"
        ]
        .map(|cwd| starts(&f, None, cwd, None).unwrap()),
        ["repo", "deep", "deep", "", "work", ""]
    );
}

#[test]
fn follows_the_links_of_a_projects_folder_and_of_where_a_person_starts_an_agent() {
    let f = fixture();
    let home = home(&f, &["real/in", "other"]);
    symlink(home.join("real"), home.join("linked")).unwrap();
    symlink(home.join("other"), home.join("real/out")).unwrap();
    with_project(&f, "linked", &home.join("linked").display().to_string());
    assert_eq!(
        ["~/real/in", "~/linked/in", "~/linked/out"]
            .map(|cwd| starts(&f, None, cwd, None).unwrap()),
        ["linked", "linked", ""]
    );
}

#[test]
fn names_no_project_in_no_refusal() {
    let f = fixture();
    f.started();
    assert_eq!(
        starts(&f, None, "~/repo", Some(named("wren"))),
        Err("no project is named \"wren\"; the projects are repo".to_owned())
    );
    forget(&f, "repo");
    assert_eq!(
        starts(&f, None, "~/repo", Some(named("wren"))),
        Err("no project is named \"wren\", and there are none".to_owned())
    );
}
