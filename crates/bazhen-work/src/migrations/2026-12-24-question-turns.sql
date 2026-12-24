-- Whom a question is asked of once the agent that has it has had its time: what is left of the list
-- it was asked under. One with no rows here, as each asked before this table, goes to the human.
CREATE TABLE question_turns (
  question_id TEXT NOT NULL,
  -- How many are asked after it, so the first of the rows counts the most.
  behind INTEGER NOT NULL,
  -- As the list names it: an agent's name, or the word for whoever gave the task.
  who TEXT NOT NULL,
  -- How long it is asked, in milliseconds; NULL for as long as it can answer.
  time_ms INTEGER,
  PRIMARY KEY (question_id, behind)
) STRICT, WITHOUT ROWID;
