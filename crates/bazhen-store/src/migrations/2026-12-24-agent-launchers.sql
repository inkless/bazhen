-- The launcher in config.toml that every start of the agent goes through, by name; none for the
-- harness's own command, as for every agent from before.
ALTER TABLE agent_sessions ADD COLUMN launcher TEXT;
-- That launcher as a person last started the agent through it, by the digest of its name, harness
-- and command; none while only an agent has.
ALTER TABLE agent_sessions ADD COLUMN launcher_digest TEXT;
