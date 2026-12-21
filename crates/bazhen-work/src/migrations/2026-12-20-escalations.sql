-- The task an agent's escalation asks the human about, when it names one: the item the layer
-- raises carries none, and an agent asks the human about a task one thing at a time.
CREATE TABLE escalations (
  attention_id TEXT PRIMARY KEY,
  task_id TEXT NOT NULL
) STRICT;
