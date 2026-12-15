import { useMemo, useState, type ReactNode } from "react";
import eyes from "../assets/eyes.png";
import { DEFAULT_PORTS, type Connection, type Folder } from "../lib/ipc";

export type Selection = { kind: "connection"; id: string } | { kind: "folder"; id: string } | null;

interface Props {
  folders: Folder[];
  connections: Connection[];
  selection: Selection;
  onSelect: (s: Selection) => void;
  /** Opens a session (double-click, Enter or the ▶ button). */
  onConnect: (c: Connection) => void;
  onNewConnection: () => void;
  onNewFolder: () => void;
  onImport: () => void;
  onExport: () => void;
  onKnownHosts: () => void;
  onSmartCards: () => void;
  onAppearance: () => void;
  onAbout: () => void;
}

/** Key of the group that holds connections outside any folder. */
const UNGROUPED = "";

function matches(c: Connection, q: string): boolean {
  const hay = [c.name, c.host, c.username, c.protocol, c.notes, ...c.tags].join("\n").toLowerCase();
  return q
    .toLowerCase()
    .split(/\s+/)
    .filter(Boolean)
    .every((term) => hay.includes(term));
}

function target(c: Connection): string {
  const port = c.port !== DEFAULT_PORTS[c.protocol] ? `:${c.port}` : "";
  return `${c.username ? `${c.username}@` : ""}${c.host}${port}`;
}

/** Legacy means weak SSH algorithms, or, for VNC, that unencrypted VNC is allowed. */
function profileBadge(c: Connection): ReactNode {
  if (c.cryptoProfile === "fips") return <span className="badge badge-fips">FIPS</span>;
  if (c.cryptoProfile !== "legacy") return null;
  return c.protocol === "vnc" ? (
    <span className="badge badge-legacy" title="Unencrypted VNC is allowed">
      PLAIN
    </span>
  ) : (
    <span className="badge badge-legacy" title="Legacy crypto profile: weak algorithms allowed">
      LEGACY
    </span>
  );
}

function FolderIcon() {
  return (
    <svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true">
      <path
        d="M1.5 4.5v8a1 1 0 0 0 1 1h11a1 1 0 0 0 1-1v-6a1 1 0 0 0-1-1H8L6.5 3.5h-4a1 1 0 0 0-1 1Z M8 7.5v4 M6 9.5h4"
        fill="none"
        stroke="currentColor"
        strokeWidth="1.2"
        strokeLinejoin="round"
      />
    </svg>
  );
}

export function Sidebar(props: Props) {
  const { folders, connections, selection, onSelect, onConnect } = props;
  const [query, setQuery] = useState("");
  const [collapsed, setCollapsed] = useState<Set<string>>(new Set());

  const childFolders = useMemo(() => {
    const ids = new Set(folders.map((f) => f.id));
    const map = new Map<string | null, Folder[]>();
    for (const f of [...folders].sort((a, b) => a.name.localeCompare(b.name))) {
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

  /** Connections in a folder and all its subfolders. */
  const countIn = (id: string): number =>
    (childConnections.get(id)?.length ?? 0) + (childFolders.get(id) ?? []).reduce((n, f) => n + countIn(f.id), 0);

  const toggle = (id: string) =>
    setCollapsed((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });

  const connectionRow = (c: Connection, depth: number) => {
    const selected = selection?.kind === "connection" && selection.id === c.id;
    return (
      <li key={c.id}>
        <div className={`conn ${selected ? "selected" : ""}`} style={{ paddingLeft: 8 + depth * 12 }}>
          <button
            type="button"
            className="conn-main"
            aria-current={selected || undefined}
            onClick={() => onSelect({ kind: "connection", id: c.id })}
            onDoubleClick={() => onConnect(c)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) onConnect(c);
            }}
            title={`${target(c)} (double-click to connect)`}
          >
            <span className={`proto proto-${c.protocol}`}>{c.protocol.toUpperCase()}</span>
            <span className="conn-text">
              <span className="conn-name">{c.name}</span>
              <span className="conn-sub">{target(c)}</span>
            </span>
            {profileBadge(c)}
          </button>
          <button type="button" className="icon-btn conn-go" aria-label={`Connect to ${c.name}`} title="Connect" onClick={() => onConnect(c)}>
            ▶
          </button>
        </div>
      </li>
    );
  };

  const groupHead = (key: string, name: string, count: number, depth: number, folder: Folder | null) => {
    const open = !collapsed.has(key);
    const selected = folder !== null && selection?.kind === "folder" && selection.id === folder.id;
    return (
      <div className={`group-head ${selected ? "selected" : ""}`} style={{ paddingLeft: 8 + depth * 12 }}>
        <button type="button" className="group-toggle" aria-expanded={open} onClick={() => toggle(key)}>
          <span className="caret" aria-hidden="true">
            {open ? "▾" : "▸"}
          </span>
          <span className="group-name">{name}</span>
          <span className="count">{count}</span>
        </button>
        {folder && (
          <button
            type="button"
            className="icon-btn group-edit"
            aria-label={`Edit folder ${folder.name}`}
            title="Edit folder"
            onClick={() => onSelect({ kind: "folder", id: folder.id })}
          >
            ✎
          </button>
        )}
      </div>
    );
  };

  const folderBranch = (parent: string, depth: number): ReactNode[] => [
    ...(childFolders.get(parent) ?? []).map((f) => (
      <li key={f.id}>
        {groupHead(f.id, f.name, countIn(f.id), depth, f)}
        {!collapsed.has(f.id) && <ul className="tree">{folderBranch(f.id, depth + 1)}</ul>}
      </li>
    )),
    ...(childConnections.get(parent) ?? []).map((c) => connectionRow(c, depth)),
  ];

  const roots = childConnections.get(null) ?? [];
  const q = query.trim();
  const results = q ? connections.filter((c) => matches(c, q)) : null;

  return (
    <aside className="sidebar">
      <div className="brand">
        <img src={eyes} alt="" />
        <span>Nightprowl</span>
      </div>
      <div className="side-actions">
        <input
          type="search"
          className="search"
          placeholder="Search connections"
          aria-label="Search connections"
          title="Searches name, host, user, protocol, tags and notes"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
        />
        <button type="button" className="icon-btn new-folder" aria-label="New folder" title="New folder" onClick={props.onNewFolder}>
          <FolderIcon />
        </button>
        <button type="button" className="primary add" aria-label="New connection" title="New connection" onClick={props.onNewConnection}>
          +
        </button>
      </div>
      <nav className="tree-scroll" aria-label="Saved connections">
        {results ? (
          results.length ? (
            <ul className="tree">{results.map((c) => connectionRow(c, 0))}</ul>
          ) : (
            <p className="side-empty">No matches.</p>
          )
        ) : folders.length || connections.length ? (
          <ul className="tree">
            {(childFolders.get(null) ?? []).map((f) => (
              <li key={f.id}>
                {groupHead(f.id, f.name, countIn(f.id), 0, f)}
                {!collapsed.has(f.id) && <ul className="tree">{folderBranch(f.id, 1)}</ul>}
              </li>
            ))}
            {roots.length > 0 && (
              <li>
                {groupHead(UNGROUPED, "Ungrouped", roots.length, 0, null)}
                {!collapsed.has(UNGROUPED) && <ul className="tree">{roots.map((c) => connectionRow(c, 0))}</ul>}
              </li>
            )}
          </ul>
        ) : (
          <div className="side-empty">
            No saved connections yet.
            <br />
            <button type="button" className="link accent" onClick={props.onNewConnection}>
              Add your first host
            </button>
          </div>
        )}
      </nav>
      <div className="side-foot">
        <button type="button" className="link" onClick={props.onImport}>
          Import
        </button>
        <button type="button" className="link" onClick={props.onExport}>
          Export
        </button>
        <button type="button" className="link" onClick={props.onKnownHosts}>
          Known hosts
        </button>
        <button type="button" className="link" onClick={props.onSmartCards}>
          Smart cards
        </button>
        <button type="button" className="link" onClick={props.onAppearance}>
          Appearance
        </button>
        <button type="button" className="link" onClick={props.onAbout}>
          About
        </button>
      </div>
    </aside>
  );
}
