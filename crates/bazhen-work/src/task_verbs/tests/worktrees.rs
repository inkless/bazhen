//! The git worktree a task's agent is started in.

use std::path::{Path, PathBuf};
use std::process::Command;

use bazhen_protocol::presets::FilledIn;

use super::folders::notebook;
use super::routes::{router, send};
use super::start::{agents, assignee, launching, moved_to, put_in, real, root_of, start_as};
use super::subtasks::{led, subtask};
use super::texts::{filled, texts};
use super::*;

/// Runs git in `at` with no config of the machine's, and answers what it prints.
fn git(at: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(at)
        .args(args)
        .env_clear()
        .env("PATH", "/usr/local/bin:/usr/bin:/bin")
        .env("HOME", at)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.invalid")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim_end().to_owned()
}

fn commit(at: &Path, name: &str) {
    std::fs::write(at.join(name), name).unwrap();
    git(at, &["add", name]);
    git(at, &["commit", "--quiet", "-m", name]);
}

/// Makes the folder `at` a repository with one commit.
fn repository(at: &Path) {
    std::fs::create_dir_all(at).unwrap();
    git(at, &["init", "--quiet", "-b", "trunk"]);
    commit(at, "one");
}

/// A fixture whose `~/repo` is a git repository, and its home.
pub(super) fn in_a_repository() -> (Fixture, PathBuf) {
    let f = fixture();
    let repo = PathBuf::from(real(&root_of(&f, &f.to)));
    repository(&repo);
    let home = repo.parent().unwrap().to_owned();
    (f, home)
}

/// The start of `task` by the human in `~/repo`, with `extra`.
pub(super) fn start(f: &Fixture, task: &str, key: &str, extra: &Value) -> (u16, Value) {
    let mut body = json!({ "cwd": "~/repo" });
    body.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    start_as(f, None, task, key, &body)
}

/// Where the agent `answer` started works.
fn folder(f: &Fixture, answer: &(u16, Value)) -> PathBuf {
    root_of(f, &assignee(f, answer))
}

/// `task`, given to an agent before, open again with nobody on it.
fn free_again(f: &Fixture, task: &str, agent: &AgentId, key: &str) {
    let done = finishing(&format!("{key}-done"), "done", None, false);
    assert_eq!(finish_as(f, None, task, &done).0, 200);
    f.set_state(agent, "closed");
    let opened = super::reopen::reopen_as(f, None, task, &format!("{key}-open"), json!({}));
    assert_eq!(opened.0, 200, "{}", opened.1);
}

/// The prompt `agent` was started with.
fn prompt(f: &Fixture, agent: &AgentId) -> String {
    let id = agent.as_str().to_owned();
    sql(f, move |db| {
        db.query_row(
            "SELECT text FROM agent_prompts WHERE agent_id = ?",
            [id],
            |row| row.get(0),
        )
    })
}

/// Has the human turn the worktrees of the project named `name` off.
fn off(f: &Fixture, name: &str) {
    let body = json!({ "idempotencyKey": "off", "worktrees": false });
    let path = format!("/v1/projects/{name}/worktrees");
    let set = send(f, &router(f, true), "POST", &path, Some(&body));
    assert_eq!(set.0, 200, "{}", set.1);
}

#[test]
fn starts_a_task_s_agent_in_a_worktree_on_a_branch_named_for_the_task_and_tells_it_so() {
    let (f, home) = in_a_repository();
    let answer = start(&f, &made(&f, "c", "b"), "s", &json!({}));
    let cwd = folder(&f, &answer);
    let notice = answer.1["notice"].as_str().unwrap_or_default().to_owned();
    let told = prompt(&f, &assignee(&f, &answer));
    assert_eq!(
        (
            cwd.clone(),
            git(&cwd, &["branch", "--show-current"]),
            git(&cwd, &["rev-parse", "HEAD"]),
            told.ends_with(&format!("\n\n{notice}")),
            notice.contains(cwd.to_str().unwrap())
        ),
        (
            home.join("worktrees/T-1/repo"),
            "T-1".to_owned(),
            git(&home.join("repo"), &["rev-parse", "HEAD"]),
            true,
            true
        ),
        "{told}"
    );
}

#[test]
fn an_agent_in_a_worktree_made_for_it_is_told_what_the_human_is_shown_of_one() {
    let (f, home) = in_a_repository();
    let shown = texts(&f);
    let answer = start(&f, &made(&f, "c", "b"), "s", &json!({ "preset": "worker" }));
    let agent = assignee(&f, &answer);
    let worker = shown.presets.iter().find(|p| p.key.as_str() == "worker");
    let text = worker.unwrap().parts.iter().flat_map(|part| &part.pieces);
    // The start says the path as it was asked for, the worktree's repository where it really is.
    let asked = root_of(&f, &f.to);
    let repo = home.join("repo").display().to_string();
    let value = |with| match with {
        FilledIn::Folder => notebook(&f).join("projects/repo").display().to_string(),
        FilledIn::Name | FilledIn::Branch => "T-1".to_owned(),
        FilledIn::Worktree => folder(&f, &answer).display().to_string(),
        FilledIn::Repository => repo.clone(),
        FilledIn::Start => format!(
            "the commit checked out in {}, as there is no origin.",
            asked.display()
        ),
    };
    assert_eq!(
        prompt(&f, &agent),
        format!(
            "{}\n\n{}",
            filled(text, value),
            filled(&shown.worktree, value)
        )
    );
}

#[test]
fn a_task_s_next_agent_goes_on_in_its_worktree_with_what_the_first_left_there() {
    let (f, _) = in_a_repository();
    let task = made(&f, "c", "b");
    let first = start(&f, &task, "s1", &json!({}));
    let cwd = folder(&f, &first);
    std::fs::write(cwd.join("draft"), "half").unwrap();
    free_again(&f, &task, &assignee(&f, &first), "a");
    let second = start(&f, &task, "s2", &json!({}));
    assert_eq!(
        (
            folder(&f, &second),
            std::fs::read_to_string(cwd.join("draft")).unwrap()
        ),
        (cwd, "half".to_owned())
    );
}

#[test]
fn what_the_start_says_of_worktrees_comes_before_what_its_project_says() {
    let (f, home) = in_a_repository();
    let created = |key: &str| {
        let body = json!({ "idempotencyKey": key, "title": "T", "brief": "b" });
        let maker = f.launched_alone(&format!("maker-{key}"));
        put_in(&f, &maker, "larkspur");
        subtask(&create_as(&f, Some(&maker), &body))
    };
    let on = created("c0");
    let on = folder(&f, &start(&f, &on, "s0", &json!({ "worktree": false })));
    off(&f, "larkspur");
    let [unsaid, asked] = [json!({}), json!({ "worktree": true })].map(|extra| {
        let key = extra.to_string();
        folder(&f, &start(&f, &created(&key), &format!("s{key}"), &extra))
    });
    let repo = real(&home.join("repo"));
    assert_eq!(
        (
            real(&on),
            real(&unsaid),
            asked.starts_with(home.join("worktrees"))
        ),
        (repo.clone(), repo, true)
    );
}

#[test]
fn a_worktree_that_is_there_is_gone_on_in_though_the_project_has_them_off_since() {
    let (f, _) = in_a_repository();
    let maker = f.launched_alone("maker");
    put_in(&f, &maker, "larkspur");
    let body = json!({ "idempotencyKey": "c", "title": "T", "brief": "b" });
    let task = subtask(&create_as(&f, Some(&maker), &body));
    let first = start(&f, &task, "s1", &json!({}));
    free_again(&f, &task, &assignee(&f, &first), "a");
    off(&f, "larkspur");
    let second = start(&f, &task, "s2", &json!({}));
    assert_eq!(
        (folder(&f, &second), second.1["notice"].is_string()),
        (folder(&f, &first), true)
    );
}

#[test]
fn an_agent_started_in_no_repository_works_in_the_folder_itself_and_is_told_so() {
    let f = fixture();
    let answer = start(&f, &made(&f, "c", "b"), "s", &json!({}));
    let repo = folder(&f, &answer);
    let notice = answer.1["notice"].as_str().unwrap_or_default();
    assert_eq!(
        (real(&repo), notice.contains("not in a worktree")),
        (real(&root_of(&f, &f.to)), true),
        "{notice}"
    );
}

#[test]
fn a_lead_in_a_worktree_of_its_own_starts_its_workers_in_theirs_of_the_same_repository() {
    let (f, home) = in_a_repository();
    let task = made(&f, "c", "b");
    let lead = assignee(&f, &start(&f, &task, "s", &json!({ "preset": "lead" })));
    let answer = create_as(&f, Some(&lead), &launching("w", "worker", Some(&task)));
    let cwd = folder(&f, &answer);
    let name = answer.1["shortId"].as_str().unwrap();
    let trees = home.join("worktrees");
    assert_eq!(
        (
            root_of(&f, &lead),
            cwd.clone(),
            git(&cwd, &["branch", "--show-current"])
        ),
        (
            trees.join("T-1/repo"),
            trees.join(name).join("repo"),
            name.to_owned()
        )
    );
}

/// Where in `home` the one an agent launched in `from` starts in `dir` works.
fn started_from(f: &Fixture, home: &Path, from: &Path, dir: &Path) -> PathBuf {
    moved_to(f, &f.peer, from);
    let task = made(f, "c", "b");
    let started = start_as(f, Some(&f.peer), &task, "s", &json!({ "cwd": dir }));
    assert_eq!(started.0, 200, "{}", started.1);
    let at = folder(f, &started);
    at.strip_prefix(home).unwrap().to_owned()
}

#[test]
fn an_agent_starts_another_in_a_worktree_of_a_repository_next_to_its_own() {
    let (f, home) = in_a_repository();
    repository(&home.join("beside"));
    let at = started_from(&f, &home, &home.join("repo"), &home.join("beside"));
    assert_eq!(at, Path::new("worktrees/T-1/beside"));
    assert!(home.join(at).join("one").exists());
}

#[test]
fn an_agent_in_a_folder_that_is_no_repository_starts_another_in_one_below_it() {
    let (f, home) = in_a_repository();
    let at = started_from(&f, &home, &home, &home.join("repo"));
    assert_eq!(at, Path::new("worktrees/T-1/repo"));
}

#[test]
fn starts_a_reviewer_in_another_task_s_worktree_whoever_asks() {
    let (f, home) = in_a_repository();
    led(&f, "p", &f.to);
    let work = create_as(&f, Some(&f.to), &launching("w", "worker", None));
    let cwd = folder(&f, &work);
    let task = work.1["taskId"].as_str().unwrap();
    let called = f.called(task);
    let worker = assignee(&f, &work);
    let reviewing = |by: Option<&AgentId>, key: &str, of: &str| {
        let mut body = launching(key, "reviewer", None);
        body["launch"]["worktreeOf"] = json!(of);
        create_as(&f, by, &body)
    };
    let owner = reviewing(Some(&f.to), "r1", &called);
    let again = reviewing(Some(&f.to), "r1", task);
    let human = reviewing(None, "r2", &called);
    let other = reviewing(Some(&worker), "r3", &called);
    assert_eq!(
        (
            folder(&f, &owner),
            again.1["agentId"].clone(),
            folder(&f, &human),
            folder(&f, &other),
            std::fs::read_dir(home.join("worktrees")).unwrap().count()
        ),
        (cwd.clone(), owner.1["agentId"].clone(), cwd.clone(), cwd, 1)
    );
}

#[test]
fn an_agent_in_a_worktree_is_in_the_project_its_start_or_the_worktree_s_task_is_in() {
    let (f, home) = in_a_repository();
    let project = |answer: &(u16, Value)| {
        let agent = assignee(&f, answer).to_string();
        on_store(&f, move |store| store.reads().agent_project(&agent))
            .unwrap()
            .unwrap()
    };
    let mut body = launching("w", "worker", None);
    body["launch"]["cwd"] = json!("~/repo");
    let work = create_as(&f, None, &body);
    let mut body = launching("r", "reviewer", None);
    body["launch"]["worktreeOf"] = work.1["shortId"].clone();
    let review = create_as(&f, None, &body);
    assert_eq!(folder(&f, &review), folder(&f, &work));
    assert!(folder(&f, &work).starts_with(home.join("worktrees")));
    assert_eq!([project(&work), project(&review)], ["repo", "repo"]);
}

#[test]
fn refuses_a_start_in_the_worktree_of_a_task_that_has_none_launching_nothing() {
    let (f, _) = in_a_repository();
    let (one, other) = (made(&f, "c1", "b"), made(&f, "c2", "b"));
    let before = agents(&f);
    let answer = start_as(&f, None, &one, "s", &json!({ "worktreeOf": other }));
    assert_eq!(
        (refused(&answer), agents(&f)),
        (
            (
                400,
                "T-2 has no worktree to start in: no agent was started in one, or it is gone"
                    .to_owned()
            ),
            before
        )
    );
}

#[test]
fn starts_a_worktree_from_what_another_task_s_has_committed() {
    let (f, _) = in_a_repository();
    let first = start(&f, &made(&f, "c1", "b"), "s1", &json!({}));
    let there = folder(&f, &first);
    commit(&there, "two");
    let second = start(
        &f,
        &made(&f, "c2", "b"),
        "s2",
        &json!({ "worktreeFrom": "T-1" }),
    );
    let cwd = folder(&f, &second);
    assert_eq!(
        (
            git(&cwd, &["rev-parse", "HEAD"]),
            git(&cwd, &["branch", "--show-current"])
        ),
        (git(&there, &["rev-parse", "HEAD"]), "T-2".to_owned())
    );
}

#[test]
fn a_worktree_that_can_t_be_made_fails_the_start_naming_the_way_without_and_leaves_the_task_open() {
    let (f, home) = in_a_repository();
    git(&home.join("repo"), &["branch", "T-1"]);
    let task = made(&f, "c", "b");
    let failed = start(&f, &task, "s1", &json!({}));
    let without = start(&f, &task, "s2", &json!({ "worktree": false }));
    let said = failed.1.to_string();
    assert_eq!(
        (
            failed.0,
            said.contains("a branch T-1 is there already"),
            said.contains("--no-worktree"),
            without.0,
            home.join("worktrees/T-1").exists()
        ),
        (502, true, true, 200, false),
        "{said}"
    );
}

/// A fixture with two repositories in its home, `~/repo`, the project of its agents, and `~/other`,
/// the project `lark`, and an open task of `lark` that nobody is on.
fn with_a_task_of_another_project() -> (Fixture, PathBuf, String) {
    let (f, home) = in_a_repository();
    let other = home.join("other");
    repository(&other);
    with_project(&f, "lark", other.to_str().unwrap());
    let task = made_in(&f, "c", "lark");
    (f, home, task)
}

/// A task the human made in `project`.
fn made_in(f: &Fixture, key: &str, project: &str) -> String {
    let body = json!({ "idempotencyKey": key, "title": "t", "brief": "b", "project": project });
    let made = create_as(f, None, &body);
    assert_eq!(made.0, 200, "{}", made.1);
    made.1["taskId"].as_str().unwrap().to_owned()
}

/// Where in `home` the agent of `task` works that `by` starts on it from `from`, naming no folder,
/// and the first line of what the answer says of it.
fn starts_from(
    (f, home): (&Fixture, &Path),
    by: Option<&AgentId>,
    task: &str,
    from: &Path,
) -> (PathBuf, String) {
    let body = match by {
        None => json!({ "startedFrom": from }),
        Some(agent) => {
            moved_to(f, agent, from);
            json!({})
        }
    };
    let started = start_as(f, by, task, &format!("s-{task}-{}", by.is_some()), &body);
    assert_eq!(started.0, 200, "{}", started.1);
    let said = started.1["notice"].as_str().unwrap_or_default();
    let said = said.lines().next().unwrap_or_default().to_owned();
    let at = folder(f, &started);
    (at.strip_prefix(home).unwrap().to_owned(), said)
}

#[test]
fn a_start_from_outside_its_task_s_project_is_in_that_project_s_folder_and_says_so() {
    let (f, home, task) = with_a_task_of_another_project();
    let second = made_in(&f, "c2", "lark");
    let repo = home.join("repo");
    let said = format!(
        "Started from {}, the folder of the project lark, as {} isn't part of it: --dir names \
         another.",
        home.join("other").display(),
        repo.display()
    );
    let person = starts_from((&f, &home), None, &task, &repo);
    let agent = starts_from((&f, &home), Some(&f.peer), &second, &repo);
    let tree = |task: &str| Path::new("worktrees").join(f.called(task)).join("other");
    assert_eq!(
        [person, agent],
        [(tree(&task), said.clone()), (tree(&second), said)]
    );
}

#[test]
fn a_new_task_s_agent_starts_in_the_folder_of_the_project_the_task_is_made_in() {
    let (f, home, _) = with_a_task_of_another_project();
    let mut body = launching("w", "worker", None);
    body["project"] = json!("lark");
    body["launch"]["startedFrom"] = json!("~/repo");
    let answer = create_as(&f, None, &body);
    let at = folder(&f, &answer);
    assert!(at.starts_with(home.join("worktrees")), "{}", at.display());
    assert!(at.ends_with("other"), "{}", at.display());
}

#[test]
fn a_start_from_the_project_s_folder_or_a_worktree_of_its_repository_stays_where_it_is() {
    let (f, home, task) = with_a_task_of_another_project();
    let other = home.join("other");
    let (below, beside) = (other.join("docs"), home.join("beside"));
    std::fs::create_dir(&below).unwrap();
    commit(&below, "page");
    git(
        &other,
        &["worktree", "add", "--quiet", beside.to_str().unwrap()],
    );
    commit(&beside, "two");
    let tasks = [
        task,
        made_in(&f, "c2", "lark"),
        made_in(&f, "c3", "lark"),
        made_in(&f, "c4", "lark"),
    ];
    let on = (&f, &*home);
    let starts = [
        starts_from(on, None, &tasks[0], &below),
        starts_from(on, Some(&f.peer), &tasks[1], &below),
        starts_from(on, None, &tasks[2], &beside),
        starts_from(on, Some(&f.peer), &tasks[3], &beside),
    ];
    let within = ["other/docs", "other/docs", "other", "other"];
    for ((task, (at, said)), within) in tasks.iter().zip(starts).zip(within) {
        let tree = Path::new("worktrees").join(f.called(task)).join(within);
        assert_eq!(at, tree);
        assert!(!said.contains("--dir"), "{said}");
    }
}

#[test]
fn a_start_in_a_worktree_of_a_repository_below_the_project_s_folder_stays_there() {
    let (f, home) = in_a_repository();
    let all = home.join("all");
    let (one, beside) = (all.join("one"), home.join("beside"));
    repository(&one);
    git(
        &one,
        &["worktree", "add", "--quiet", beside.to_str().unwrap()],
    );
    with_project(&f, "lark", all.to_str().unwrap());
    let task = made_in(&f, "c", "lark");
    let (at, said) = starts_from((&f, &home), None, &task, &beside);
    assert_eq!(at, Path::new("worktrees").join(f.called(&task)).join("one"));
    assert!(!said.contains("--dir"), "{said}");
}

#[test]
fn a_folder_named_for_a_start_wins_over_its_task_s_project() {
    let (f, home, task) = with_a_task_of_another_project();
    let started = start(&f, &task, "s", &json!({}));
    let tree = Path::new("worktrees").join(f.called(&task)).join("repo");
    assert_eq!(folder(&f, &started), home.join(tree));
    let notice = started.1["notice"].as_str().unwrap();
    assert!(!notice.contains("--dir"), "{notice}");
}

#[test]
fn refuses_a_start_whose_task_s_project_has_lost_its_folder_naming_dir_and_launching_nothing() {
    let (f, home, task) = with_a_task_of_another_project();
    std::fs::rename(home.join("other"), home.join("moved")).unwrap();
    let before = agents(&f);
    let refused = start_as(&f, None, &task, "s", &json!({ "startedFrom": "~/repo" }));
    assert_eq!(
        (refused.0, refused.1["message"].as_str(), agents(&f)),
        (
            400,
            Some(
                format!(
                    "the folder of the project lark can't be started in: {} does not exist. Name \
                     another with --dir",
                    home.join("other").display()
                )
                .as_str()
            ),
            before
        )
    );
}

#[test]
fn a_task_in_no_project_or_in_one_without_a_folder_starts_where_its_start_is() {
    let (f, home) = in_a_repository();
    with_project(&f, "bare", "");
    let tasks = [made(&f, "c", "b"), made_in(&f, "c2", "bare")];
    for task in tasks {
        let (at, said) = starts_from((&f, &home), None, &task, &home.join("repo"));
        let tree = Path::new("worktrees").join(f.called(&task)).join("repo");
        assert_eq!(at, tree);
        assert!(!said.contains("--dir"), "{said}");
    }
}

#[test]
fn a_task_s_branch_is_named_by_the_pattern_and_title_of_its_first_start() {
    let (f, home) = in_a_repository();
    f.try_name_branches("me/{task}-{slug}").unwrap();
    let task = made_titled(&f, "c", "Fix the holder's restart", "b");
    let answer = start(&f, &task, "s", &json!({}));
    let cwd = folder(&f, &answer);
    let branch = "me/T-1-fix-the-holders-restart";
    let told = prompt(&f, &assignee(&f, &answer));
    assert_eq!(cwd, home.join("worktrees/T-1/repo"));
    assert_eq!(git(&cwd, &["branch", "--show-current"]), branch);
    assert!(
        told.contains(&format!("on the new branch {branch}, from ")),
        "{told}"
    );

    commit(&cwd, "work");
    free_again(&f, &task, &assignee(&f, &answer), "k");
    git(
        &home.join("repo"),
        &["worktree", "remove", cwd.to_str().unwrap()],
    );
    f.try_name_branches("{task}").unwrap();
    let again = start(&f, &task, "s2", &json!({}));
    assert_eq!(again.0, 200, "{}", again.1);
    assert_eq!(git(&cwd, &["branch", "--show-current"]), branch);
    assert!(cwd.join("work").exists());
}
