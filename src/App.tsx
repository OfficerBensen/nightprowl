import { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import eyes from "./assets/eyes.png";
import { ConnectionEditor } from "./components/ConnectionEditor";
import { FolderEditor } from "./components/FolderEditor";
import { KnownHostsDialog } from "./components/KnownHostsDialog";
import { SmartCardDialog } from "./components/SmartCardDialog";
import { AppearanceDialog } from "./components/AppearanceDialog";
import { DesktopTab } from "./components/DesktopTab";
import { Sidebar, type Selection } from "./components/Sidebar";
import { Toolbar } from "./components/Toolbar";
import { TerminalTab } from "./components/TerminalTab";
import { TransfersDrawer } from "./components/TransfersDrawer";
import { SnippetsDialog } from "./components/SnippetsDialog";
import { fontSizeKey, stepFontSize } from "./lib/appearance";
import { useBroadcast } from "./lib/broadcast";
import { errorMessage, ipc, type AppInfo, type Connection, type Folder, type SessionState } from "./lib/ipc";

type Pane =
  | { kind: "empty" }
  | { kind: "connection"; id: string | null; folderId: string | null }
  | { kind: "folder"; id: string | null; parentId: string | null };

interface SessionTab {
  tabId: string;
  /** Snapshot taken when the tab opened; refreshed from the saved list while it exists. */
  connection: Connection;
  state: SessionState;
  /** A running session that came back from a pop-out window: the tab takes it over. */
  attach?: string;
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
  const [showAppearance, setShowAppearance] = useState(false);
  const [showSnippets, setShowSnippets] = useState(false);
  const [about, setAbout] = useState<AppInfo | null>(null);
  // Bumped to remount an editor when the same item is reopened.
  const [paneKey, setPaneKey] = useState(0);
  const [status, setStatus] = useState<{ text: string; error: boolean } | null>(null);
  const [tabs, setTabs] = useState<SessionTab[]>([]);
  /** null shows the connections pane. */
  const [activeTab, setActiveTab] = useState<string | null>(null);
  const [dragTab, setDragTab] = useState<string | null>(null);
  const broadcast = useBroadcast();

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

  const connectionsRef = useRef(connections);
  useEffect(() => {
    connectionsRef.current = connections;
  });

  // A pop-out desktop asked to come back: open a tab that takes its session over.
  useEffect(() => {
    let unlisten: (() => void) | null = null;
    let gone = false;
    void listen<{ sessionId: string; connectionId: string }>("desktop:return", async (e) => {
      const { sessionId, connectionId } = e.payload;
      let c = connectionsRef.current.find((x) => x.id === connectionId);
      if (!c) c = (await ipc.listConnections().catch(() => [])).find((x) => x.id === connectionId);
      if (!c) return;
      const tabId = crypto.randomUUID();
      const connection = c;
      setTabs((t) => [...t, { tabId, connection, state: "connecting", attach: sessionId }]);
      setActiveTab(tabId);
    }).then((u) => {
      if (gone) u();
      else unlisten = u;
    });
    return () => {
      gone = true;
      unlisten?.();
    };
  }, []);

  // Ctrl +/-/0 change the window text size. Terminals handle these keys themselves (terminal text size).
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.target instanceof Element && e.target.closest(".xterm")) return;
      const step = fontSizeKey(e);
      if (step === null) return;
      e.preventDefault();
      stepFontSize("ui", step);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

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
      const x11 =
        summary.x11Disabled > 0
          ? ` X11 forwarding was turned off for ${summary.x11Disabled}; turn it back on per connection if you trust the server.`
          : "";
      const clipboard =
        summary.clipboardDisabled > 0
          ? ` Clipboard sharing was turned off for ${summary.clipboardDisabled}; turn it back on per connection if you trust the server.`
          : "";
      const forwards =
        summary.forwardsDisabled > 0
          ? ` Port forwards were kept but turned off for ${summary.forwardsDisabled}; check them and turn them back on per connection.`
          : "";
      setStatus({
        text: `Imported ${summary.connections} connection(s) and ${summary.folders} folder(s). Passwords are not included in exports; add them per connection.${legacy}${x11}${clipboard}${forwards}`,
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
      <Toolbar
        onImport={doImport}
        onExport={doExport}
        onKnownHosts={() => setShowKnownHosts(true)}
        onSnippets={() => setShowSnippets(true)}
        onSmartCards={() => setShowSmartCards(true)}
        onAppearance={() => setShowAppearance(true)}
        onAbout={() => {
          ipc
            .appInfo()
            .then(setAbout)
            .catch((e: unknown) => setStatus({ text: errorMessage(e), error: true }));
        }}
      />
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
      />
      {showKnownHosts && <KnownHostsDialog onClose={() => setShowKnownHosts(false)} />}
      {showSmartCards && <SmartCardDialog onClose={() => setShowSmartCards(false)} />}
      {showAppearance && <AppearanceDialog onClose={() => setShowAppearance(false)} />}
      {showSnippets && <SnippetsDialog onClose={() => setShowSnippets(false)} />}
      {about && <AboutDialog info={about} onClose={() => setAbout(null)} />}
      <main className="workspace">
        <div className="tabbar" role="tablist" aria-label="Sessions">
          {tabs.length > 0 && (
            <button
              type="button"
              role="tab"
              className={`tab tab-home ${activeTab === null ? "active" : ""}`}
              aria-selected={activeTab === null}
              onClick={() => setActiveTab(null)}
            >
              Connections
            </button>
          )}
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
                  title={`${live.username ? `${live.username}@` : ""}${live.host}:${live.port}${broadcast.has(t.tabId) ? "\nBroadcast typing is on" : ""}`}
                  onClick={() => setActiveTab(t.tabId)}
                >
                  <span className={`dot dot-${t.state}`} aria-hidden="true" />
                  {broadcast.has(t.tabId) && <BroadcastIcon />}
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
            <DesktopTab
              key={t.tabId}
              protocol={protocol}
              {...props}
              attach={t.attach}
              onPoppedOut={() => closeTab(t.tabId)}
            />
          ) : (
            <TerminalTab key={t.tabId} tabId={t.tabId} {...props} />
          );
        })}
        <section className="pane" hidden={activeTab !== null}>
          {pane.kind === "connection" && (pane.id === null || editing) ? (
            <ConnectionEditor
              key={paneKey}
              connection={editing ?? null}
              folders={folders}
              connections={connections}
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
            <Welcome onNewConnection={() => open({ kind: "connection", id: null, folderId: selectedFolderId() })} />
          )}
        </section>
        <TransfersDrawer />
      </main>
    </div>
  );
}

function BroadcastIcon() {
  return (
    <svg className="tab-broadcast" width="14" height="14" viewBox="0 0 16 16" aria-label="Broadcasting" role="img">
      <circle cx="8" cy="8" r="1.6" fill="currentColor" />
      <path d="M5.2 5.2a4 4 0 0 0 0 5.6M10.8 5.2a4 4 0 0 1 0 5.6M3 3a7 7 0 0 0 0 10M13 3a7 7 0 0 1 0 10" fill="none" stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" />
    </svg>
  );
}

function Welcome({ onNewConnection }: { onNewConnection: () => void }) {
  return (
    <div className="welcome">
      <img src={eyes} alt="" />
      <h1>Nightprowl</h1>
      <p>Double-click a saved connection to connect, or click it to edit.</p>
      <button type="button" className="primary" onClick={onNewConnection}>
        New connection
      </button>
      <ul className="tips">
        <li>Open the same host as many times as you like; every tab is its own session. Drag tabs to reorder them.</li>
        <li>In a terminal, Ctrl+Shift+C copies the selection and Ctrl+Shift+V pastes. Ctrl+click opens a link.</li>
        <li>Broadcast (Ctrl+Shift+B) types into several terminals at once; Ctrl+Shift+S types a saved snippet.</li>
        <li>Files opens an SFTP browser on the same SSH connection; transfers show in the bar below.</li>
        <li>SSH, SFTP, RDP and VNC. Smart cards (CAC/PIV) work for SSH sign-in and RDP redirection.</li>
      </ul>
    </div>
  );
}

function AboutDialog({ info, onClose }: { info: AppInfo; onClose: () => void }) {
  return (
    <div
      className="overlay overlay-window"
      role="dialog"
      aria-modal="true"
      aria-labelledby="about-title"
      onKeyDown={(e) => {
        if (e.key === "Escape") onClose();
      }}
    >
      <div className="dialog about">
        <img src={eyes} alt="" />
        <div className="about-text">
          <h3 id="about-title">
            {info.name} {info.version}
          </h3>
          <p>Remote connections in tabs: SSH and SFTP with Modern, FIPS and Legacy crypto profiles, RDP, VNC, and CAC/PIV smart cards.</p>
          <p className="muted">
            Local only: no cloud sync, no telemetry. Passwords and passphrases are kept in the operating system's keyring, never
            in the app's database.
          </p>
          <div className="editor-foot">
            <button type="button" className="primary" autoFocus onClick={onClose}>
              Close
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
