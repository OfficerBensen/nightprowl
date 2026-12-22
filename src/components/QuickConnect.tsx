import { useEffect, useMemo, useRef, useState } from "react";
import { useModalFocus } from "../lib/modalFocus";
import { rankConnections, recentConnections, target, unsavedHost, type HostDraft } from "../lib/connectionSearch";
import type { Connection, Folder } from "../lib/ipc";
import { folderOptions } from "./folders";
import { PlusIcon } from "./icons";

interface Props {
  connections: Connection[];
  folders: Folder[];
  /** Opens a session of it in a new tab (and closes the box). */
  onConnect: (c: Connection) => void;
  /** Opens it in the editor instead (and closes the box). */
  onEdit: (c: Connection) => void;
  /** Starts a new connection for a typed address that is not saved (and closes the box). */
  onAdd: (draft: HostDraft) => void;
  onClose: () => void;
}

/** Ctrl+K: search saved connections and open one, or add the typed host when it is not saved. Enter connects, Shift+Enter edits, Esc closes. */
export function QuickConnect({ connections, folders, onConnect, onEdit, onAdd, onClose }: Props) {
  // App puts focus back itself when quick connect closes.
  const trap = useModalFocus(false);
  const [query, setQuery] = useState("");
  const [index, setIndex] = useState(0);
  const [recent] = useState(recentConnections);
  const listRef = useRef<HTMLUListElement>(null);
  const shown = useMemo(() => rankConnections(connections, query, recent), [connections, query, recent]);
  /** Offered as the last row, so Enter still opens the best match when there is one. */
  const draft = useMemo(() => unsavedHost(connections, query), [connections, query]);
  const count = shown.length + (draft ? 1 : 0);
  const current = Math.min(index, Math.max(count - 1, 0));
  const addSelected = draft !== null && current === shown.length;
  const folderLabels = useMemo(() => new Map(folderOptions(folders).map((o) => [o.folder.id, o.label])), [folders]);
  const recentSet = useMemo(() => new Set(recent), [recent]);

  useEffect(() => {
    listRef.current?.querySelector(".quick-item.selected")?.scrollIntoView({ block: "nearest" });
  }, [current]);

  function choose(c: Connection | undefined, edit: boolean) {
    if (!c) return;
    if (edit) onEdit(c);
    else onConnect(c);
  }

  function onKeyDown(e: React.KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      onClose();
    } else if (e.key === "ArrowDown" || (e.key === "Tab" && !e.shiftKey)) {
      e.preventDefault();
      setIndex(count ? (current + 1) % count : 0);
    } else if (e.key === "ArrowUp" || (e.key === "Tab" && e.shiftKey)) {
      e.preventDefault();
      setIndex(count ? (current - 1 + count) % count : 0);
    } else if (e.key === "PageDown" || e.key === "PageUp") {
      e.preventDefault();
      setIndex(Math.max(0, Math.min(count - 1, current + (e.key === "PageDown" ? 8 : -8))));
    } else if (e.key === "Enter") {
      e.preventDefault();
      if (addSelected) onAdd(draft);
      else choose(shown[current], e.shiftKey);
    }
  }

  const activeId = addSelected ? "quick-add" : shown[current] ? `quick-${shown[current].id}` : undefined;

  return (
    <div
      className="overlay overlay-window quick-overlay"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div className="dialog quick-connect" role="dialog" aria-modal="true" ref={trap} aria-label="Quick connect" onKeyDown={onKeyDown}>
        <input
          type="search"
          className="quick-input"
          placeholder="Name, host or IP address"
          aria-label="Search saved connections, or type a new host"
          role="combobox"
          aria-expanded="true"
          aria-controls="quick-list"
          aria-activedescendant={activeId}
          value={query}
          onChange={(e) => {
            setQuery(e.target.value);
            setIndex(0);
          }}
          autoFocus
          spellCheck={false}
        />
        <ul id="quick-list" className="quick-list" role="listbox" aria-label="Connections" ref={listRef}>
          {count === 0 ? (
            <li className="muted quick-empty">{connections.length ? "No connection matches." : "No saved connections yet."}</li>
          ) : (
            shown.map((c, i) => {
              const folder = c.folderId ? folderLabels.get(c.folderId) : undefined;
              return (
                <li
                  key={c.id}
                  id={`quick-${c.id}`}
                  role="option"
                  aria-selected={i === current}
                  className={`quick-item ${i === current ? "selected" : ""}`}
                  onMouseMove={() => i !== current && setIndex(i)}
                  onClick={(e) => choose(c, e.shiftKey)}
                >
                  <span className={`proto proto-${c.protocol}`}>{c.protocol.toUpperCase()}</span>
                  <span className="quick-name">{c.name}</span>
                  <span className="quick-target">{target(c)}</span>
                  {folder && <span className="quick-folder">{folder}</span>}
                  {!query.trim() && recentSet.has(c.id) && <span className="quick-recent">recent</span>}
                </li>
              );
            })
          )}
          {draft && (
            <li
              id="quick-add"
              role="option"
              aria-selected={addSelected}
              className={`quick-item ${addSelected ? "selected" : ""}`}
              onMouseMove={() => !addSelected && setIndex(shown.length)}
              onClick={() => onAdd(draft)}
            >
              <span className="quick-add-icon">
                <PlusIcon />
              </span>
              <span className="quick-add-text">Add {query.trim()} as a new connection</span>
            </li>
          )}
        </ul>
        <p className="hint quick-foot">
          {addSelected ? (
            <>
              <kbd>Enter</kbd> add
            </>
          ) : (
            <>
              <kbd>Enter</kbd> connect · <kbd>Shift+Enter</kbd> edit
            </>
          )}{" "}
          · <kbd>↑</kbd> <kbd>↓</kbd> choose · <kbd>Esc</kbd> close
        </p>
      </div>
    </div>
  );
}
