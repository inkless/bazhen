-- The launch preset wins over any other label already using the new key.
UPDATE OR REPLACE agent_labels SET key = 'preset' WHERE key = 'role';
