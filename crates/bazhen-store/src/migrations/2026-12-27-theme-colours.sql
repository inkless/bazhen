-- Whose colours every page and terminal is drawn in, light or dark as the theme says.
ALTER TABLE theme ADD COLUMN colours TEXT NOT NULL DEFAULT 'bazhen';
