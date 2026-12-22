-- When each task was done or cancelled, as its task.finished event's ts has it. NULL for an open
-- task, and for one finished before the layer kept this.
ALTER TABLE tasks ADD COLUMN finished_at TEXT;
-- The open tasks, oldest first, and those finished lately, newest first: read at every event, so
-- neither may cost a scan of every task there ever was.
CREATE INDEX tasks_open ON tasks (created_event_id, id) WHERE state = 'open';
CREATE INDEX tasks_finished ON tasks (finished_at, updated_event_id) WHERE finished_at IS NOT NULL;
