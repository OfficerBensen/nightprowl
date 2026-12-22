import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { isAt, stepPlace, type Place } from "../lib/connectionOrder";
import { byName, matches, target } from "../lib/connectionSearch";
import type { Connection, Folder } from "../lib/ipc";
import { useRowDrag } from "../lib/rowDrag";
import { ChevronIcon, ExportIcon, ImportIcon, PlayIcon, PlusIcon } from "./icons";

export type Selection = { kind: "connection"; id: string } | { kind: "folder"; id: string } | null;

interface Props {
  folders: Folder[];
  connections: Connection[];
  selection: Selection;
  onSelect: (s: Selection) => void;
  /** Opens a session (double-click, Enter or the Connect button). */
  onConnect: (c: Connection) => void;
  /** Dragged, or moved with the keyboard, to another place in the list. */
  onMove: (id: string, to: Place) => void;
  onNewConnection: () => void;
  onNewFolder: () => void;
  onImport: () => void;
  onExport: () => void;
}

/** A place in the list, with how to show it: a line at a row's edge, or a frame around a folder's heading. */
interface Drop extends Place {
  mark: { kind: "row"; id: string; edge: "before" | "after" } | { kind: "group"; key: string };
}

/** Key of the group that holds connections outside any folder. */
const UNGROUPED = "";

/** Legacy means weak SSH algorithms, or, for VNC, that unencrypted VNC is allowed. Telnet is never encrypted by itself. */
function profileBadge(c: Connection): ReactNode {
  if (c.protocol === "telnet" && !c.jumpHostId)
    return (
      <span className="badge badge-legacy" title="Telnet is not encrypted">
        PLAIN
      </span>
    );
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

  const folderIds = useMemo(() => new Set(folders.map((f) => f.id)), [folders]);
  /** The folder a connection is shown in (null: Ungrouped). */
  const groupOf = (c: Connection) => (c.folderId && folderIds.has(c.folderId) ? c.folderId : null);

  const childConnections = useMemo(() => {
    const map = new Map<string | null, Connection[]>();
    for (const c of connections) {
      const parent = c.folderId && folderIds.has(c.folderId) ? c.folderId : null;
      map.set(parent, [...(map.get(parent) ?? []), c]);
    }
    return map;
  }, [folderIds, connections]);

  /** Connections in a folder and all its subfolders. */
  const countIn = (id: string): number =>
    (childConnections.get(id)?.length ?? 0) + (childFolders.get(id) ?? []).reduce((n, f) => n + countIn(f.id), 0);

  const scrollRef = useRef<HTMLElement>(null);
  const [announcement, setAnnouncement] = useState("");
  /** A row moved with the keyboard, which loses focus when it changes place in the page. */
  const refocusRef = useRef<string | null>(null);
  useEffect(() => {
    const id = refocusRef.current;
    if (id === null) return;
    refocusRef.current = null;
    const row = scrollRef.current?.querySelector<HTMLElement>(`[data-conn="${CSS.escape(id)}"] .conn-main`);
    row?.focus();
    row?.scrollIntoView({ block: "nearest" });
  }, [connections]);

  /** What a drop at this point of the window does. */
  const dropAt = (id: string, x: number, y: number): Drop | null => {
    const el = document.elementFromPoint(x, y);
    if (!el || !scrollRef.current?.contains(el)) return null;
    let drop: Drop;
    const row = el.closest<HTMLElement>("[data-conn]");
    const over = connections.find((c) => c.id === row?.dataset.conn);
    if (row && over) {
      const folderId = groupOf(over);
      const box = row.getBoundingClientRect();
      const siblings = childConnections.get(folderId) ?? [];
      const edge = y < box.top + box.height / 2 ? "before" : "after";
      const beforeId = edge === "before" ? over.id : (siblings[siblings.indexOf(over) + 1]?.id ?? null);
      drop = { folderId, beforeId, mark: { kind: "row", id: over.id, edge } };
    } else {
      const key = el.closest<HTMLElement>("[data-group]")?.dataset.group;
      if (key === undefined) return null;
      drop = { folderId: key === UNGROUPED ? null : key, beforeId: null, mark: { kind: "group", key } };
    }
    return isAt(childConnections.get(drop.folderId) ?? [], id, drop) ? null : drop;
  };

  const { drag, start: startDrag, clickIsDrag } = useRowDrag<Drop>(scrollRef, dropAt, (id, { folderId, beforeId }) =>
    props.onMove(id, { folderId, beforeId }),
  );
  const dragged = drag ? connections.find((c) => c.id === drag.id) : undefined;
  const mark = drag?.drop?.mark;

  /** Folders in the order their own connections are shown: a folder's subfolders come before them. Ungrouped is last. */
  const shownGroups = (): (string | null)[] => {
    const walk = (parent: string | null): string[] => (childFolders.get(parent) ?? []).flatMap((f) => [...walk(f.id), f.id]);
    return [...walk(null), null];
  };

  /** Ctrl+Shift+PageUp/PageDown moves the focused connection one place, on into the next folder (as for session tabs). */
  const moveByKey = (c: Connection, up: boolean) => {
    const inGroup = (folderId: string | null) => childConnections.get(folderId) ?? [];
    const to = stepPlace(shownGroups(), inGroup, c.id, up);
    if (!to) {
      setAnnouncement(`${c.name} is already ${up ? "first" : "last"}.`);
      return;
    }
    // Open the folder it goes into, and those around it, so it stays in sight.
    setCollapsed((prev) => {
      const next = new Set(prev);
      if (to.folderId === null) next.delete(UNGROUPED);
      const seen = new Set<string>();
      for (let f = to.folderId; f && !seen.has(f); f = folders.find((x) => x.id === f)?.parentId ?? null) {
        seen.add(f);
        next.delete(f);
      }
      return next;
    });
    const others = inGroup(to.folderId).filter((x) => x.id !== c.id);
    const place = to.beforeId === null ? others.length + 1 : others.findIndex((x) => x.id === to.beforeId) + 1;
    const name = folders.find((f) => f.id === to.folderId)?.name ?? "Ungrouped";
    setAnnouncement(`${c.name}: ${place} of ${others.length + 1} in ${name}.`);
    refocusRef.current = c.id;
    props.onMove(c.id, to);
  };

  const toggle = (id: string) =>
    setCollapsed((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });

  /** Search results are not in the saved order, so rows cannot be moved there. */
  const connectionRow = (c: Connection, depth: number, movable: boolean) => {
    const selected = selection?.kind === "connection" && selection.id === c.id;
    return (
      <li
        key={c.id}
        className={`conn-item ${mark?.kind === "row" && mark.id === c.id ? `drop-${mark.edge}` : ""}`}
        style={{ "--drop-indent": `${8 + depth * 12}px` } as React.CSSProperties}
        data-conn={c.id}
      >
        <div className={`conn ${selected ? "selected" : ""} ${drag?.id === c.id ? "dragging" : ""}`} style={{ paddingLeft: 8 + depth * 12 }}>
          <button
            type="button"
            className="conn-main"
            aria-current={selected || undefined}
            aria-keyshortcuts={movable ? "Control+Enter Control+Shift+PageUp Control+Shift+PageDown" : "Control+Enter"}
            onPointerDown={movable ? (e) => startDrag(e, c.id) : undefined}
            onClick={() => {
              if (!clickIsDrag()) onSelect({ kind: "connection", id: c.id });
            }}
            onDoubleClick={() => onConnect(c)}
            onKeyDown={(e) => {
              if (movable && e.ctrlKey && e.shiftKey && !e.altKey && (e.key === "PageUp" || e.key === "PageDown")) {
                e.preventDefault();
                moveByKey(c, e.key === "PageUp");
              } else if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) onConnect(c);
            }}
            title={`${target(c)} (double-click to connect${movable ? ", drag to move" : ""})`}
          >
            <span className={`proto proto-${c.protocol}`}>{c.protocol.toUpperCase()}</span>
            <span className="conn-text">
              <span className="conn-name">{c.name}</span>
              <span className="conn-sub">{target(c)}</span>
            </span>
            {profileBadge(c)}
          </button>
          <button type="button" className="icon-btn conn-go" aria-label={`Connect to ${c.name}`} title="Connect" onClick={() => onConnect(c)}>
            <PlayIcon size={0.9} />
          </button>
        </div>
      </li>
    );
  };

  const groupHead = (key: string, name: string, count: number, depth: number, folder: Folder | null) => {
    const open = !collapsed.has(key);
    const selected = folder !== null && selection?.kind === "folder" && selection.id === folder.id;
    return (
      <div
        className={`group-head ${selected ? "selected" : ""} ${mark?.kind === "group" && mark.key === key ? "drop-into" : ""}`}
        style={{ paddingLeft: 8 + depth * 12 }}
        data-group={key}
      >
        <button type="button" className="group-toggle" aria-expanded={open} onClick={() => toggle(key)}>
          <span className="caret" aria-hidden="true">
            <ChevronIcon direction={open ? "down" : "right"} size={0.85} />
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
    ...(childConnections.get(parent) ?? []).map((c) => connectionRow(c, depth, true)),
  ];

  const roots = childConnections.get(null) ?? [];
  const q = query.trim();
  const results = q ? connections.filter((c) => matches(c, q)).sort(byName) : null;

  return (
    <aside className="sidebar">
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
          <PlusIcon size={1.25} />
        </button>
      </div>
      <div className="side-files">
        <button type="button" title="Add connections from an exported file" onClick={props.onImport}>
          <ImportIcon />
          Import
        </button>
        <button type="button" title="Save your connections to a file, without passwords" onClick={props.onExport}>
          <ExportIcon />
          Export
        </button>
      </div>
      <nav ref={scrollRef} className="tree-scroll" aria-label="Saved connections">
        {results ? (
          results.length ? (
            <ul className="tree">{results.map((c) => connectionRow(c, 0, false))}</ul>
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
            {/* Shown while dragging even when empty, to drop on. */}
            {(roots.length > 0 || drag) && (
              <li>
                {groupHead(UNGROUPED, "Ungrouped", roots.length, 0, null)}
                {!collapsed.has(UNGROUPED) && <ul className="tree">{roots.map((c) => connectionRow(c, 0, true))}</ul>}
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
      <p className="visually-hidden" role="status">
        {announcement}
      </p>
      {drag && dragged && (
        <div className="drag-ghost" style={{ transform: `translate(${drag.x + 12}px, ${drag.y + 8}px)` }} aria-hidden="true">
          {dragged.name}
        </div>
      )}
    </aside>
  );
}
