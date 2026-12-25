-- With no script confirmed, an approver that is on is Bazhen's own from here on. One left on from
-- before was switched on for a script alone, so it is switched off, and only a press starts it.
INSERT INTO approver_switch (is_on, at)
SELECT 0, strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE (SELECT is_on FROM approver_switch ORDER BY id DESC LIMIT 1) = 1
  AND (SELECT text FROM program_confirmations WHERE name = 'approver'
       ORDER BY id DESC LIMIT 1) IS NULL;

-- The newest row of the script's as the switch was pressed: a stop recorded since is another.
ALTER TABLE approver_switch ADD COLUMN script INTEGER;
