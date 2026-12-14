-- What a layer labelled an agent it launched with, each label's value by its key. Gone with its
-- agent.
CREATE TABLE agent_labels (
  agent_id TEXT NOT NULL REFERENCES agent_sessions (id) ON DELETE CASCADE,
  key TEXT NOT NULL,
  value TEXT NOT NULL,
  PRIMARY KEY (agent_id, key)
) STRICT;
