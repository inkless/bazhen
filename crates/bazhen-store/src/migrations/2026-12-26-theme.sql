-- The one theme: what the human chose for every page and terminal, and what terminals look like,
-- which under 'system' is the look of the page last used.
CREATE TABLE theme (
  id INTEGER PRIMARY KEY CHECK (id = 1),
  chosen TEXT NOT NULL,
  look TEXT NOT NULL
) STRICT;
INSERT INTO theme (id, chosen, look) VALUES (1, 'system', 'dark');
