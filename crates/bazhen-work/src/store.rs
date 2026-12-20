//! The work layer's rows, tasks, their assignments and their notes, and the events that change
//! them: each read and written through the gate, in the transaction of the handle a caller or the
//! system acts through.

pub(crate) mod task_events;
pub(crate) mod task_reads;
pub(crate) mod task_verbs;
pub(crate) mod tasks;
