-- What the human turned messages on for, by the computer's own id, which the press names: another
-- Bazhen that answers there is never taken for it. The links from before named an entry of
-- config.toml, and none is kept. A computer one of them led to is forgotten, so that it isn't read
-- as one that connects by itself; what waits for it goes once it is turned on again.
UPDATE computers SET forgotten_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
  WHERE id IN (SELECT computer_id FROM computer_links UNION SELECT before_id FROM computer_links);
DROP TABLE computer_links;
CREATE TABLE computer_links (
  -- That computer may not have greeted yet, so this names no row of `computers`.
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL UNIQUE COLLATE NOCASE,
  destination TEXT NOT NULL,
  connected_at TEXT NOT NULL
) STRICT;
