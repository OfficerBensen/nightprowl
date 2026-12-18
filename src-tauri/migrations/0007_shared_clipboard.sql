-- 0007: per-connection shared clipboard for RDP and VNC. Off by default: the remote
-- desktop can read what was copied locally (passwords included) and write to the local
-- clipboard, so it is only for servers the user trusts.

ALTER TABLE connections ADD COLUMN shared_clipboard INTEGER NOT NULL DEFAULT 0;
