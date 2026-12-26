-- The allowed origin a device paired from, which until now only its notice kept; NULL where that
-- notice named none. A pairing opens no notice any more, so those there are go.
ALTER TABLE devices ADD COLUMN origin TEXT;
UPDATE devices SET origin = (SELECT device_origin FROM notices
  WHERE kind = 'device_paired' AND device_id = devices.id);
DELETE FROM notices WHERE kind = 'device_paired';
