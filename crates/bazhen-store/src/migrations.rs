//! Every migration, in the order a database runs them. Each the TypeScript daemon shipped has its
//! name and SQL copied byte for byte, and its code ported, so a database that daemon migrated has
//! this store's schema. `fixture.rs` holds them to what the TypeScript daemon ran.

use std::collections::BTreeMap;

use rusqlite::Connection;

/// One step of the schema.
#[derive(Debug, Clone, Copy)]
pub struct Migration {
    /// `YYYY-MM-DD-slug`, the day it was written.
    pub name: &'static str,
    pub sql: &'static str,
    /// What SQL can't say, run after `sql` in the same transaction.
    pub run: Option<fn(&Connection) -> rusqlite::Result<()>>,
}

/// A migration that is SQL only.
const fn sql(name: &'static str, sql: &'static str) -> Migration {
    Migration {
        name,
        sql,
        run: None,
    }
}

/// A database runs each migration it hasn't recorded, in this order. One is never edited,
/// renamed or removed: it has run on users' databases.
pub const MIGRATIONS: &[Migration] = &[
    sql(
        "2026-11-01-host-events-terminals",
        include_str!("migrations/2026-11-01-host-events-terminals.sql"),
    ),
    sql(
        "2026-11-11-agent-sessions",
        include_str!("migrations/2026-11-11-agent-sessions.sql"),
    ),
    sql(
        "2026-11-11-attachments-and-leases",
        include_str!("migrations/2026-11-11-attachments-and-leases.sql"),
    ),
    sql(
        "2026-11-12-mailbox-and-attention",
        include_str!("migrations/2026-11-12-mailbox-and-attention.sql"),
    ),
    sql(
        "2026-11-12-mailbox-first-offered",
        include_str!("migrations/2026-11-12-mailbox-first-offered.sql"),
    ),
    sql(
        "2026-11-12-event-log-epoch",
        include_str!("migrations/2026-11-12-event-log-epoch.sql"),
    ),
    sql(
        "2026-11-12-terminal-exit",
        include_str!("migrations/2026-11-12-terminal-exit.sql"),
    ),
    sql(
        "2026-11-12-harness-versions",
        include_str!("migrations/2026-11-12-harness-versions.sql"),
    ),
    sql(
        "2026-11-12-activity-latest",
        include_str!("migrations/2026-11-12-activity-latest.sql"),
    ),
    sql(
        "2026-11-12-mailbox-failures",
        include_str!("migrations/2026-11-12-mailbox-failures.sql"),
    ),
    sql(
        "2026-11-12-terminal-theme",
        include_str!("migrations/2026-11-12-terminal-theme.sql"),
    ),
    sql(
        "2026-11-12-agent-usage",
        include_str!("migrations/2026-11-12-agent-usage.sql"),
    ),
    sql(
        "2026-11-12-shell-terminals",
        include_str!("migrations/2026-11-12-shell-terminals.sql"),
    ),
    sql(
        "2026-11-12-attention-kinds",
        include_str!("migrations/2026-11-12-attention-kinds.sql"),
    ),
    sql(
        "2026-11-13-shell-names",
        include_str!("migrations/2026-11-13-shell-names.sql"),
    ),
    sql(
        "2026-11-13-tasks-and-assignments",
        include_str!("migrations/2026-11-13-tasks-and-assignments.sql"),
    ),
    sql(
        "2026-11-13-devices",
        include_str!("migrations/2026-11-13-devices.sql"),
    ),
    sql(
        "2026-11-13-shell-foreground",
        include_str!("migrations/2026-11-13-shell-foreground.sql"),
    ),
    sql(
        "2026-11-13-task-delegated-from",
        include_str!("migrations/2026-11-13-task-delegated-from.sql"),
    ),
    sql(
        "2026-11-13-agent-transcript",
        include_str!("migrations/2026-11-13-agent-transcript.sql"),
    ),
    sql(
        "2026-11-13-agent-launched-by",
        include_str!("migrations/2026-11-13-agent-launched-by.sql"),
    ),
    sql(
        "2026-11-15-notices",
        include_str!("migrations/2026-11-15-notices.sql"),
    ),
    sql(
        "2026-11-15-shell-last-command",
        include_str!("migrations/2026-11-15-shell-last-command.sql"),
    ),
    Migration {
        run: Some(name_every_agent),
        ..sql(
            "2026-11-15-agent-names",
            include_str!("migrations/2026-11-15-agent-names.sql"),
        )
    },
    sql(
        "2026-11-15-observed-messages",
        include_str!("migrations/2026-11-15-observed-messages.sql"),
    ),
    sql(
        "2026-11-15-task-notes",
        include_str!("migrations/2026-11-15-task-notes.sql"),
    ),
    sql(
        "2026-11-15-terminal-runtime-kind",
        include_str!("migrations/2026-11-15-terminal-runtime-kind.sql"),
    ),
    sql(
        "2026-11-15-terminal-restart-protocol",
        include_str!("migrations/2026-11-15-terminal-restart-protocol.sql"),
    ),
    sql(
        "2026-11-16-agent-tokens",
        include_str!("migrations/2026-11-16-agent-tokens.sql"),
    ),
    sql(
        "2026-11-16-agent-roles",
        include_str!("migrations/2026-11-16-agent-roles.sql"),
    ),
    sql(
        "2026-11-18-agent-compact-window",
        include_str!("migrations/2026-11-18-agent-compact-window.sql"),
    ),
    sql(
        "2026-11-18-mailbox-sender-and-settled",
        include_str!("migrations/2026-11-18-mailbox-sender-and-settled.sql"),
    ),
    sql(
        "2026-11-25-device-forwarded",
        include_str!("migrations/2026-11-25-device-forwarded.sql"),
    ),
    sql(
        "2026-12-13-agent-last-start",
        include_str!("migrations/2026-12-13-agent-last-start.sql"),
    ),
    sql(
        "2026-12-13-attention-detail",
        include_str!("migrations/2026-12-13-attention-detail.sql"),
    ),
    sql(
        "2026-12-13-mailbox-words",
        include_str!("migrations/2026-12-13-mailbox-words.sql"),
    ),
    sql(
        "2026-12-13-agent-model-and-mode",
        include_str!("migrations/2026-12-13-agent-model-and-mode.sql"),
    ),
    sql(
        "2026-12-14-agent-prompts",
        include_str!("migrations/2026-12-14-agent-prompts.sql"),
    ),
    sql(
        "2026-12-14-agent-labels",
        include_str!("migrations/2026-12-14-agent-labels.sql"),
    ),
    sql(
        "2026-12-14-attention-closed-order",
        include_str!("migrations/2026-12-14-attention-closed-order.sql"),
    ),
    sql(
        "2026-12-21-agent-state-changed",
        include_str!("migrations/2026-12-21-agent-state-changed.sql"),
    ),
    sql(
        "2026-12-21-observed-by-agent",
        include_str!("migrations/2026-12-21-observed-by-agent.sql"),
    ),
    sql(
        "2026-12-22-agent-notes",
        include_str!("migrations/2026-12-22-agent-notes.sql"),
    ),
    sql(
        "2026-12-22-agent-role-labels",
        include_str!("migrations/2026-12-22-agent-role-labels.sql"),
    ),
    sql(
        "2026-12-22-terminal-size",
        include_str!("migrations/2026-12-22-terminal-size.sql"),
    ),
    sql(
        "2026-12-23-agent-costs",
        include_str!("migrations/2026-12-23-agent-costs.sql"),
    ),
    sql(
        "2026-12-23-agent-role-dropped",
        include_str!("migrations/2026-12-23-agent-role-dropped.sql"),
    ),
    sql(
        "2026-12-24-program-confirmations",
        include_str!("migrations/2026-12-24-program-confirmations.sql"),
    ),
    sql(
        "2026-12-24-agent-launchers",
        include_str!("migrations/2026-12-24-agent-launchers.sql"),
    ),
    sql(
        "2026-12-24-approver-switch",
        include_str!("migrations/2026-12-24-approver-switch.sql"),
    ),
    sql(
        "2026-12-25-approver-of-bazhens-own",
        include_str!("migrations/2026-12-25-approver-of-bazhens-own.sql"),
    ),
    sql(
        "2026-12-25-answers-list-dropped",
        include_str!("migrations/2026-12-25-answers-list-dropped.sql"),
    ),
    sql(
        "2026-12-25-device-origin",
        include_str!("migrations/2026-12-25-device-origin.sql"),
    ),
    sql(
        "2026-12-26-agent-pins",
        include_str!("migrations/2026-12-26-agent-pins.sql"),
    ),
    sql(
        "2026-12-26-agent-prompts-told",
        include_str!("migrations/2026-12-26-agent-prompts-told.sql"),
    ),
    sql(
        "2026-12-26-agent-prompts-parts",
        include_str!("migrations/2026-12-26-agent-prompts-parts.sql"),
    ),
    sql(
        "2026-12-26-theme",
        include_str!("migrations/2026-12-26-theme.sql"),
    ),
    sql(
        "2026-12-27-agent-effort",
        include_str!("migrations/2026-12-27-agent-effort.sql"),
    ),
    sql(
        "2026-12-27-mailbox-answers",
        include_str!("migrations/2026-12-27-mailbox-answers.sql"),
    ),
    sql(
        "2026-12-27-device-keys",
        include_str!("migrations/2026-12-27-device-keys.sql"),
    ),
    sql(
        "2026-12-27-theme-colours",
        include_str!("migrations/2026-12-27-theme-colours.sql"),
    ),
    sql(
        "2026-12-28-device-apps",
        include_str!("migrations/2026-12-28-device-apps.sql"),
    ),
    sql(
        "2026-12-28-mail-away",
        include_str!("migrations/2026-12-28-mail-away.sql"),
    ),
    sql(
        "2026-12-28-device-here-dropped",
        include_str!("migrations/2026-12-28-device-here-dropped.sql"),
    ),
    sql(
        "2026-12-28-agent-remote",
        include_str!("migrations/2026-12-28-agent-remote.sql"),
    ),
    sql(
        "2026-12-28-computers-forgotten",
        include_str!("migrations/2026-12-28-computers-forgotten.sql"),
    ),
    sql(
        "2026-12-28-away-sent-by-agent",
        include_str!("migrations/2026-12-28-away-sent-by-agent.sql"),
    ),
    sql(
        "2026-12-28-computer-links-before",
        include_str!("migrations/2026-12-28-computer-links-before.sql"),
    ),
    sql(
        "2026-12-28-computer-links-by-id",
        include_str!("migrations/2026-12-28-computer-links-by-id.sql"),
    ),
    sql(
        "2026-12-28-plugin-confirmations",
        include_str!("migrations/2026-12-28-plugin-confirmations.sql"),
    ),
    sql(
        "2026-12-29-computer-name",
        include_str!("migrations/2026-12-29-computer-name.sql"),
    ),
    sql(
        "2026-12-29-updates",
        include_str!("migrations/2026-12-29-updates.sql"),
    ),
    sql(
        "2026-12-29-programs-dropped",
        include_str!("migrations/2026-12-29-programs-dropped.sql"),
    ),
    sql(
        "2027-01-01-agent-preset-label",
        include_str!("migrations/2027-01-01-agent-preset-label.sql"),
    ),
];

/// The migrations the runner that numbered them knew, in its order: a database it left at version
/// n has run the first n.
pub const NUMBERED_MIGRATIONS: &[&str] = &[
    "2026-11-01-host-events-terminals",
    "2026-11-11-agent-sessions",
    "2026-11-11-attachments-and-leases",
    "2026-11-12-mailbox-and-attention",
    "2026-11-12-mailbox-first-offered",
    "2026-11-12-event-log-epoch",
    "2026-11-12-terminal-exit",
    "2026-11-12-harness-versions",
    "2026-11-12-activity-latest",
    "2026-11-12-mailbox-failures",
    "2026-11-12-terminal-theme",
    "2026-11-12-agent-usage",
    "2026-11-12-shell-terminals",
    "2026-11-12-attention-kinds",
    "2026-11-13-shell-names",
    "2026-11-13-tasks-and-assignments",
    "2026-11-13-devices",
    "2026-11-13-shell-foreground",
    "2026-11-13-task-delegated-from",
    "2026-11-13-agent-transcript",
    "2026-11-13-agent-launched-by",
    "2026-11-15-notices",
    "2026-11-15-shell-last-command",
    "2026-11-15-agent-names",
    "2026-11-15-observed-messages",
    "2026-11-15-task-notes",
    "2026-11-15-terminal-runtime-kind",
    "2026-11-15-terminal-restart-protocol",
    "2026-11-16-agent-tokens",
    "2026-11-16-agent-roles",
];

/// `nameBase` as `2026-11-15-agent-names` ran it, frozen so a later change to the live one can't
/// name a database upgraded after it differently from one upgraded before: each run of anything
/// but `[A-Za-z0-9_-]` becomes `-`, then `-` and `_` are trimmed from the ends, before and after
/// cutting it to 32.
fn base_at_24(project: &str) -> String {
    let mut cleaned = String::with_capacity(project.len());
    let mut in_run = false;
    for c in project.chars() {
        let kept = c.is_ascii_alphanumeric() || c == '_' || c == '-';
        if kept {
            cleaned.push(c);
        } else if !in_run {
            cleaned.push('-');
        }
        in_run = !kept;
    }
    let trim = |s: &str| s.trim_matches(['-', '_']).to_owned();
    let trimmed = trim(&cleaned);
    // Only ASCII is left, so 32 bytes are the 32 UTF-16 units JavaScript's slice takes.
    let base = trim(trimmed.get(..32).unwrap_or(&trimmed));
    if base.is_empty() {
        "agent".to_owned()
    } else {
        base
    }
}

/// Gives each agent, ended ones too, its project's default name, numbered in launch order, and
/// records the last number each base took.
fn name_every_agent(db: &Connection) -> rusqlite::Result<()> {
    let agents: Vec<(String, String)> = db
        .prepare("SELECT id, project FROM agent_sessions ORDER BY created_event_id")?
        .query_map((), |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    // By the base's lower case, as the counters' NOCASE key folds it: the first spelling, which the
    // counter keeps, and the last number taken. Each agent is named by its own spelling.
    let mut last: BTreeMap<String, (String, i64)> = BTreeMap::new();
    let mut rename = db.prepare("UPDATE agent_sessions SET name = ? WHERE id = ?")?;
    for (id, project) in agents {
        let base = base_at_24(&project);
        let (_, n) = last
            .entry(base.to_ascii_lowercase())
            .or_insert_with(|| (base.clone(), 0));
        *n += 1;
        rename.execute((format!("{base}-{n}"), id))?;
    }
    let mut count = db.prepare("INSERT INTO agent_name_counters (base, last) VALUES (?, ?)")?;
    for (base, n) in last.values() {
        count.execute((base, n))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
