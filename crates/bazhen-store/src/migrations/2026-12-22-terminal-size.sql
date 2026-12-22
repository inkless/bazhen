-- The size a terminal last had, for the one that replaces it to start at; NULL for one whose size
-- was never known. Written straight onto the row and never by an event, as a dragged window
-- resizes many times a second.
ALTER TABLE terminals ADD COLUMN cols INTEGER;
ALTER TABLE terminals ADD COLUMN rows INTEGER;
