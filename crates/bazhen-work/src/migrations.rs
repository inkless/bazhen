//! The work layer's migrations, in the order a database runs them, after the core's. One is never
//! edited, renamed or removed: it has run on users' databases, and the binary's `shipped.jsonl`
//! holds it there.

use bazhen_store::Migration;

pub(crate) const MIGRATIONS: &[Migration] = &[
    Migration {
        name: "2026-12-20-adopt-tasks",
        sql: include_str!("migrations/2026-12-20-adopt-tasks.sql"),
        run: None,
    },
    Migration {
        name: "2026-12-20-escalations",
        sql: include_str!("migrations/2026-12-20-escalations.sql"),
        run: None,
    },
    Migration {
        name: "2026-12-22-agent-notes-to-file",
        sql: include_str!("migrations/2026-12-22-agent-notes-to-file.sql"),
        run: None,
    },
    Migration {
        name: "2026-12-22-task-finished-at",
        sql: include_str!("migrations/2026-12-22-task-finished-at.sql"),
        run: None,
    },
    Migration {
        name: "2026-12-22-projects",
        sql: include_str!("migrations/2026-12-22-projects.sql"),
        run: None,
    },
    Migration {
        name: "2026-12-24-escalations-fell",
        sql: include_str!("migrations/2026-12-24-escalations-fell.sql"),
        run: None,
    },
    Migration {
        name: "2026-12-24-questions",
        sql: include_str!("migrations/2026-12-24-questions.sql"),
        run: None,
    },
    Migration {
        name: "2026-12-24-question-turns",
        sql: include_str!("migrations/2026-12-24-question-turns.sql"),
        run: None,
    },
    Migration {
        name: "2026-12-25-asked-first",
        sql: include_str!("migrations/2026-12-25-asked-first.sql"),
        run: None,
    },
    Migration {
        name: "2026-12-25-task-plans",
        sql: include_str!("migrations/2026-12-25-task-plans.sql"),
        run: None,
    },
    Migration {
        name: "2026-12-25-task-short-ids",
        sql: include_str!("migrations/2026-12-25-task-short-ids.sql"),
        run: None,
    },
    Migration {
        name: "2026-12-25-asked-first-dropped",
        sql: include_str!("migrations/2026-12-25-asked-first-dropped.sql"),
        run: None,
    },
    Migration {
        name: "2026-12-25-project-places",
        sql: include_str!("migrations/2026-12-25-project-places.sql"),
        run: None,
    },
    Migration {
        name: "2026-12-25-handoff-notes-plain",
        sql: include_str!("migrations/2026-12-25-handoff-notes-plain.sql"),
        run: None,
    },
    Migration {
        name: "2026-12-25-names-made-projects",
        sql: include_str!("migrations/2026-12-25-names-made-projects.sql"),
        run: None,
    },
    Migration {
        name: "2026-12-25-task-links",
        sql: include_str!("migrations/2026-12-25-task-links.sql"),
        run: None,
    },
    Migration {
        name: "2026-12-25-project-worktrees",
        sql: include_str!("migrations/2026-12-25-project-worktrees.sql"),
        run: None,
    },
    Migration {
        name: "2026-12-26-task-finished-by",
        sql: include_str!("migrations/2026-12-26-task-finished-by.sql"),
        run: None,
    },
    Migration {
        name: "2026-12-26-assignment-preset-optional",
        sql: include_str!("migrations/2026-12-26-assignment-preset-optional.sql"),
        run: None,
    },
    Migration {
        name: "2026-12-27-notebook-opened",
        sql: include_str!("migrations/2026-12-27-notebook-opened.sql"),
        run: None,
    },
    Migration {
        name: "2026-12-28-agent-notes-folders",
        sql: include_str!("migrations/2026-12-28-agent-notes-folders.sql"),
        run: None,
    },
    Migration {
        name: "2026-12-29-asked-pages",
        sql: include_str!("migrations/2026-12-29-asked-pages.sql"),
        run: None,
    },
    Migration {
        name: "2026-12-29-notebook-pinned",
        sql: include_str!("migrations/2026-12-29-notebook-pinned.sql"),
        run: None,
    },
];

#[cfg(test)]
mod tests;
