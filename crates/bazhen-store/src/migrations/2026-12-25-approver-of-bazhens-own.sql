-- The approver is Claude Code from here on. One left on from before was switched on for a script, so
-- it is switched off, and only a press starts it.
INSERT INTO approver_switch (is_on, at)
SELECT 0, strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE (SELECT is_on FROM approver_switch ORDER BY id DESC LIMIT 1) = 1;

-- Its script runs no more, so nothing may say that what was confirmed of it still does.
DELETE FROM program_confirmations WHERE name = 'approver';
