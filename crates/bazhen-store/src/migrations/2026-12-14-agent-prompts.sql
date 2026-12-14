-- The prompt an agent was launched with when the core didn't compose it, so a restart files it
-- again as it was. Gone with its agent.
CREATE TABLE agent_prompts (
  agent_id TEXT PRIMARY KEY REFERENCES agent_sessions (id) ON DELETE CASCADE,
  text TEXT NOT NULL
) STRICT;
