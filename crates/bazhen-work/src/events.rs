//! The event types the work layer appends: its tasks and who works on them, and its projects. Each
//! of a task or an assignment was the core's until the work layer took it, under the same name,
//! entity and streamed keys, so the events a store already holds read and stream as they did. The
//! protocol lists them, as a client is sent them.

pub(crate) use bazhen_protocol::events::WORK_EVENT_KINDS as EVENTS;
