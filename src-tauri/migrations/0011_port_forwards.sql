-- 0011: SSH port forwards saved per connection, in the order the user listed them.
-- local: listen here on bind_address:bind_port, connect to target through the server.
-- remote: the server listens on bind_address:bind_port (0: it picks), connects come back
--         here to target. dynamic: a SOCKS5 proxy here on bind_address:bind_port.

CREATE TABLE port_forwards (
    connection_id TEXT NOT NULL REFERENCES connections(id) ON DELETE CASCADE,
    position      INTEGER NOT NULL,
    kind          TEXT NOT NULL CHECK (kind IN ('local', 'remote', 'dynamic')),
    bind_address  TEXT NOT NULL,
    bind_port     INTEGER NOT NULL CHECK (bind_port BETWEEN 0 AND 65535),
    target_host   TEXT NOT NULL DEFAULT '',
    target_port   INTEGER NOT NULL DEFAULT 0 CHECK (target_port BETWEEN 0 AND 65535),
    enabled       INTEGER NOT NULL DEFAULT 1,
    PRIMARY KEY (connection_id, position)
) STRICT;
