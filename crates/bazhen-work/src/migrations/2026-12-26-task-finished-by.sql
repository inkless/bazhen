-- What gave a task or an assignment out decides nothing any more, only who made the task, which
-- created_by keeps. The columns that said it (tasks.owner_agent_id, tasks.delegated_from and
-- assignments.parent_assignment_id) keep what older rows have, and nothing reads or writes them.
DROP INDEX assignments_parent;
-- Who finished each task: an agent's id, or "human". NULL for an open task, and for one whose
-- task.finished event has gone.
ALTER TABLE tasks ADD COLUMN finished_by TEXT;
UPDATE tasks SET finished_by =
  (SELECT CASE WHEN e.actor = 'user' THEN 'human' ELSE e.actor END FROM events e
    WHERE e.entity_type = 'task' AND e.entity_id = tasks.id AND e.type = 'task.finished'
    ORDER BY e.id DESC LIMIT 1)
  WHERE state <> 'open';
