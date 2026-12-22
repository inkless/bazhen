use bazhen_protocol::agents::CWD_MAX_BYTES;
use bazhen_protocol::ids::TerminalId;
use bazhen_protocol::shells::{COMMAND_LINE_MAX_BYTES, PROGRAM_NAME_MAX, SHELL_NAME_MAX_CHARS};
use bazhen_protocol::views::{ShellArgs, ShellPage, ShellRow};

use crate::testing::view;
use crate::views::shell_list::tests::{BODY_BUDGET, Fixture, id};

fn page(f: &Fixture, shell: &str) -> Option<ShellPage> {
    let snapshot = crate::SnapshotView {
        shells_report: true,
        ..view()
    };
    let args = ShellArgs {
        id: TerminalId::parse(shell).unwrap(),
    };
    f.store.reads().shell_page(&args, &snapshot).unwrap()
}

fn row(f: &Fixture, shell: &str) -> ShellRow {
    let mut rows = page(f, shell).unwrap().lists.shell;
    assert_eq!(rows.len(), 1);
    rows.remove(0)
}

#[test]
fn serves_the_shell_asked_for_alone_standalone_or_an_agents() {
    let f = Fixture::new("shell-one");
    let standalone = f.shell(1, "/w/a", "running", false);
    let linked = f.shell(2, "/w/b", "failed", true);

    let shown = [&standalone, &linked].map(|shell| {
        let row = row(&f, shell);
        (
            row.shell.id.as_str().to_owned(),
            row.label,
            row.shell.linked_agent_id.is_some(),
        )
    });

    assert_eq!(
        shown,
        [
            (standalone, "a".to_owned(), false),
            (linked, "b".to_owned(), true),
        ]
    );
}

#[test]
fn shows_a_shells_name_last_command_and_folders_whole_and_its_label_cut() {
    let f = Fixture::new("shell-whole");
    let cwd = format!("/{}", "c".repeat(300));
    let shell = f.shell(1, &cwd, "lost", false);
    let (name, command, now_in) = (
        "é".repeat(150),
        format!("echo {}", "x".repeat(300)),
        format!("/{}", "d".repeat(300)),
    );
    f.store
        .db
        .execute(
            "UPDATE terminals SET name = ?1, last_command = ?2, current_cwd = ?3 WHERE id = ?4",
            (&name, &command, &now_in, &shell),
        )
        .unwrap();

    let row = row(&f, &shell);

    assert_eq!(row.shell.name, Some(name));
    assert_eq!(row.shell.last_command, Some(command));
    assert_eq!(row.shell.cwd, cwd);
    assert_eq!(row.shell.current_cwd, Some(now_in));
    assert_eq!(row.label, "é".repeat(100));
}

#[test]
fn shows_none_for_a_shell_closed_or_never_opened_or_an_agents_own_terminal() {
    let f = Fixture::new("shell-none");
    let closed = f.shell(1, "/w", "closed", false);
    let agents_own = f.shell(2, "/w", "running", false);
    f.sql(&format!(
        "UPDATE terminals SET kind = 'agent' WHERE id = '{agents_own}'"
    ));
    let open = f.shell(3, "/w", "running", false);

    let shown =
        [&closed, &agents_own, &id("term", 4), &open].map(|shell| page(&f, shell).is_some());

    assert_eq!(shown, [false, false, false, true]);
}

#[test]
fn keeps_a_shell_with_every_field_at_its_longest_within_the_budget_named_or_not() {
    let f = Fixture::new("shell-largest");
    let folder = format!("/{}", "\u{1}".repeat(CWD_MAX_BYTES - 1));
    let name = "\u{1f600}".repeat(SHELL_NAME_MAX_CHARS);
    for (n, name) in [(1, Some(name)), (2, None)] {
        let shell = f.shell(n, &folder, "lost", true);
        f.store
            .db
            .execute(
                "UPDATE terminals SET name = ?1, last_command = ?2, current_cwd = cwd,
                   foreground = ?3 WHERE id = ?4",
                (
                    &name,
                    "\"".repeat(COMMAND_LINE_MAX_BYTES),
                    serde_json::json!({
                        "command": "\u{1}".repeat(PROGRAM_NAME_MAX),
                        "since": "2026-12-01T00:00:00.000Z"
                    })
                    .to_string(),
                    &shell,
                ),
            )
            .unwrap();

        let page = page(&f, &shell).unwrap();

        let row = &page.lists.shell[0];
        assert!(row.busy && row.shell.last_command.is_some());
        let bytes = serde_json::to_vec(&page).unwrap().len();
        assert!(bytes < BODY_BUDGET, "{name:?}: {bytes}");
    }
}
