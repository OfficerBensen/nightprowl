-- 0001: folders, saved connections and their tags.
-- No secrets here: `secret_ref` is only the keyring account name.

CREATE TABLE folders (
    id         TEXT PRIMARY KEY NOT NULL,
    parent_id  TEXT REFERENCES folders(id) ON DELETE CASCADE,
    name       TEXT NOT NULL,
    created_at INTEGER NOT NULL
);

CREATE INDEX idx_folders_parent ON folders(parent_id);

CREATE TABLE connections (
    id             TEXT PRIMARY KEY NOT NULL,
    name           TEXT NOT NULL,
    protocol       TEXT NOT NULL CHECK (protocol IN ('ssh', 'sftp', 'rdp', 'vnc')),
    host           TEXT NOT NULL,
    port           INTEGER NOT NULL CHECK (port BETWEEN 1 AND 65535),
    username       TEXT NOT NULL DEFAULT '',
    auth_method    TEXT NOT NULL CHECK (auth_method IN ('none', 'password', 'key', 'agent', 'smartcard')),
    key_path       TEXT,
    folder_id      TEXT REFERENCES folders(id) ON DELETE SET NULL,
    notes          TEXT NOT NULL DEFAULT '',
    crypto_profile TEXT NOT NULL DEFAULT 'modern' CHECK (crypto_profile IN ('modern', 'fips', 'legacy')),
    secret_ref     TEXT,
    created_at     INTEGER NOT NULL,
    updated_at     INTEGER NOT NULL
);

CREATE INDEX idx_connections_folder ON connections(folder_id);

CREATE TABLE connection_tags (
    connection_id TEXT NOT NULL REFERENCES connections(id) ON DELETE CASCADE,
    tag           TEXT NOT NULL,
    PRIMARY KEY (connection_id, tag)
);
