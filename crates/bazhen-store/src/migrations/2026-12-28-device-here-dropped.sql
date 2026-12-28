-- A device counts wherever it shows its pass, so where it was paired is read no more.
ALTER TABLE devices DROP COLUMN here;
