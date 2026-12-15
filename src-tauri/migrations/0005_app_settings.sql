-- 0005: app-wide settings (key/value). Holds the PKCS#11 module path for smart cards.
-- Never secrets. Not part of connection import/export.

CREATE TABLE app_settings (
    key        TEXT PRIMARY KEY NOT NULL,
    value      TEXT NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;
