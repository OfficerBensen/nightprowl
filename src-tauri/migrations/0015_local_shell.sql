-- 0015: local shells (PowerShell, Command Prompt, the user's own shell). SQLite cannot change
-- a CHECK, so the table is rebuilt with the wider protocol list, as in 0014.
--
-- For a local shell, `host` is which one (default, powershell, pwsh, cmd) and `port` is 0.

CREATE TABLE connections_new (
    id               TEXT PRIMARY KEY NOT NULL,
    name             TEXT NOT NULL,
    protocol         TEXT NOT NULL CHECK (protocol IN ('ssh', 'sftp', 'rdp', 'vnc', 'telnet', 'serial', 'wsl', 'shell')),
    host             TEXT NOT NULL,
    port             INTEGER NOT NULL CHECK (port BETWEEN 1 AND 65535 OR (port = 0 AND protocol IN ('serial', 'wsl', 'shell'))),
    username         TEXT NOT NULL DEFAULT '',
    auth_method      TEXT NOT NULL CHECK (auth_method IN ('none', 'password', 'key', 'agent', 'smartcard')),
    key_path         TEXT,
    folder_id        TEXT REFERENCES folders(id) ON DELETE SET NULL,
    notes            TEXT NOT NULL DEFAULT '',
    crypto_profile   TEXT NOT NULL DEFAULT 'modern' CHECK (crypto_profile IN ('modern', 'fips', 'legacy')),
    secret_ref       TEXT,
    created_at       INTEGER NOT NULL,
    updated_at       INTEGER NOT NULL,
    x11_forwarding   INTEGER NOT NULL DEFAULT 0,
    shared_clipboard INTEGER NOT NULL DEFAULT 0,
    desktop_scaling  TEXT NOT NULL DEFAULT 'fit',
    jump_host_id     TEXT REFERENCES connections(id) ON DELETE SET NULL,
    position         INTEGER NOT NULL DEFAULT 0,
    -- Serial line settings; the defaults (9600 8N1) for every other protocol.
    serial_baud_rate    INTEGER NOT NULL DEFAULT 9600 CHECK (serial_baud_rate > 0),
    serial_data_bits    INTEGER NOT NULL DEFAULT 8 CHECK (serial_data_bits BETWEEN 5 AND 8),
    serial_parity       TEXT NOT NULL DEFAULT 'none' CHECK (serial_parity IN ('none', 'odd', 'even')),
    serial_stop_bits    INTEGER NOT NULL DEFAULT 1 CHECK (serial_stop_bits IN (1, 2)),
    serial_flow_control TEXT NOT NULL DEFAULT 'none' CHECK (serial_flow_control IN ('none', 'xonxoff', 'rtscts'))
);

INSERT INTO connections_new (
    id, name, protocol, host, port, username, auth_method, key_path, folder_id, notes,
    crypto_profile, secret_ref, created_at, updated_at, x11_forwarding, shared_clipboard,
    desktop_scaling, jump_host_id, position,
    serial_baud_rate, serial_data_bits, serial_parity, serial_stop_bits, serial_flow_control
)
SELECT
    id, name, protocol, host, port, username, auth_method, key_path, folder_id, notes,
    crypto_profile, secret_ref, created_at, updated_at, x11_forwarding, shared_clipboard,
    desktop_scaling, jump_host_id, position,
    serial_baud_rate, serial_data_bits, serial_parity, serial_stop_bits, serial_flow_control
FROM connections;

DROP TABLE connections;
ALTER TABLE connections_new RENAME TO connections;

CREATE INDEX idx_connections_folder ON connections(folder_id);
