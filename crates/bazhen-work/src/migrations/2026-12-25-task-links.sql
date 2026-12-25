-- The links on each task, and what was last said about each: what it is called, and its labels, a
-- JSON list. Bazhen shows them and gives none a meaning.
CREATE TABLE task_links (
  id TEXT PRIMARY KEY,
  task_id TEXT NOT NULL REFERENCES tasks (id),
  address TEXT NOT NULL,
  name TEXT,
  labels TEXT NOT NULL,
  created_event_id INTEGER NOT NULL,
  updated_event_id INTEGER NOT NULL,
  -- When the human's links script last answered for it, in milliseconds since 1970; NULL for one it
  -- never answered for, or that somebody said something about since.
  read_ms INTEGER,
  -- That time, once the script has gone too long without answering for it; NULL until then.
  not_read_since TEXT,
  UNIQUE (task_id, address)
) STRICT;
