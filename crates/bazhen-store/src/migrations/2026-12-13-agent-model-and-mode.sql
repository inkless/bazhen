-- The model and permission mode a launch named, which every start of the agent gives its harness;
-- null where it named none, and for agents from before, which left both to the harness's own.
ALTER TABLE agent_sessions ADD COLUMN model TEXT;
ALTER TABLE agent_sessions ADD COLUMN permission_mode TEXT;
