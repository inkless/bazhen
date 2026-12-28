-- When the human forgot a computer, or disconnected it: it goes by no name here until it greets
-- again. Its row stays, as the messages sent to it point there.
ALTER TABLE computers ADD COLUMN forgotten_at TEXT;
-- Whether the sender of a message that waits was told that only the human can have it go on.
ALTER TABLE away_sent ADD COLUMN told INTEGER NOT NULL DEFAULT 0;
