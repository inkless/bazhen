-- Whether the agent stands before those of its project that aren't pinned.
ALTER TABLE agent_sessions ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0;
