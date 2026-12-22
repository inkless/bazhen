    -- The event that last changed what a list of agents draws an agent's lamp from: its state,
    -- or the value of what its harness says it is doing. A reference keeps that event from
    -- retirement. Backfilled from the events still kept: the latest of the agent's own that could
    -- have moved either, and its creation where retention kept none. That approximates what the
    -- writes date from now on, which skip an event that moved neither.
    ALTER TABLE agent_sessions ADD COLUMN state_changed_event_id INTEGER REFERENCES events (id);
    UPDATE agent_sessions SET state_changed_event_id = coalesce(
      (SELECT max(id) FROM events
       WHERE entity_type = 'agent' AND entity_id = agent_sessions.id
         AND type NOT IN ('agent.renamed', 'agent.external_ref_updated',
                          'agent.transcript_recorded', 'agent.signalled', 'agent.usage',
                          'agent.compacted')),
      created_event_id
    );
    -- An agent's latest item opened or closed, which a list of agents reads for each agent.
    CREATE INDEX attention_items_agent_updated ON attention_items (agent_session_id, updated_event_id);
