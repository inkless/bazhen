-- The question each agent asked about a page of the notebook with decisions, until all of them are
-- answered or it is taken back. Whether it is open its item in the inbox says: one that was dismissed
-- may be opened again, so the last of those that are closed stay. No answer is kept, only that it was
-- given.
CREATE TABLE asked_pages (
  attention_id TEXT PRIMARY KEY,
  agent_id TEXT NOT NULL,
  -- The page's address in the notebook, as it was then: its task's folder may move.
  address TEXT NOT NULL,
  -- What the page asked when it was last read, at the question or at an answer: a list in JSON, each
  -- with its number, its question, what stands for it as it was shown, and whom its answer went to.
  decisions TEXT NOT NULL
) STRICT;
