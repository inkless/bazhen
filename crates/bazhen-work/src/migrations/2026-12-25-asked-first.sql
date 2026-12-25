-- Who is asked first of the questions agents in a project ask under a name, as the human chose.
-- What isn't here goes by the lists of answers.toml.
CREATE TABLE asked_first (
  -- As agent_sessions names it.
  project TEXT NOT NULL,
  -- The word the asker gave the question.
  name TEXT NOT NULL,
  first TEXT NOT NULL CHECK (first IN ('human', 'agent')),
  PRIMARY KEY (project, name)
) STRICT, WITHOUT ROWID;
