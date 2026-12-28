-- The folder each agent keeps notes of its own in, where one was set on it: its path in the notebook.
-- An agent with none here has the one its preset names, if that names one.
CREATE TABLE agent_notes_folders (
  agent_id TEXT PRIMARY KEY,
  path TEXT NOT NULL
) STRICT;
