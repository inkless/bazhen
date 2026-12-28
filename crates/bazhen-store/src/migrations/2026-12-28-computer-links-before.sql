-- The computer that answered at an entry before its ssh was changed, until one answers there again.
ALTER TABLE computer_links ADD COLUMN before_id TEXT REFERENCES computers (id);
