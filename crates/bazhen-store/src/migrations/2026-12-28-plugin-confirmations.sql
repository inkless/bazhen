-- Each time a paired device confirmed a plugin or stopped one, never changed after: the newest row of
-- a name is the one in force. A stop's columns are those of what it stopped, and it has no files.
-- `leads_to` is where the folder leads where it isn't the folder itself, and `pages` a JSON list. The
-- event is the notice's. The device's name and when it was paired are as they were then.
CREATE TABLE plugin_confirmations (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL,
  fingerprint TEXT NOT NULL,
  folder TEXT NOT NULL,
  leads_to TEXT,
  pages TEXT NOT NULL,
  stopped INTEGER NOT NULL,
  at TEXT NOT NULL,
  device_id TEXT NOT NULL REFERENCES devices (id),
  device_name TEXT NOT NULL,
  device_paired_at TEXT NOT NULL,
  created_event_id INTEGER NOT NULL REFERENCES events (id)
) STRICT;
CREATE INDEX plugin_confirmations_name ON plugin_confirmations (name, id);
-- Every file of what was confirmed, whole, by its path in the plugin's folder.
CREATE TABLE plugin_files (
  confirmation_id INTEGER NOT NULL REFERENCES plugin_confirmations (id),
  path TEXT NOT NULL,
  text TEXT NOT NULL,
  is_program INTEGER NOT NULL,
  PRIMARY KEY (confirmation_id, path)
) STRICT, WITHOUT ROWID;
