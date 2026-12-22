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
fn calls_a_shells_agent_what_a_row_calls_it_now() {
    let f = Fixture::new("shell-agent");
    let standalone = f.shell(1, "/w", "running", false);
    let linked = f.shell(2, "/w", "running", true);
    let lead = id("agent", 1);
    let label = |shell: &str| row(&f, shell).linked_agent_label;

    let mut labels = vec![label(&standalone), label(&linked)];
    for change in [
        "name = 'lead'".to_owned(),
        "state = 'closed'".to_owned(),
        format!("name = NULL, project = '{}'", "p".repeat(300)),
    ] {
        f.sql(&format!(
            "UPDATE agent_sessions SET {change} WHERE id = '{lead}'"
        ));
        labels.push(label(&linked));
    }

    assert_eq!(
        labels,
        [
            None,
            Some("p (000001)".to_owned()),
            Some("lead".to_owned()),
            Some("lead (000001)".to_owned()),
            Some(format!("{} (000001)", "p".repeat(200))),
        ]
    );
}

#[test]
fn says_a_linked_agent_the_store_lacks_by_its_id_with_no_label() {
    let f = Fixture::new("shell-agent-gone");
    let shell = f.shell(1, "/w", "running", true);
    let gone = id("agent", 9);
    f.sql("PRAGMA foreign_keys = OFF");
    f.sql(&format!("UPDATE terminals SET linked_agent_id = '{gone}'"));

    let row = row(&f, &shell);

    assert_eq!(
        (
            row.shell
                .linked_agent_id
                .as_ref()
                .map(|agent| agent.as_str()),
            row.linked_agent_label.as_deref()
        ),
        (Some(gone.as_str()), None)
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
        f.sql(&format!(
            "UPDATE agent_sessions SET project = '{}'",
            "\"".repeat(2000)
        ));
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
