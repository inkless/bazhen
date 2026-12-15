-- The latest closed items, newest closed first, which needs_you reads on every build. Closed
-- items are never deleted, so without this each build reads every item there has been.
CREATE INDEX attention_items_state_updated ON attention_items (state, updated_event_id);
