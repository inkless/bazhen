-- The daily look for a newer Bazhen: whether the human wants it, when the last one began, why it
-- failed if it did, what the last that didn't heard, as its latest.json says it, and the version whose
-- line in the page they closed.
CREATE TABLE updates (
  id INTEGER PRIMARY KEY CHECK (id = 1),
  look INTEGER NOT NULL DEFAULT 1,
  looked_at TEXT,
  failed TEXT,
  heard TEXT,
  closed TEXT
) STRICT;
INSERT INTO updates (id) VALUES (1);
