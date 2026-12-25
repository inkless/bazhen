-- Each time the automatic approver was switched on or off, never changed after: the newest row
-- holds, and with none it is off.
CREATE TABLE approver_switch (
  id INTEGER PRIMARY KEY,
  is_on INTEGER NOT NULL,
  at TEXT NOT NULL
) STRICT;
