import { useMemo, useState, type ReactNode } from "react";
import type { Connection, Folder } from "../lib/ipc";

export type Selection = { kind: "connection"; id: string } | { kind: "folder"; id: string } | null;

interface Props {
  folders: Folder[];
  connections: Connection[];
  selection: Selection;
  onSelect: (s: Selection) => void;
  /** Opens a session (double-click or Enter on an SSH connection). */
  onConnect: (c: Connection) => void;
  onNewConnection: () => void;
  onNewFolder: () => void;
  onImport: () => void;
  onExport: () => void;
  onKnownHosts: () => void;
  onSmartCards: () => void;
}

function matches(c: Connection, q: string): boolean {
  const hay = [c.name, c.host, c.username, c.protocol, c.notes, ...c.tags].join("\n").toLowerCase();
  return q
    .toLowerCase()
    .split(/\s+/)
    .filter(Boolean)
    .every((term) => hay.includes(term));
}

export function Sidebar(props: Props) {
  const { folders, connections, selection, onSelect, onConnect } = props;
  const [query, setQuery] = useState("");
  const [collapsed, setCollapsed] = useState<Set<string>>(new Set());

  const childFolders = useMemo(() => {
    const ids = new Set(folders.map((f) => f.id));
    const map = new Map<string | null, Folder[]>();
    for (const f of folders) {
      const parent = f.parentId && ids.has(f.parentId) ? f.parentId : null;
      map.set(parent, [...(map.get(parent) ?? []), f]);
    }
    return map;
  }, [folders]);

  const childConnections = useMemo(() => {
    const ids = new Set(folders.map((f) => f.id));
    const map = new Map<string | null, Connection[]>();
    for (const c of connections) {
      const parent = c.folderId && ids.has(c.folderId) ? c.folderId : null;
      map.set(parent, [...(map.get(parent) ?? []), c]);
    }
    return map;
  }, [folders, connections]);

  const toggle = (id: string) =>
    setCollapsed((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });

  const connectionRow = (c: Connection, depth: number) => (
    <li key={c.id}>
      <button
        type="button"
        className={`tree-row ${selection?.kind === "connection" && selection.id === c.id ? "selected" : ""}`}
        style={{ paddingLeft: 8 + depth * 14 }}
        onClick={() => onSelect({ kind: "connection", id: c.id })}
        onDoubleClick={() => onConnect(c)}
        title={`${c.username ? `${c.username}@` : ""}${c.host}:${c.port} (double-click to connect)`}
      >
        <span className={`proto proto-${c.protocol}`}>{c.protocol}</span>
        <span className="tree-label">{c.name}</span>
      </button>
    </li>
  );

  const folderBranch = (parent: string | null, depth: number): ReactNode[] => [
    ...(childFolders.get(parent) ?? []).map((f) => {
      const open = !collapsed.has(f.id);
      return (
        <li key={f.id}>
          <div
            className={`tree-row folder ${selection?.kind === "folder" && selection.id === f.id ? "selected" : ""}`}
            style={{ paddingLeft: 8 + depth * 14 }}
          >
            <button
              type="button"
              className="twisty"
              aria-label={open ? `Collapse ${f.name}` : `Expand ${f.name}`}
              aria-expanded={open}
              onClick={() => toggle(f.id)}
            >
              {open ? "▾" : "▸"}
            </button>
            <button type="button" className="tree-label" onClick={() => onSelect({ kind: "folder", id: f.id })}>
              {f.name}
            </button>
          </div>
          {open && <ul className="tree">{folderBranch(f.id, depth + 1)}</ul>}
        </li>
      );
    }),
    ...(childConnections.get(parent) ?? []).map((c) => connectionRow(c, depth)),
  ];

  const q = query.trim();
  const results = q ? connections.filter((c) => matches(c, q)) : null;

  return (
    <aside className="sidebar">
      <h1 className="brand">Nightprowl</h1>
      <div className="toolbar">
        <button type="button" onClick={props.onNewConnection}>
          New connection
        </button>
        <button type="button" onClick={props.onNewFolder}>
          New folder
        </button>
      </div>
      <input
        type="search"
        className="search"
        placeholder="Search name, host, tag…"
        aria-label="Search connections"
        value={query}
        onChange={(e) => setQuery(e.target.value)}
      />
      <nav className="tree-scroll" aria-label="Saved connections">
        {results ? (
          results.length ? (
            <ul className="tree">{results.map((c) => connectionRow(c, 0))}</ul>
          ) : (
            <p className="muted">No matches.</p>
          )
        ) : folders.length || connections.length ? (
          <ul className="tree">{folderBranch(null, 0)}</ul>
        ) : (
          <p className="muted">No saved connections yet.</p>
        )}
      </nav>
      <div className="toolbar footer">
        <button type="button" onClick={props.onImport}>
          Import…
        </button>
        <button type="button" onClick={props.onExport}>
          Export…
        </button>
        <button type="button" onClick={props.onKnownHosts}>
          Known hosts…
        </button>
        <button type="button" onClick={props.onSmartCards}>
          Smart cards…
        </button>
      </div>
    </aside>
  );
}
