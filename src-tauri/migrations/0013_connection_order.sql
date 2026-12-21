-- 0013: connections have a place in their folder, set by dragging them in the sidebar.
-- Positions count within one folder (or within Ungrouped); gaps are fine. Existing
-- connections keep the alphabetical order they were shown in.

ALTER TABLE connections ADD COLUMN position INTEGER NOT NULL DEFAULT 0;

UPDATE connections SET position = (
    SELECT COUNT(*) FROM connections AS other
    WHERE other.folder_id IS connections.folder_id
      AND (other.name COLLATE NOCASE < connections.name
           OR (other.name COLLATE NOCASE = connections.name AND other.rowid < connections.rowid))
);
