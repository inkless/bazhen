-- Where an agent works whose session is on an opencode server elsewhere, as the JSON its launch
-- recorded; null for one that works on this computer, as all from before do.
ALTER TABLE agent_sessions ADD COLUMN remote TEXT;
