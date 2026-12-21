    -- The work layer takes over the core's task tables. Each is rebuilt keyed only to the
    -- layer's own rows, so an agent's session and the events the rows came from can go as the
    -- core's retention has them go, and keeps what it shows of those events: who made a task,
    -- and when a note was written. A new table's keys name the others' new tables, and naming
    -- each back renames its keys with it.
    CREATE TABLE tasks_new (
      id TEXT PRIMARY KEY,
      title TEXT NOT NULL,
      brief TEXT NOT NULL,
      state TEXT NOT NULL,
      -- NULL when the human created it.
      owner_agent_id TEXT,
      parent_task_id TEXT REFERENCES tasks_new (id),
      note TEXT,
      created_event_id INTEGER NOT NULL,
      updated_event_id INTEGER NOT NULL,
      -- The assignment an agent delegated the task under; NULL for the human's tasks, and for one
      -- an agent delegated as the parent's owner.
      delegated_from TEXT REFERENCES assignments_new (id),
      -- Who made it, as its task.created event's actor has it: an agent's id, or "human".
      created_by TEXT NOT NULL
    ) STRICT;
    CREATE TABLE assignments_new (
      id TEXT PRIMARY KEY,
      task_id TEXT NOT NULL REFERENCES tasks_new (id),
      agent_session_id TEXT NOT NULL,
      role TEXT NOT NULL,
      parent_assignment_id TEXT REFERENCES assignments_new (id),
      state TEXT NOT NULL,
      end_reason TEXT,
      created_event_id INTEGER NOT NULL,
      updated_event_id INTEGER NOT NULL
    ) STRICT;
    CREATE TABLE task_notes_new (
      event_id INTEGER PRIMARY KEY,
      task_id TEXT NOT NULL REFERENCES tasks_new (id),
      -- NULL when the human wrote it, with its role.
      agent_session_id TEXT,
      author_role TEXT,
      text TEXT NOT NULL,
      handoff INTEGER NOT NULL,
      -- When it was written, as its task.noted event's ts has it.
      at TEXT NOT NULL
    ) STRICT;

    -- A task and the assignment it was delegated under are keyed to each other: the tasks come
    -- first, then the assignments, then what each task was delegated under. The core's keys keep
    -- each task's and note's event; in a store edited without them, a task or a note whose event
    -- has gone is read all the same, its maker or its time NULL, which the column refuses, and
    -- the whole migration with it, rather than leave the row behind.
    INSERT INTO tasks_new (id, title, brief, state, owner_agent_id, parent_task_id, note,
      created_event_id, updated_event_id, created_by)
    SELECT t.id, t.title, t.brief, t.state, t.owner_agent_id, t.parent_task_id, t.note,
      t.created_event_id, t.updated_event_id, e.actor
    FROM tasks t LEFT JOIN events e ON e.id = t.created_event_id;
    INSERT INTO assignments_new SELECT id, task_id, agent_session_id, role, parent_assignment_id,
      state, end_reason, created_event_id, updated_event_id FROM assignments;
    UPDATE tasks_new SET delegated_from =
      (SELECT delegated_from FROM tasks WHERE tasks.id = tasks_new.id);
    INSERT INTO task_notes_new (event_id, task_id, agent_session_id, author_role, text, handoff,
      at)
    SELECT n.event_id, n.task_id, n.agent_session_id, n.author_role, n.text, n.handoff, e.ts
    FROM task_notes n LEFT JOIN events e ON e.id = n.event_id;

    -- So the old tasks let go of theirs, and the old tables go one at a time with no key left
    -- dangling.
    UPDATE tasks SET delegated_from = NULL;
    DROP TABLE task_notes;
    DROP TABLE assignments;
    DROP TABLE tasks;
    ALTER TABLE tasks_new RENAME TO tasks;
    ALTER TABLE assignments_new RENAME TO assignments;
    ALTER TABLE task_notes_new RENAME TO task_notes;

    CREATE INDEX tasks_parent ON tasks (parent_task_id);
    CREATE INDEX assignments_task ON assignments (task_id, state);
    CREATE INDEX assignments_agent ON assignments (agent_session_id, state);
    CREATE INDEX assignments_parent ON assignments (parent_assignment_id);
    CREATE INDEX task_notes_task ON task_notes (task_id, handoff, event_id);
    CREATE INDEX task_notes_agent ON task_notes (agent_session_id, event_id);
