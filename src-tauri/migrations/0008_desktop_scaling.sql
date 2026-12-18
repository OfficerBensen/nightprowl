-- 0008: per-connection desktop scaling for RDP and VNC: 'fit' scales the desktop to the
-- window (and asks the server to match its size), 'actual' shows it 1:1 with scrollbars.

ALTER TABLE connections ADD COLUMN desktop_scaling TEXT NOT NULL DEFAULT 'fit';
