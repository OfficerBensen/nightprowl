-- 0012: saved command snippets for terminals, shared by all SSH tabs. Plain text: the
-- editor warns not to put passwords in them. Not exported, never logged.

CREATE TABLE snippets (
    id         TEXT PRIMARY KEY NOT NULL,
    name       TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 100),
    command    TEXT NOT NULL CHECK (length(command) BETWEEN 1 AND 8192),
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;
