-- What agents ask, and who answers. A question an agent is asked first waits here, with no item in
-- the human's inbox, until that agent answers or its time runs out.
CREATE TABLE questions (
  -- As its asker and whoever is asked name it: the item's id, where the human was asked at once.
  id TEXT PRIMARY KEY,
  agent_id TEXT NOT NULL,
  task_id TEXT,
  -- The word its asker gave it, as `plan`.
  name TEXT,
  text TEXT NOT NULL,
  asked_at TEXT NOT NULL,
  -- The agent asked first; NULL when the human was asked at once.
  lead_id TEXT,
  -- What is left of that agent's time, in milliseconds.
  left_ms INTEGER,
  -- The item in the human's inbox, once it is there.
  attention_id TEXT,
  -- What that agent answered.
  answer TEXT,
  -- When that agent answered, or the asker was gone.
  ended_at TEXT
) STRICT;
-- Those an agent has and the human doesn't, which the daemon looks through every minute.
CREATE INDEX questions_waiting ON questions (id) WHERE attention_id IS NULL AND ended_at IS NULL;
