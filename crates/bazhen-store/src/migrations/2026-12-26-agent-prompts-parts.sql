-- Where each part of the kept prompt begins, in bytes, under a word of what gave it: a JSON list of
-- {of, at}. NULL for a prompt kept before its parts were, or given whole.
ALTER TABLE agent_prompts ADD COLUMN parts TEXT;
