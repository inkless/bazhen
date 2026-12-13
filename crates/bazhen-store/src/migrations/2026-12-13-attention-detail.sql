-- What an approval asks to do, as the protocol's ApprovalDetail in JSON; null for every other
-- kind and for an item asked before it was kept.
ALTER TABLE attention_items ADD COLUMN detail TEXT;
