//! The names of the schema the work layer takes over, owns, and uses only while a migration or a
//! read runs.

/// The core's tables the layer takes over, and their indexes, which its first migration rebuilds.
pub(crate) const ADOPTS: &[&str] = &[
    "tasks",
    "assignments",
    "task_notes",
    "tasks_parent",
    "assignments_task",
    "assignments_agent",
    "assignments_parent",
    "task_notes_task",
    "task_notes_agent",
];

/// What the layer's SQL may touch: what it adopts, the tables its first migration rebuilds them
/// in, the tables it makes, and the names its recursive reads give their CTEs, since SQLite names
/// a CTE as what the reads inside it go through. Those last are [`SCRATCH`].
pub(crate) const OWNS: &[&str] = &[
    "tasks",
    "assignments",
    "task_notes",
    "tasks_parent",
    "assignments_task",
    "assignments_agent",
    "assignments_parent",
    "task_notes_task",
    "task_notes_agent",
    "tasks_new",
    "assignments_new",
    "task_notes_new",
    "escalations",
    "agent_notes_to_file",
    "projects",
    "project_names_to_make",
    "questions",
    "questions_waiting",
    "question_turns",
    "asked_first",
    "task_waits",
    "task_links",
    "notebook_opened",
    "notebook_pinned",
    "agent_notes_folders",
    "asked_pages",
    "tasks_open",
    "tasks_finished",
    "task_prefixes",
    "task_prefixes_current",
    "tasks_short",
    "work_under",
    "work_down",
];

/// What of [`OWNS`] no schema holds: the tables the first migration rebuilds the adopted ones in,
/// then names back, what one migration made and a later one dropped, and the names the recursive
/// reads give their CTEs.
pub(crate) const SCRATCH: &[&str] = &[
    "tasks_new",
    "assignments_new",
    "task_notes_new",
    "assignments_parent",
    "asked_first",
    "work_under",
    "work_down",
];
