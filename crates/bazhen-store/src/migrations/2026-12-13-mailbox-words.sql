-- What the sender wrote, when the body frames it: an agent's own message, or the human's to
-- everyone on a task; null when the body is the words as written.
ALTER TABLE mailbox ADD COLUMN words TEXT;
-- 1 for mail Bazhen composed, telling an agent what a task verb did, 0 for the human's; null for
-- an agent's, and for mail from before, whose sender nothing tells when no agent sent it.
ALTER TABLE mailbox ADD COLUMN composed INTEGER;
