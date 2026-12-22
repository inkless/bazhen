-- The role each agent was launched in, as the label a launch in a role gives it: agents launched
-- by a delegation had none. A label an agent has stays, and a role no label can hold is left out.
-- The key is the work layer's: ROLE_LABEL in crates/bazhen-work/src/roles.rs.
INSERT OR IGNORE INTO agent_labels (agent_id, key, value)
SELECT id, 'role', role FROM agent_sessions WHERE role IS NOT NULL;
