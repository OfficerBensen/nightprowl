-- 0004: pinned TLS certificates are shared by RDP and VNC (VeNCrypt). The table is
-- renamed and each row records which service it was pinned for (shown in Known hosts).
-- A host:port belongs to one service, so the primary key is unchanged.

ALTER TABLE rdp_certificates RENAME TO tls_certificates;
ALTER TABLE tls_certificates
    ADD COLUMN service TEXT NOT NULL DEFAULT 'rdp' CHECK (service IN ('rdp', 'vnc'));
