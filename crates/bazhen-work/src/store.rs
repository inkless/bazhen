//! The work layer's rows, tasks, their assignments and their notes, and the events that change
//! them: each read and written through the gate, in the transaction of the handle a caller or the
//! system acts through.

#[cfg(test)]
mod agents_fixture;
pub(crate) mod asked_pages;
pub(crate) mod notes_folders;
pub(crate) mod opened;
pub(crate) mod pins;
pub(crate) mod projects;
pub(crate) mod short_ids;
pub(crate) mod task_events;
pub(crate) mod task_reads;
pub(crate) mod task_verbs;
pub(crate) mod tasks;
