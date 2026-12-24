-- Each time a paired device confirmed a program or stopped one, never changed after: the newest
-- row of a name is the one in force. `text` is the whole of what was confirmed, and NULL for a
-- stop, whose other columns are those of what it stopped. The device's name and when it was paired
-- are as they were then.
CREATE TABLE program_confirmations (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL,
  file TEXT NOT NULL,
  time_limit_seconds INTEGER NOT NULL,
  sha256 TEXT NOT NULL,
  text TEXT,
  at TEXT NOT NULL,
  device_id TEXT NOT NULL REFERENCES devices (id),
  device_name TEXT NOT NULL,
  device_paired_at TEXT NOT NULL
) STRICT;
CREATE INDEX program_confirmations_name ON program_confirmations (name, id);
