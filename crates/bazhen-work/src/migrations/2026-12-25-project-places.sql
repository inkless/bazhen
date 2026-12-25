-- The order the human keeps their projects in: each has its place, the lowest first. Those there
-- are already start in the order of their names.
ALTER TABLE projects ADD COLUMN place INTEGER NOT NULL DEFAULT 0;
UPDATE projects SET place = (SELECT count(*) FROM projects AS p WHERE p.name_key <= projects.name_key);
