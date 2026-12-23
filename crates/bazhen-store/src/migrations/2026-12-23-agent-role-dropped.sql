-- The role an agent was launched in is its `role` label alone, which 2026-12-22-agent-role-labels
-- gave each agent that had one here.
ALTER TABLE agent_sessions DROP COLUMN role;
