-- The item for the human that the human answered with the message; NULL when it answers none.
ALTER TABLE mailbox ADD COLUMN answers TEXT;
-- An answer's body names its item, in words Bazhen writes; one from before it did isn't told apart.
UPDATE mailbox SET answers = (
  SELECT a.id FROM attention_items a
  WHERE a.agent_session_id = mailbox.agent_session_id
    AND instr(mailbox.body, '" (' || a.id || '). In their words, each line quoted:') > 0)
WHERE composed = 0 AND body LIKE 'The human answered "%';
