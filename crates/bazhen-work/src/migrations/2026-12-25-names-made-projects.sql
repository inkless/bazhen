-- The names live agents run under, each with where they run, the agent started first before the
-- others. The next start makes a project of each and empties this.
CREATE TABLE project_names_to_make (
  started INTEGER NOT NULL,
  name TEXT NOT NULL,
  folder TEXT NOT NULL
) STRICT;
INSERT INTO project_names_to_make (started, name, folder)
SELECT min(created_event_id), project, cwd FROM agent_sessions
WHERE project <> '' AND state NOT IN ('closed', 'failed')
GROUP BY project, cwd;
