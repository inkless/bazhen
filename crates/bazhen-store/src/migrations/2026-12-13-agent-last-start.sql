    -- The event of an agent's latest start: its launch, or the answer to its last respawn or
    -- relaunch that took. A reference keeps that event from retirement, so a run's start time
    -- outlives the event log's window. Backfilled from the events still kept: where retention
    -- retired the newest start, an older one stands in.
    ALTER TABLE agent_sessions ADD COLUMN last_started_event_id INTEGER REFERENCES events (id);
    UPDATE agent_sessions SET last_started_event_id = (
      SELECT max(id) FROM events
      WHERE entity_type = 'agent' AND entity_id = agent_sessions.id
        AND type IN ('agent.launched', 'agent.respawned', 'agent.relaunched')
    );
