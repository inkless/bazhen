-- Whether the agent was given Bazhen's words at its launch. One launched with none has an empty
-- prompt kept, the only empty one, and its worktree's words may since have been added to one.
ALTER TABLE agent_prompts ADD COLUMN told INTEGER NOT NULL DEFAULT 1;
UPDATE agent_prompts SET told = 0 WHERE text = '';
