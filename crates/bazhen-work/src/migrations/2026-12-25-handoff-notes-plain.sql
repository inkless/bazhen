-- A handoff is a file in its task's folder: a note marked as one stays, as a note like any other.
DROP INDEX task_notes_task;
ALTER TABLE task_notes DROP COLUMN handoff;
CREATE INDEX task_notes_task ON task_notes (task_id, event_id);
