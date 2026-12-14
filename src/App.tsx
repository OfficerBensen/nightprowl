import { useCallback, useEffect, useState } from "react";
import { ConnectionEditor } from "./components/ConnectionEditor";
import { FolderEditor } from "./components/FolderEditor";
import { Sidebar, type Selection } from "./components/Sidebar";
import { errorMessage, ipc, type Connection, type Folder } from "./lib/ipc";

type Pane =
  | { kind: "empty" }
  | { kind: "connection"; id: string | null; folderId: string | null }
  | { kind: "folder"; id: string | null; parentId: string | null };

export default function App() {
  const [folders, setFolders] = useState<Folder[]>([]);
  const [connections, setConnections] = useState<Connection[]>([]);
  const [pane, setPane] = useState<Pane>({ kind: "empty" });
  // Bumped to remount an editor when the same item is reopened.
  const [paneKey, setPaneKey] = useState(0);
  const [status, setStatus] = useState<{ text: string; error: boolean } | null>(null);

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

  async function doImport() {
    setStatus(null);
    try {
      const summary = await ipc.importConnections();
      if (!summary) return;
      await refresh();
      setStatus({
        text: `Imported ${summary.connections} connection(s) and ${summary.folders} folder(s). Passwords are not included in exports; add them per connection.`,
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
        onSelect={(s) => {
          if (!s) open({ kind: "empty" });
          else if (s.kind === "connection") open({ kind: "connection", id: s.id, folderId: null });
          else open({ kind: "folder", id: s.id, parentId: null });
        }}
        onNewConnection={() => open({ kind: "connection", id: null, folderId: selectedFolderId() })}
        onNewFolder={() => open({ kind: "folder", id: null, parentId: selectedFolderId() })}
        onImport={doImport}
        onExport={doExport}
      />
      <main className="workspace">
        <div className="tabbar" role="tablist" aria-label="Sessions" />
        {status && (
          <div className={`status ${status.error ? "error" : ""}`} role="status">
            <span>{status.text}</span>
            <button type="button" className="link" onClick={() => setStatus(null)} aria-label="Dismiss">
              ×
            </button>
          </div>
        )}
        <section className="pane">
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
