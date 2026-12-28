-- The desktop app on another computer is a device of kind 'computer'. It has no key: the person's
-- own ssh lets it in, and it is known by an id it drew at random, of which this keeps the SHA-256.
-- NULL for every other kind.
ALTER TABLE devices ADD COLUMN app_id_hash TEXT;
CREATE UNIQUE INDEX devices_app_id_hash ON devices (app_id_hash);
