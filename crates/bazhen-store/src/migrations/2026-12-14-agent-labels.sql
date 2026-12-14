-- What a layer labelled an agent it launched with, each label's value by its key. Gone with its
-- agent. Each word is checked as the protocol's LabelWord is, so no row breaks the snapshot. Its
-- bytes are counted and searched for a NUL, since length and GLOB read TEXT only up to one.
CREATE TABLE agent_labels (
  agent_id TEXT NOT NULL REFERENCES agent_sessions (id) ON DELETE CASCADE,
  key TEXT NOT NULL CHECK (
    length(CAST(key AS BLOB)) BETWEEN 1 AND 64
    AND instr(CAST(key AS BLOB), x'00') = 0
    AND key NOT GLOB '*[^A-Za-z0-9._-]*'
  ),
  value TEXT NOT NULL CHECK (
    length(CAST(value AS BLOB)) BETWEEN 1 AND 64
    AND instr(CAST(value AS BLOB), x'00') = 0
    AND value NOT GLOB '*[^A-Za-z0-9._-]*'
  ),
  PRIMARY KEY (agent_id, key)
) STRICT;
