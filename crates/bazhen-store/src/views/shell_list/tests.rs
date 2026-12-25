use bazhen_protocol::views::{ShellListArgs, ShellListView};

use crate::Store;
use crate::testing::{TempDir, view};

pub(crate) fn id(prefix: &str, n: u16) -> String {
    format!("{prefix}_0190000000007000800000000000{n:04}")
}

/// What the defaults show of a machine with many shells open.
pub(crate) const BODY_BUDGET: usize = 64 << 10;

const BODY_SERVED_MAX: usize = 1 << 20;

pub(crate) struct Fixture {
    _dir: TempDir,
    pub(crate) store: Store,
}

impl Fixture {
    pub(crate) fn new(name: &str) -> Self {
        let dir = TempDir::new(name);
        let store = Store::open(&dir.db("shells.db")).unwrap();
        let fixture = Self { _dir: dir, store };
        let event = fixture.event();
        fixture.sql(&format!(
            "INSERT INTO environments (id, kind, created_event_id)
               VALUES ('{}', 'local', {event});
             INSERT INTO agent_sessions (id, environment_id, harness, project, cwd, state,
               created_event_id, updated_event_id)
               VALUES ('{}', '{}', 'claude-code', 'p', '/w', 'running', {event}, {event})",
            id("env", 1),
            id("agent", 1),
            id("env", 1)
        ));
        fixture
    }

    pub(crate) fn sql(&self, sql: &str) {
        self.store.db.execute_batch(sql).unwrap();
    }

    fn event(&self) -> i64 {
        self.store
            .db
            .execute(
                "INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
                   SELECT id, '2026-12-01T00:00:00.000Z', 'x', 'x', 'x', 'system', '{}' FROM host",
                [],
            )
            .unwrap();
        self.store.db.last_insert_rowid()
    }

    pub(crate) fn shell(&self, n: u16, cwd: &str, state: &str, linked: bool) -> String {
        let shell = id("term", n);
        let event = self.event();
        let agent = linked.then(|| id("agent", 1));
        self.store
            .db
            .execute(
                "INSERT INTO terminals (id, host_id, environment_id, state, generation, runtime,
                   locator, kind, cwd, linked_agent_id, created_event_id, updated_event_id)
                   SELECT ?1, id, ?2, ?3, 0, 'tmux', '{}', 'shell', ?4, ?5, ?6, ?6 FROM host",
                (&shell, id("env", 1), state, cwd, agent, event),
            )
            .unwrap();
        shell
    }

    fn view(&self, shown: u32) -> ShellListView {
        let snapshot = crate::SnapshotView {
            shells_report: true,
            ..view()
        };
        self.store
            .reads()
            .shell_list(ShellListArgs { shown }, &snapshot)
            .unwrap()
    }
}

fn listed(view: &ShellListView) -> Vec<&str> {
    view.lists
        .shells
        .iter()
        .map(|row| row.id.as_str())
        .collect()
}

#[test]
fn lists_every_shell_not_closed_linked_or_not_in_its_folder_the_folders_by_label() {
    let f = Fixture::new("shells-folders");
    let b = f.shell(1, "/w/b", "running", false);
    let linked = f.shell(2, "/w/a/", "running", true);
    f.shell(3, "/w/a/", "closed", false);
    let standalone = f.shell(4, "/w/a/", "lost", false);
    let other_a = f.shell(5, "/x/a", "running", false);

    let shells = f.view(100);

    let folders: Vec<(&str, Vec<&str>)> = shells
        .lists
        .folders
        .iter()
        .map(|folder| {
            (
                folder.label.as_str(),
                folder
                    .shell_ids
                    .iter()
                    .map(bazhen_protocol::ids::Id::as_str)
                    .collect(),
            )
        })
        .collect();
    assert_eq!(
        folders,
        [
            ("a", vec![linked.as_str(), standalone.as_str()]),
            ("a", vec![other_a.as_str()]),
            ("b", vec![b.as_str()]),
        ]
    );
    assert_eq!(listed(&shells), [&linked, &standalone, &other_a, &b]);
    let links: Vec<bool> = shells
        .lists
        .shells
        .iter()
        .map(|row| row.linked_agent_id.is_some())
        .collect();
    assert_eq!(links, [true, false, false, false]);
    assert_eq!(shells.fields.shell_count, 4);
}

#[test]
fn groups_a_folder_with_a_trailing_slash_as_one_under_the_id_recent_folders_gives_it() {
    let f = Fixture::new("shells-slash");
    f.shell(1, "/w/a", "running", false);
    f.shell(2, "/w/a/", "running", false);

    let shells = f.view(100);

    let recent = f
        .store
        .reads()
        .recent_folders(
            bazhen_protocol::views::RecentFoldersArgs { shown: 20 },
            "/worktrees",
        )
        .unwrap();
    let ids = |folder: &str| {
        let row = recent.lists.folders.iter().find(|row| row.folder == folder);
        row.map(|row| (row.id.clone(), 2))
    };
    let grouped: Vec<_> = shells
        .lists
        .folders
        .iter()
        .map(|folder| Some((folder.id.clone(), folder.shell_ids.len())))
        .collect();
    assert_eq!(grouped, [ids("/w/a")]);
}

#[test]
fn shows_the_newest_opened_as_many_as_shown_and_counts_every_shell() {
    let f = Fixture::new("shells-shown");
    let shells: Vec<String> = (1..=25)
        .map(|n| f.shell(n, "/w", "running", n % 2 == 0))
        .collect();

    let twenty = f.view(20);
    let none = f.view(0);

    assert_eq!(listed(&twenty), shells[5..]);
    assert_eq!(twenty.lists.folders[0].shell_ids.len(), 20);
    assert_eq!(twenty.fields.shell_count, 25);
    assert!(none.lists.shells.is_empty() && none.lists.folders.is_empty());
    assert_eq!(none.fields.shell_count, 25);
}

#[test]
fn keeps_two_folders_apart_whose_paths_share_all_that_is_shown_of_them() {
    let f = Fixture::new("shells-long-folders");
    let one = format!("/{}", "a".repeat(300));
    let two = format!("/{}b", "a".repeat(299));
    f.shell(1, &one, "running", false);
    f.shell(2, &two, "running", false);

    let shells = f.view(100);

    let folders = &shells.lists.folders;
    assert_eq!(folders.len(), 2);
    assert_eq!(folders[0].label, folders[1].label);
    assert_ne!(folders[0].id, folders[1].id);
    let rows = &shells.lists.shells;
    assert_eq!(rows[0].cwd, rows[1].cwd);
}

#[test]
fn cuts_what_a_row_shows_of_its_name_and_folders() {
    let f = Fixture::new("shells-cut");
    let shell = f.shell(1, &format!("/{}", "c".repeat(300)), "lost", false);
    f.store
        .db
        .execute(
            "UPDATE terminals SET name = ?1, current_cwd = ?2 WHERE id = ?3",
            (
                format!("n\t{}", "x".repeat(300)),
                format!("/{}", "d".repeat(300)),
                &shell,
            ),
        )
        .unwrap();

    let shells = f.view(100);

    let row = &shells.lists.shells[0];
    let named = format!("n {}", "x".repeat(198));
    assert_eq!(row.name.as_deref(), Some(named.as_str()));
    assert_eq!(row.label, named);
    assert_eq!(row.cwd, format!("/{}", "c".repeat(199)));
    assert_eq!(
        row.current_cwd.as_deref(),
        Some(format!("/{}", "d".repeat(199)).as_str())
    );
    assert_eq!(shells.lists.folders[0].label, "c".repeat(200));
}

#[test]
fn shows_whether_a_shell_is_still_opening_started_given_up_or_can_type_its_line_back() {
    let f = Fixture::new("shells-stuck");
    let opening = f.shell(1, "/w", "creating", false);
    f.shell(2, "/w", "running", false);
    let given_up = f.shell(3, "/w", "closing", false);
    let lost = f.shell(4, "/w", "lost", false);
    f.sql(&format!(
        "UPDATE terminals SET locator = NULL WHERE id IN ('{opening}', '{given_up}');
         UPDATE terminals SET last_command = 'make' WHERE id = '{lost}';
         INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
           SELECT id, '2026-12-01T00:00:01.000Z', 'terminal.closing', 'terminal', '{given_up}',
             'system', '{{}}' FROM host"
    ));

    let shells = f.view(100);

    let rows: Vec<_> = shells
        .lists
        .shells
        .iter()
        .map(|row| {
            (
                row.creating_since.as_deref(),
                row.started,
                row.given_up,
                row.retypeable,
            )
        })
        .collect();
    let opened = Some("2026-12-01T00:00:00.000Z");
    assert_eq!(
        rows,
        [
            (opened, Some(false), false, false),
            (None, Some(true), false, false),
            (None, Some(false), true, false),
            (None, Some(true), false, true),
        ]
    );
}

#[test]
fn shows_the_generation_a_close_or_a_restart_of_a_shell_names() {
    let f = Fixture::new("shells-generation");
    f.shell(1, "/w", "running", false);
    let replaced = f.shell(2, "/w", "running", false);
    f.sql(&format!(
        "UPDATE terminals SET generation = 3 WHERE id = '{replaced}'"
    ));

    let generations: Vec<u64> = f
        .view(100)
        .lists
        .shells
        .iter()
        .map(|row| row.generation)
        .collect();
    assert_eq!(generations, [0, 3]);
}

#[test]
fn keeps_a_body_of_the_defaults_within_its_budget_however_many_shells_are_open() {
    let f = Fixture::new("shells-defaults");
    for n in 1..=300 {
        let shell = f.shell(
            n,
            &format!("/home/someone/.worktrees/gz--bz-{n}-a-fairly-long-branch-name/bazhen"),
            "running",
            n % 2 == 0,
        );
        f.store
            .db
            .execute(
                "UPDATE terminals SET name = ?1, foreground = ?2 WHERE id = ?3",
                (
                    format!("shell-{n}"),
                    r#"{"command":"cargo nextest run","since":"2026-12-01T00:00:00.000Z"}"#,
                    &shell,
                ),
            )
            .unwrap();
    }

    let shown = ShellListArgs::default().shown;

    let shells = f.view(shown);

    assert_eq!(shells.lists.shells.len(), usize::try_from(shown).unwrap());
    let bytes = serde_json::to_vec(&shells).unwrap().len();
    assert!(bytes < BODY_BUDGET, "{bytes}");
}

#[test]
fn keeps_a_hundred_or_the_most_shown_at_their_longest_under_half_what_is_served() {
    let f = Fixture::new("shells-largest");
    for n in 1..=250 {
        let shell = f.shell(n, &format!("{n}{}", "\"".repeat(2000)), "creating", true);
        f.store
            .db
            .execute(
                "UPDATE terminals SET last_command = ?1, name = ?1, current_cwd = ?1,
                   locator = NULL WHERE id = ?2",
                ("\"\u{1}".repeat(1000), &shell),
            )
            .unwrap();
    }

    for shown in [100, 200] {
        let shells = f.view(shown);

        let shown = usize::try_from(shown).unwrap();
        assert_eq!(shells.lists.shells.len(), shown);
        assert_eq!(shells.lists.folders.len(), shown);
        assert!(shells.lists.shells.iter().all(|row| {
            row.creating_since.is_some()
                && row.started == Some(false)
                && !(row.busy || row.needs_restart)
        }));
        let bytes = serde_json::to_vec(&shells).unwrap().len();
        assert!(bytes < BODY_SERVED_MAX / 2, "{shown}: {bytes}");
    }
}
