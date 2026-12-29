-- The question each agent asked about a page of the notebook with decisions, for as long as its item
-- in the inbox is open, or was dismissed and may be opened again. No answer is kept, only that it was
-- given.
CREATE TABLE asked_pages (
  attention_id TEXT PRIMARY KEY,
  agent_id TEXT NOT NULL,
  -- The page's address in the notebook, as it was then: its task's folder may move.
  address TEXT NOT NULL,
  -- What the page asked when it was last read, at the question or at an answer: a list in JSON, each
  -- with its number, its question, what stands for it as it was shown, and whom its answer went to.
  decisions TEXT NOT NULL,
  dismissed INTEGER NOT NULL DEFAULT 0
) STRICT;
