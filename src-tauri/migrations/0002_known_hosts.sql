-- 0002: trusted SSH host keys (our own known_hosts store).
-- `key` is the OpenSSH public key without comment: "<algorithm> <base64>".
-- A host:port may have several trusted keys (one per algorithm).

CREATE TABLE known_hosts (
    host        TEXT NOT NULL,
    port        INTEGER NOT NULL CHECK (port BETWEEN 1 AND 65535),
    key         TEXT NOT NULL,
    fingerprint TEXT NOT NULL,
    added_at    INTEGER NOT NULL,
    PRIMARY KEY (host, port, key)
);
