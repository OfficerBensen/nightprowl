-- 0003: trusted RDP server certificates that do not chain to the OS trust store
-- (typically the self-signed certificate Windows generates). Pinned by the SHA-256 of
-- the certificate's DER encoding. Like known_hosts, a host:port may have several.

CREATE TABLE rdp_certificates (
    host        TEXT NOT NULL,
    port        INTEGER NOT NULL CHECK (port BETWEEN 1 AND 65535),
    fingerprint TEXT NOT NULL,
    subject     TEXT NOT NULL,
    added_at    INTEGER NOT NULL,
    PRIMARY KEY (host, port, fingerprint)
);
