-- The prefixes tasks' short ids start with, as LK in LK-214, in capitals. A prefix is one project's
-- for good, by its name in lower case, whether or not the project is still there; T, with no
-- project, is for a task in none.
CREATE TABLE task_prefixes (
  prefix TEXT PRIMARY KEY,
  project_key TEXT,
  -- The number last given under it.
  last INTEGER NOT NULL,
  -- Whether the project's new tasks take it.
  current INTEGER NOT NULL
) STRICT;
CREATE UNIQUE INDEX task_prefixes_current ON task_prefixes (project_key) WHERE current = 1;
INSERT INTO task_prefixes (prefix, project_key, last, current) VALUES ('T', NULL, 0, 1);

-- A task's short id, kept as it was first given. The daemon gives each task there is one as it
-- starts, the oldest first.
ALTER TABLE tasks ADD COLUMN short_prefix TEXT;
ALTER TABLE tasks ADD COLUMN short_number INTEGER;
CREATE UNIQUE INDEX tasks_short ON tasks (short_prefix, short_number);
