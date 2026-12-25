-- The project a task is part of, by the name its agents carry; NULL for one in none. A task takes
-- it from the agent that made it, else from its parent, else from the first agent given it that is
-- in one, and the tasks there are take theirs so here.
ALTER TABLE tasks ADD COLUMN project TEXT;
-- Whether the task is put off until someone takes it up again.
ALTER TABLE tasks ADD COLUMN put_off INTEGER NOT NULL DEFAULT 0;
-- What each task waits for, in the order it was said. It holds nothing back: a task may be given
-- out while it waits.
CREATE TABLE task_waits (
  task_id TEXT NOT NULL REFERENCES tasks (id),
  place INTEGER NOT NULL,
  waits_on TEXT NOT NULL REFERENCES tasks (id),
  PRIMARY KEY (task_id, place)
) STRICT;

-- From each task that is no subtask down, so a parent's is known before its subtasks'.
WITH RECURSIVE work_down (id, project) AS (
  SELECT NULL, NULL
  UNION ALL
  SELECT t.id, coalesce(
    (SELECT nullif(m.project, '') FROM agent_sessions m WHERE m.id = t.created_by),
    work_down.project,
    (SELECT s.project FROM assignments a JOIN agent_sessions s ON s.id = a.agent_session_id
      WHERE a.task_id = t.id AND s.project <> '' ORDER BY a.created_event_id LIMIT 1))
  FROM work_down JOIN tasks t ON t.parent_task_id IS work_down.id
)
UPDATE tasks SET project = work_down.project FROM work_down WHERE work_down.id = tasks.id;
