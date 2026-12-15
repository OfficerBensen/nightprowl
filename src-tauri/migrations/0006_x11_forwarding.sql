-- 0006: per-connection SSH X11 forwarding. Off by default: programs on the server can
-- see and control the local X display, so it is only for servers the user trusts.

ALTER TABLE connections ADD COLUMN x11_forwarding INTEGER NOT NULL DEFAULT 0;
