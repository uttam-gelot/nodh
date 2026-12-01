-- Connection details for a location on S3 or an S3-compatible object store.
--
-- One JSON blob, not flat bucket/endpoint/region/credential-env columns, mirroring
-- how caps_json already holds LocationCaps: the config is all-or-nothing per row, so
-- there is no partial-NULL state to reason about, and it round-trips through the same
-- domain type (S3Config) that Rust already owns.
--
-- NULL for every kind = 'local' row. Populated only when kind = 's3'.

ALTER TABLE locations ADD COLUMN s3_config_json TEXT;
