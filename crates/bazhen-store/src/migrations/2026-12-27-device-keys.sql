-- A device proves itself with a key of its own, of which this keeps the public half; the cookie's
-- token goes, so every browser paired by one is revoked here and pairs again. Their rows stay, as
-- program confirmations and notices point to them, and so does the desktop app's, which needs no
-- key: it asks on the socket.
--
-- The table is made anew under its own name, as `token_hash` could be neither null nor dropped:
-- one renamed into its place would leave those rows pointing to a table that is gone.
PRAGMA defer_foreign_keys = ON;
-- What a device was let through by is read of its pairing no more, but of `here`.
ALTER TABLE devices DROP COLUMN forwarded;
CREATE TABLE devices_before AS SELECT * FROM devices;
DROP TABLE devices;
CREATE TABLE devices (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  -- 'browser', or 'desktop' for the desktop app on this computer.
  kind TEXT NOT NULL,
  -- A P-256 point, uncompressed. NULL for the desktop app, and for a browser from before keys.
  public_key BLOB UNIQUE,
  -- Paired by a caller seen on this computer, where other programs can read a browser's files: it
  -- counts only from there.
  here INTEGER NOT NULL,
  paired_at TEXT NOT NULL,
  last_seen_at TEXT NOT NULL,
  revoked_at TEXT,
  -- The allowed origin it paired from; NULL where that wasn't kept.
  origin TEXT
) STRICT;
INSERT INTO devices (id, name, kind, here, paired_at, last_seen_at, revoked_at, origin)
  SELECT id, name, 'browser', 0, paired_at, last_seen_at,
    coalesce(revoked_at, strftime('%Y-%m-%dT%H:%M:%fZ', 'now')), origin
  FROM devices_before WHERE id != 'dev_00000000000070008000000000000000';
INSERT INTO devices (id, name, kind, here, paired_at, last_seen_at)
  SELECT id, name, 'desktop', 1, paired_at, last_seen_at
  FROM devices_before WHERE id = 'dev_00000000000070008000000000000000';
DROP TABLE devices_before;
