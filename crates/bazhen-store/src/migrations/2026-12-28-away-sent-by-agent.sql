-- An agent's page of messages reads those it sent to other computers, newest first.
CREATE INDEX away_sent_from ON away_sent (from_agent_id, created_event_id);
