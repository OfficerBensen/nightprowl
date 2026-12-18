-- 0010: SSH jump hosts (ProxyJump). An SSH or SFTP connection may go through another saved
-- SSH connection, which may itself have one; the app refuses cycles. Deleting a jump host
-- makes its users connect directly.

ALTER TABLE connections ADD COLUMN jump_host_id TEXT REFERENCES connections(id) ON DELETE SET NULL;
