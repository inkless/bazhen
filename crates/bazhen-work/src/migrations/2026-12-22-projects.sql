-- The projects the human made: each a name agents are launched under, and the folder they start in.
-- name_key is the name in lower case, so two names never differ by case alone.
CREATE TABLE projects (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  name_key TEXT NOT NULL UNIQUE,
  folder TEXT NOT NULL,
  created_at TEXT NOT NULL
) STRICT;
