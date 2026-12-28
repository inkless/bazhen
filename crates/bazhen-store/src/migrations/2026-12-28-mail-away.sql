-- Mail between the agents of two computers. Each side keeps what it sent until the other has it,
-- and what it took by the sender's id for it, so a line cut anywhere loses nothing and doubles
-- nothing.
--
-- An agent of another computer that wrote a message: that computer, what it went by here then, and
-- the agent's id and name there. All NULL for every other sender. Not `from_agent_id`, which names
-- an agent of this computer.
ALTER TABLE mailbox ADD COLUMN away_computer TEXT;
ALTER TABLE mailbox ADD COLUMN away_on TEXT;
ALTER TABLE mailbox ADD COLUMN away_agent TEXT;
ALTER TABLE mailbox ADD COLUMN away_name TEXT;
CREATE INDEX mailbox_away_moved ON mailbox (away_computer, updated_event_id)
  WHERE away_computer IS NOT NULL;
CREATE INDEX mailbox_away ON mailbox (agent_session_id, away_computer, created_event_id)
  WHERE away_computer IS NOT NULL;

-- Each other Bazhen that ever greeted this one, by its host id, with what it said last.
CREATE TABLE computers (
  id TEXT PRIMARY KEY,
  -- What the person calls it there; NULL where they didn't say.
  name TEXT,
  host TEXT NOT NULL,
  greeted_at TEXT NOT NULL
) STRICT;

-- What the human connected from here. One that never got through names no computer.
CREATE TABLE computer_links (
  name TEXT PRIMARY KEY COLLATE NOCASE,
  destination TEXT NOT NULL,
  connected_at TEXT NOT NULL,
  computer_id TEXT REFERENCES computers (id),
  -- Another that answered there since and was refused, until the human connects it again.
  instead_id TEXT,
  instead_name TEXT,
  instead_host TEXT,
  CHECK ((instead_id IS NULL) = (instead_host IS NULL))
) STRICT;

CREATE TABLE away_sent (
  id TEXT PRIMARY KEY,
  computer_id TEXT NOT NULL REFERENCES computers (id),
  -- What that computer went by as it was written.
  computer_name TEXT NOT NULL,
  from_agent_id TEXT NOT NULL REFERENCES agent_sessions (id),
  -- The agent it is for as its sender named it, then the one that has it there.
  sent_to TEXT NOT NULL,
  to_agent_id TEXT,
  to_name TEXT,
  text TEXT NOT NULL,
  -- That agent's last message that had reached the sender as it wrote this, by its id there.
  heard TEXT,
  state TEXT NOT NULL,
  created_event_id INTEGER NOT NULL REFERENCES events (id),
  updated_event_id INTEGER NOT NULL REFERENCES events (id)
) STRICT;
CREATE INDEX away_sent_state ON away_sent (computer_id, state, created_event_id);

-- Each message another computer sent here: the mail it became, or the code it was refused with.
CREATE TABLE away_taken (
  computer_id TEXT NOT NULL REFERENCES computers (id),
  id TEXT NOT NULL,
  mailbox_id TEXT UNIQUE REFERENCES mailbox (id),
  refused TEXT,
  heard TEXT,
  PRIMARY KEY (computer_id, id),
  CHECK ((mailbox_id IS NULL) <> (refused IS NULL))
) STRICT;
