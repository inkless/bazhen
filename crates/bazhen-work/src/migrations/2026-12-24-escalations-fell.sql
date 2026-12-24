-- Whether the item tells the human of a subtask that fell to them, which its agent never asked:
-- an agent is told when the human dismisses its question, and not of these.
ALTER TABLE escalations ADD COLUMN fell INTEGER NOT NULL DEFAULT 0;
