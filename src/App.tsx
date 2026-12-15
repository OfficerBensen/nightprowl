import { useCallback, useEffect, useState } from "react";
import { ConnectionEditor } from "./components/ConnectionEditor";
import { FolderEditor } from "./components/FolderEditor";
import { KnownHostsDialog } from "./components/KnownHostsDialog";
import { SmartCardDialog } from "./components/SmartCardDialog";
import { DesktopTab } from "./components/DesktopTab";
import { Sidebar, type Selection } from "./components/Sidebar";
import { TerminalTab } from "./components/TerminalTab";
import { errorMessage, ipc, type Connection, type Folder, type SessionState } from "./lib/ipc";

type Pane =
  | { kind: "empty" }
  | { kind: "connection"; id: string | null; folderId: string | null }
  | { kind: "folder"; id: string | null; parentId: string | null };

interface SessionTab {
  tabId: string;
  /** Snapshot taken when the tab opened; refreshed from the saved list while it exists. */
  connection: Connection;
  state: SessionState;
}

function reorder<T>(list: T[], from: number, to: number): T[] {
  const next = [...list];
  const moved = next.splice(from, 1);
  next.splice(to, 0, ...moved);
  return next;
}

export default function App() {
  const [folders, setFolders] = useState<Folder[]>([]);
  const [connections, setConnections] = useState<Connection[]>([]);
  const [pane, setPane] = useState<Pane>({ kind: "empty" });
  const [showKnownHosts, setShowKnownHosts] = useState(false);
  const [showSmartCards, setShowSmartCards] = useState(false);
  // Bumped to remount an editor when the same item is reopened.
  const [paneKey, setPaneKey] = useState(0);
  const [status, setStatus] = useState<{ text: string; error: boolean } | null>(null);
  const [tabs, setTabs] = useState<SessionTab[]>([]);
  /** null shows the connections pane. */
  const [activeTab, setActiveTab] = useState<string | null>(null);
  const [dragTab, setDragTab] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    try {
      const [f, c] = await Promise.all([ipc.listFolders(), ipc.listConnections()]);
      setFolders(f);
      setConnections(c);
    } catch (e) {
      setStatus({ text: errorMessage(e), error: true });
    }
  }, []);

  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect -- initial load from the backend
    void refresh();
  }, [refresh]);

  const open = (p: Pane) => {
    setStatus(null);
    setActiveTab(null);
    setPane(p);
    setPaneKey((k) => k + 1);
  };

  const selectedFolderId = (): string | null => {
    if (pane.kind === "folder") return pane.id ?? pane.parentId;
    if (pane.kind === "connection") return pane.id ? (connections.find((c) => c.id === pane.id)?.folderId ?? null) : pane.folderId;
    return null;
  };

  const selection: Selection =
    pane.kind === "connection" && pane.id
      ? { kind: "connection", id: pane.id }
      : pane.kind === "folder" && pane.id
        ? { kind: "folder", id: pane.id }
        : null;

  function connect(c: Connection) {
    const tabId = crypto.randomUUID();
    setTabs((t) => [...t, { tabId, connection: c, state: "connecting" }]);
    setActiveTab(tabId);
  }

  function closeTab(tabId: string) {
    const index = tabs.findIndex((t) => t.tabId === tabId);
    const next = tabs.filter((t) => t.tabId !== tabId);
    setTabs(next);
    if (activeTab === tabId) setActiveTab(next[Math.min(index, next.length - 1)]?.tabId ?? null);
  }

  const setTabState = useCallback((tabId: string, state: SessionState) => {
    setTabs((list) => list.map((t) => (t.tabId === tabId && t.state !== state ? { ...t, state } : t)));
  }, []);

  async function doImport() {
    setStatus(null);
    try {
      const summary = await ipc.importConnections();
      if (!summary) return;
      await refresh();
      const legacy =
        summary.legacy > 0
          ? ` Warning: ${summary.legacy} use the Legacy profile (weak SSH algorithms, or unencrypted VNC); review them before connecting.`
          : "";
      setStatus({
        text: `Imported ${summary.connections} connection(s) and ${summary.folders} folder(s). Passwords are not included in exports; add them per connection.${legacy}`,
        error: false,
      });
    } catch (e) {
      setStatus({ text: errorMessage(e), error: true });
    }
  }

  async function doExport() {
    setStatus(null);
    try {
      const file = await ipc.exportConnections();
      if (file) setStatus({ text: `Exported to ${file} (without passwords or passphrases).`, error: false });
    } catch (e) {
      setStatus({ text: errorMessage(e), error: true });
    }
  }

  const editing = pane.kind === "connection" && pane.id ? connections.find((c) => c.id === pane.id) : undefined;
  const editingFolder = pane.kind === "folder" && pane.id ? folders.find((f) => f.id === pane.id) : undefined;

  return (
    <div className="shell">
      <Sidebar
        folders={folders}
        connections={connections}
        selection={selection}
        onConnect={connect}
        onSelect={(s) => {
          if (!s) open({ kind: "empty" });
          else if (s.kind === "connection") open({ kind: "connection", id: s.id, folderId: null });
          else open({ kind: "folder", id: s.id, parentId: null });
        }}
        onNewConnection={() => open({ kind: "connection", id: null, folderId: selectedFolderId() })}
        onNewFolder={() => open({ kind: "folder", id: null, parentId: selectedFolderId() })}
        onImport={doImport}
        onExport={doExport}
        onKnownHosts={() => setShowKnownHosts(true)}
        onSmartCards={() => setShowSmartCards(true)}
      />
      {showKnownHosts && <KnownHostsDialog onClose={() => setShowKnownHosts(false)} />}
      {showSmartCards && <SmartCardDialog onClose={() => setShowSmartCards(false)} />}
      <main className="workspace">
        <div className="tabbar" role="tablist" aria-label="Sessions">
          <button
            type="button"
            role="tab"
            className={`tab tab-home ${activeTab === null ? "active" : ""}`}
            aria-selected={activeTab === null}
            onClick={() => setActiveTab(null)}
          >
            Connections
          </button>
          {tabs.map((t, index) => {
            const live = connections.find((c) => c.id === t.connection.id) ?? t.connection;
            return (
              <div
                key={t.tabId}
                className={`tab ${activeTab === t.tabId ? "active" : ""} ${dragTab === t.tabId ? "dragging" : ""}`}
                draggable
                onDragStart={(e) => {
                  setDragTab(t.tabId);
                  e.dataTransfer.effectAllowed = "move";
                }}
                onDragOver={(e) => {
                  if (!dragTab || dragTab === t.tabId) return;
                  e.preventDefault();
                  const from = tabs.findIndex((x) => x.tabId === dragTab);
                  if (from >= 0) setTabs((list) => reorder(list, from, index));
                }}
                onDragEnd={() => setDragTab(null)}
                onAuxClick={(e) => {
                  if (e.button === 1) closeTab(t.tabId);
                }}
              >
                <button
                  type="button"
                  role="tab"
                  className="tab-label"
                  aria-selected={activeTab === t.tabId}
                  title={`${live.username ? `${live.username}@` : ""}${live.host}:${live.port}`}
                  onClick={() => setActiveTab(t.tabId)}
                >
                  <span className={`dot dot-${t.state}`} aria-hidden="true" />
                  {live.name}
                </button>
                <button
                  type="button"
                  className="tab-close"
                  aria-label={`Close ${live.name}`}
                  onClick={() => closeTab(t.tabId)}
                >
                  ×
                </button>
              </div>
            );
          })}
        </div>
        {status && (
          <div className={`status ${status.error ? "error" : ""}`} role="status">
            <span>{status.text}</span>
            <button type="button" className="link" onClick={() => setStatus(null)} aria-label="Dismiss">
              ×
            </button>
          </div>
        )}
        {tabs.map((t) => {
          const props = {
            connection: connections.find((c) => c.id === t.connection.id) ?? t.connection,
            active: activeTab === t.tabId,
            onState: (state: SessionState) => setTabState(t.tabId, state),
            onClose: () => closeTab(t.tabId),
          };
          // The tab's own protocol decides the view, even if the saved connection is edited later.
          const protocol = t.connection.protocol;
          return protocol === "rdp" || protocol === "vnc" ? (
            <DesktopTab key={t.tabId} protocol={protocol} {...props} />
          ) : (
            <TerminalTab key={t.tabId} {...props} />
          );
        })}
        <section className="pane" hidden={activeTab !== null}>
          {pane.kind === "connection" && (pane.id === null || editing) ? (
            <ConnectionEditor
              key={paneKey}
              connection={editing ?? null}
              folders={folders}
              defaultFolderId={pane.folderId}
              onSaved={async (c) => {
                await refresh();
                open({ kind: "connection", id: c.id, folderId: null });
                setStatus({ text: `Saved ${c.name}.`, error: false });
              }}
              onConnect={connect}
              onDuplicated={async (c) => {
                await refresh();
                open({ kind: "connection", id: c.id, folderId: null });
              }}
              onDeleted={async () => {
                await refresh();
                open({ kind: "empty" });
              }}
              onCancel={() => open({ kind: "empty" })}
            />
          ) : pane.kind === "folder" && (pane.id === null || editingFolder) ? (
            <FolderEditor
              key={paneKey}
              folder={editingFolder ?? null}
              folders={folders}
              defaultParentId={pane.parentId}
              onSaved={async (f) => {
                await refresh();
                open({ kind: "folder", id: f.id, parentId: null });
              }}
              onDeleted={async () => {
                await refresh();
                open({ kind: "empty" });
              }}
              onNewSubfolder={(parentId) => open({ kind: "folder", id: null, parentId })}
              onCancel={() => open({ kind: "empty" })}
            />
          ) : (
            <div className="empty">
              <p className="muted">Select a connection to edit it, or create a new one.</p>
            </div>
          )}
        </section>
      </main>
    </div>
  );
}
