-- The files of the notebook the human pinned, each by its path there as it was then.
CREATE TABLE notebook_pinned (
  -- The order they were pinned in.
  nth INTEGER PRIMARY KEY,
  path TEXT NOT NULL UNIQUE
) STRICT;
