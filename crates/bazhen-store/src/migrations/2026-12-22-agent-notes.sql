-- What each agent last wrote of its work, which a layer files with the core beside its own record
-- of it; an agent's headline is its latest. A note is keyed by the event the layer appended with
-- it, and keeps that event's time, so it outlasts the event; `about` is the id of what it is
-- about, as the layer names it. Gone with its agent. The notes agents wrote before are the
-- layer's to file, from its own tables.
CREATE TABLE agent_notes (
  event_id INTEGER PRIMARY KEY,
  agent_session_id TEXT NOT NULL REFERENCES agent_sessions (id) ON DELETE CASCADE,
  about TEXT NOT NULL,
  text TEXT NOT NULL,
  at TEXT NOT NULL
) STRICT;
CREATE INDEX agent_notes_agent ON agent_notes (agent_session_id, event_id);
