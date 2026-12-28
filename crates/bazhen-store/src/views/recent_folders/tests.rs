use bazhen_protocol::views::{RECENT_FOLDER_MAX_BYTES, RecentFoldersArgs, RecentFoldersView};

use crate::views::shell_list::tests::{Fixture, id};

/// Half of what a socket holds unsent before whole views wait their turn.
const BODY_BUDGET: usize = 128 << 10;

/// The fixture's store with no use of a folder in it yet: its own agent is one an agent started.
fn unused(name: &str) -> Fixture {
    let f = Fixture::new(name);
    f.sql("UPDATE agent_sessions SET launched_by = id");
    f
}

/// Records agent `n` in `cwd`, as the event at `minute` past midnight, started by the fixture's
/// agent if `by_agent`.
fn agent(f: &Fixture, n: u16, cwd: &str, (minute, state): (u16, &str), by_agent: bool) {
    let by = if by_agent {
        format!("'{}'", id("agent", 1))
    } else {
        "NULL".to_owned()
    };
    f.sql(&format!(
        "INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
           SELECT id, '2026-12-01T00:{minute:02}:00.000Z', 'x', 'x', 'x', 'system', '{{}}' FROM host;
         INSERT INTO agent_sessions (id, environment_id, harness, project, cwd, state, launched_by,
           created_event_id, updated_event_id)
           SELECT '{}', '{}', 'codex', 'p', '{cwd}', '{state}', {by}, max(id), max(id) FROM events",
        id("agent", n),
        id("env", 1),
    ));
}

/// Opens shell `n` in `cwd`, at `minute` past midnight.
fn shell(f: &Fixture, n: u16, cwd: &str, (minute, state): (u16, &str), linked: bool) {
    f.shell(n, cwd, state, linked);
    f.sql(&format!(
        "UPDATE events SET ts = '2026-12-01T00:{minute:02}:00.000Z'
           WHERE id = (SELECT max(id) FROM events)"
    ));
}

fn view(f: &Fixture, shown: u32) -> RecentFoldersView {
    f.store
        .reads()
        .recent_folders(RecentFoldersArgs { shown }, "/worktrees")
        .unwrap()
}

fn folders(view: &RecentFoldersView) -> Vec<(&str, &str)> {
    view.lists
        .folders
        .iter()
        .map(|row| (row.folder.as_str(), row.used_at.split(':').nth(1).unwrap()))
        .collect()
}

#[test]
fn lists_each_folder_once_at_its_last_use_by_an_agent_or_a_shell_ended_or_not() {
    let f = unused("recent-order");
    agent(&f, 2, "/w/a", (1, "running"), false);
    shell(&f, 1, "/w/b", (2, "closed"), false);
    agent(&f, 3, "/w/c", (3, "closed"), false);
    shell(&f, 2, "/w/a", (4, "running"), false);
    agent(&f, 4, "/w/b", (5, "failed"), false);

    let view = view(&f, 20);

    assert_eq!(
        folders(&view),
        [("/w/b", "05"), ("/w/a", "04"), ("/w/c", "03")]
    );
    assert_eq!(view.fields.folder_count, 3);
}

#[test]
fn counts_an_agents_latest_start_rather_than_its_launch() {
    let f = unused("recent-relaunch");
    agent(&f, 2, "/w/again", (1, "running"), false);
    agent(&f, 3, "/w/once", (2, "running"), false);
    f.sql(&format!(
        "INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
           SELECT id, '2026-12-01T00:03:00.000Z', 'x', 'x', 'x', 'system', '{{}}' FROM host;
         UPDATE agent_sessions SET last_started_event_id = (SELECT max(id) FROM events)
           WHERE id = '{}'",
        id("agent", 2)
    ));

    assert_eq!(
        folders(&view(&f, 20)),
        [("/w/again", "03"), ("/w/once", "02")]
    );
}

#[test]
fn leaves_out_a_shell_whose_folder_isnt_known() {
    let f = unused("recent-unknown");
    shell(&f, 1, "/w/a", (1, "closed"), false);
    shell(&f, 2, "/w/b", (2, "closed"), false);
    f.sql(&format!(
        "UPDATE terminals SET cwd = NULL WHERE id = '{}'",
        id("term", 2)
    ));

    assert_eq!(folders(&view(&f, 20)), [("/w/a", "01")]);
}

#[test]
fn leaves_out_the_folders_agents_started_agents_in_and_of_agents_own_shells() {
    let f = unused("recent-human");
    agent(&f, 2, "/w/mine", (1, "running"), false);
    agent(&f, 3, "/w/worktree", (2, "running"), true);
    shell(&f, 1, "/w/linked", (3, "running"), true);

    assert_eq!(folders(&view(&f, 20)), [("/w/mine", "01")]);
}

#[test]
fn leaves_out_the_folder_here_of_an_agent_on_another_computer() {
    let f = unused("recent-elsewhere");
    agent(&f, 2, "/home/ada", (1, "running"), false);
    agent(&f, 3, "/repo", (2, "running"), false);
    f.sql(r#"UPDATE agent_sessions SET remote = '{"folder":"/w"}' WHERE cwd = '/home/ada'"#);
    let view = view(&f, 10);
    let shown: Vec<_> = folders(&view)
        .into_iter()
        .map(|(folder, _)| folder)
        .collect();
    assert_eq!(shown, ["/repo"]);
}

#[test]
fn takes_a_folder_with_a_trailing_slash_for_the_same_one_and_keeps_the_root() {
    let f = unused("recent-slash");
    agent(&f, 2, "/w/a", (1, "running"), false);
    shell(&f, 1, "/w/a/", (2, "running"), false);
    shell(&f, 2, "/", (3, "running"), false);

    assert_eq!(folders(&view(&f, 20)), [("/", "03"), ("/w/a", "02")]);
}

#[test]
fn gives_a_folder_whole_or_counts_it_as_too_long() {
    let f = unused("recent-long");
    let longest = format!("/{}", "a".repeat(RECENT_FOLDER_MAX_BYTES - 1));
    agent(&f, 2, &longest, (1, "running"), false);
    agent(&f, 3, &format!("{longest}a"), (2, "running"), false);

    let view = view(&f, 20);

    assert_eq!(folders(&view), [(longest.as_str(), "01")]);
    assert_eq!(
        (view.fields.folder_count, view.fields.too_long_count),
        (1, 1)
    );
}

#[test]
fn counts_the_folders_there_are_when_it_shows_none() {
    let f = unused("recent-none");
    agent(&f, 2, "/w/a", (1, "running"), false);

    let view = view(&f, 0);

    assert_eq!((folders(&view), view.fields.folder_count), (vec![], 1));
}

#[test]
fn shows_the_latest_as_many_as_asked_and_counts_them_all_within_its_budget() {
    let f = unused("recent-shown");
    for n in 1..=120 {
        let cwd = format!("/{n:03}{}", "a".repeat(RECENT_FOLDER_MAX_BYTES - 4));
        shell(&f, n, &cwd, (n % 60, "running"), false);
    }

    let all = view(&f, 100);
    let some = view(&f, 20);

    let latest_first = |view: &RecentFoldersView| view.lists.folders[0].folder.starts_with("/120");
    assert_eq!(
        (all.lists.folders.len(), some.lists.folders.len()),
        (100, 20)
    );
    assert!(latest_first(&all) && latest_first(&some));
    assert_eq!(
        (all.fields.folder_count, some.fields.folder_count),
        (120, 120)
    );
    let bytes = serde_json::to_vec(&all).unwrap().len();
    assert!(bytes < BODY_BUDGET, "{bytes}");
}

#[test]
fn leaves_out_the_folder_it_is_told_and_what_is_below_it_alone() {
    let f = unused("recent-besides");
    agent(&f, 2, "/worktrees/LK-1/app", (2, "running"), false);
    shell(&f, 3, "/worktrees/LK-1/app/web", (3, "running"), false);
    agent(&f, 4, "/worktrees", (4, "exited"), false);
    agent(&f, 5, "/worktrees-of-mine", (5, "running"), false);
    let seen = view(&f, 5);
    assert_eq!(folders(&seen), [("/worktrees-of-mine", "05")]);
}
