    -- The notes agents wrote on tasks before the layer filed each one with the core, as the
    -- agent's headline: each at the time the layer kept, its event gone or not. The layer files
    -- them as the daemon starts, and empties this.
    CREATE TABLE agent_notes_to_file (
      event_id INTEGER PRIMARY KEY,
      agent_session_id TEXT NOT NULL,
      task_id TEXT NOT NULL,
      text TEXT NOT NULL,
      at TEXT NOT NULL
    ) STRICT;
    INSERT INTO agent_notes_to_file (event_id, agent_session_id, task_id, text, at)
    SELECT event_id, agent_session_id, task_id, text, at FROM task_notes
    WHERE agent_session_id IS NOT NULL;
