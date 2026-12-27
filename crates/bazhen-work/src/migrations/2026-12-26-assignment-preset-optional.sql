-- An assignment may have no preset. The column is replaced in place, so no row, key or index
-- moves, as rebuilding a table that tasks and its own rows are keyed to would move them.
ALTER TABLE assignments ADD COLUMN preset TEXT;
UPDATE assignments SET preset = role;
ALTER TABLE assignments DROP COLUMN role;
ALTER TABLE assignments RENAME COLUMN preset TO role;
