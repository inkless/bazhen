-- Whether an agent started on a task in the project gets a git worktree, on until the human turns it off.
ALTER TABLE projects ADD COLUMN worktrees INTEGER NOT NULL DEFAULT 1;
