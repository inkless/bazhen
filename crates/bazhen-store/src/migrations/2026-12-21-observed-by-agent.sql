-- The messages one agent sent and was sent, newest first, which an agent's page reads on every
-- build: without these each build reads every message there has been.
CREATE INDEX observed_messages_from ON observed_messages (from_agent_id, created_event_id);
CREATE INDEX observed_messages_to ON observed_messages (to_agent_id, created_event_id);
