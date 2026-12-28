-- The pages of the notebook the human opened last, on any device: each once, by its path there.
CREATE TABLE notebook_opened (
  -- The order they were opened in, whatever the clock said.
  nth INTEGER PRIMARY KEY,
  path TEXT NOT NULL UNIQUE,
  opened_at TEXT NOT NULL
) STRICT;
