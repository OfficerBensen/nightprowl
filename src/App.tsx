import { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import eyes from "./assets/eyes.png";
import { AboutDialog } from "./components/AboutDialog";
import { ConnectionEditor } from "./components/ConnectionEditor";
import { FolderEditor } from "./components/FolderEditor";
import { ReportIssueDialog } from "./components/ReportIssueDialog";
import { SettingsDialog } from "./components/SettingsDialog";
import { AppearanceDialog } from "./components/AppearanceDialog";
import { DesktopTab } from "./components/DesktopTab";
import { Sidebar, type Selection } from "./components/Sidebar";
import { Toolbar } from "./components/Toolbar";
import { TerminalTab } from "./components/TerminalTab";
import { TransfersDrawer } from "./components/TransfersDrawer";
import { SnippetsDialog } from "./components/SnippetsDialog";
import { QuickConnect } from "./components/QuickConnect";
import { fontSizeKey, stepFontSize } from "./lib/appearance";
import { useBroadcast } from "./lib/broadcast";
import { moveInList, type Place } from "./lib/connectionOrder";
import { fullTarget, noteConnectionOpened, recentConnections, target, type HostDraft } from "./lib/connectionSearch";
import { SIDEBAR_MIN, clampSidebar, loadSidebarWidth, saveSidebarWidth, sidebarMax } from "./lib/sidebarWidth";
import { errorMessage, ipc, type AppInfo, type AvailableUpdate, type Connection, type Folder, type SessionState } from "./lib/ipc";
import {
  MAX_PANES,
  arrange,
  boxStyle,
  panes,
  removePane,
  setRatio,
  splitPane,
  type Divider,
  type Layout,
  type SplitDirection,
} from "./lib/layout";
import { CloseIcon, SearchIcon } from "./components/icons";

type Pane =
  | { kind: "empty" }
  | { kind: "connection"; id: string | null; folderId: string | null; draft?: HostDraft }
  | { kind: "folder"; id: string | null; parentId: string | null };

/** One session: a pane of a tab. */
interface SessionTab {
  tabId: string;
  /** Snapshot taken when the tab opened; refreshed from the saved list while it exists. */
  connection: Connection;
  state: SessionState;
  /** A running session that came back from a pop-out window: the tab takes it over. */
  attach?: string;
}

/** A tab in the tab bar: one or more session panes. */
interface Page {
  id: string;
  layout: Layout;
  /** The pane last used: it gets the keyboard when the tab is shown. */
  focus: string;
}

function onePane(tabId: string): Page {
  return { id: crypto.randomUUID(), layout: { kind: "pane", id: tabId }, focus: tabId };
}

/** A session's state in words, for the tab's accessible name and tooltip (the dot alone is colour and shape). */
const STATE_WORDS: Record<SessionState, string> = {
  connecting: "connecting",
  hostKey: "waiting for host key",
  authenticating: "signing in",
  connected: "connected",
  closed: "closed",
  error: "error",
};

function reorder<T>(list: T[], from: number, to: number): T[] {
  const next = [...list];
  const moved = next.splice(from, 1);
  next.splice(to, 0, ...moved);
  return next;
}

/** The startup update check runs once per launch, even when StrictMode mounts App twice. */
let startupCheckDone = false;

export default function App() {
  const [folders, setFolders] = useState<Folder[]>([]);
  const [connections, setConnections] = useState<Connection[]>([]);
  const [pane, setPane] = useState<Pane>({ kind: "empty" });
  const [showSettings, setShowSettings] = useState(false);
  /** Ids of recently opened connections, newest first, for the start page. */
  const [recent, setRecent] = useState(recentConnections);
  const [showAppearance, setShowAppearance] = useState(false);
  const [showSnippets, setShowSnippets] = useState(false);
  const [showQuick, setShowQuick] = useState(false);
  /** What had the keyboard before Quick connect opened, to give it back if nothing is opened. */
  const quickReturnRef = useRef<HTMLElement | null>(null);
  /** The sidebar's width in px, or null for the stylesheet's default. */
  const [sidebarWidth, setSidebarWidth] = useState(loadSidebarWidth);
  const [about, setAbout] = useState<AppInfo | null>(null);
  const [showReport, setShowReport] = useState(false);
  /** A newer release, once a check has found one. */
  const [update, setUpdate] = useState<AvailableUpdate | null>(null);
  // Bumped to remount an editor when the same item is reopened.
  const [paneKey, setPaneKey] = useState(0);
  const [status, setStatus] = useState<{ text: string; error: boolean } | null>(null);
  /** Every session, in the order they opened; each belongs to exactly one page. */
  const [tabs, setTabs] = useState<SessionTab[]>([]);
  const [pages, setPages] = useState<Page[]>([]);
  /** null shows the connections pane. */
  const [activePage, setActivePage] = useState<string | null>(null);
  const [dragPage, setDragPage] = useState<string | null>(null);
  const pagesRef = useRef<HTMLDivElement>(null);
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

  // Only if the user turned it on (About). A failure stays quiet: nobody asked just now, and About can check again.
  useEffect(() => {
    if (startupCheckDone) return;
    startupCheckDone = true;
    void (async () => {
      try {
        if (!(await ipc.startupUpdateCheck())) return;
        const result = await ipc.checkForUpdates();
        if (result.status === "available") setUpdate(result);
      } catch {
        // Logged by the backend.
      }
    })();
  }, []);

  /** The last sidebar move being saved. */
  const movesRef = useRef<Promise<void>>(Promise.resolve());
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
      const page = onePane(tabId);
      setTabs((t) => [...t, { tabId, connection, state: "connecting", attach: sessionId }]);
      setPages((p) => [...p, page]);
      setActivePage(page.id);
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

  // Quick connect: Ctrl+K anywhere but a terminal (where Ctrl+K is the shell's) or a remote desktop (whose keys go to
  // the server); Ctrl+Shift+K in a terminal too. Pressing it again closes the box.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.code !== "KeyK" || !(e.ctrlKey || e.metaKey) || e.altKey || e.repeat) return;
      const el = e.target instanceof Element ? e.target : null;
      if (el?.closest(".desktop-canvas")) return;
      if (!e.shiftKey && el?.closest(".xterm")) return;
      e.preventDefault();
      setShowQuick((open) => {
        if (open) return false;
        // Not over another app dialog.
        if (document.querySelector(".overlay-window:not(.quick-overlay)")) return false;
        quickReturnRef.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
        return true;
      });
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  function openAbout() {
    ipc
      .appInfo()
      .then(setAbout)
      .catch((e: unknown) => setStatus({ text: errorMessage(e), error: true }));
  }

  function openQuick() {
    quickReturnRef.current = null;
    setShowQuick(true);
  }

  // Keep a remembered sidebar width inside the window when the window gets narrower.
  useEffect(() => {
    const onResize = () => setSidebarWidth((w) => (w === null ? null : Math.min(w, sidebarMax())));
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, []);

  /** Width the sidebar has on screen now (its default is in rem, so measure it). */
  const currentSidebarWidth = () => sidebarWidth ?? document.querySelector(".shell > .sidebar")?.getBoundingClientRect().width ?? 364;

  function dragSidebar(e: React.PointerEvent<HTMLDivElement>) {
    if (e.button !== 0) return;
    e.preventDefault();
    const handle = e.currentTarget;
    handle.setPointerCapture(e.pointerId);
    const startX = e.clientX;
    const start = currentSidebarWidth();
    let last = start;
    const move = (ev: PointerEvent) => {
      last = clampSidebar(start + ev.clientX - startX);
      setSidebarWidth(last);
    };
    const up = () => {
      handle.removeEventListener("pointermove", move);
      handle.removeEventListener("pointerup", up);
      handle.removeEventListener("pointercancel", up);
      document.body.classList.remove("resizing-row");
      saveSidebarWidth(last);
    };
    document.body.classList.add("resizing-row");
    handle.addEventListener("pointermove", move);
    handle.addEventListener("pointerup", up);
    handle.addEventListener("pointercancel", up);
  }

  function sidebarKey(e: React.KeyboardEvent) {
    const step = e.shiftKey ? 64 : 16;
    let next: number | null;
    if (e.key === "ArrowLeft") next = clampSidebar(currentSidebarWidth() - step);
    else if (e.key === "ArrowRight") next = clampSidebar(currentSidebarWidth() + step);
    else if (e.key === "Home") next = null;
    else return;
    e.preventDefault();
    setSidebarWidth(next);
    saveSidebarWidth(next);
  }

  function goHome() {
    open({ kind: "empty" });
  }

  function closeQuick(restoreFocus: boolean) {
    setShowQuick(false);
    const el = quickReturnRef.current;
    quickReturnRef.current = null;
    if (restoreFocus && el?.isConnected) requestAnimationFrame(() => el.focus());
  }

  const open = (p: Pane) => {
    setStatus(null);
    setActivePage(null);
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
    noteConnectionOpened(c.id);
    setRecent(recentConnections());
    const tabId = crypto.randomUUID();
    const page = onePane(tabId);
    setTabs((t) => [...t, { tabId, connection: c, state: "connecting" }]);
    setPages((p) => [...p, page]);
    setActivePage(page.id);
  }

  /** Moves a connection in the sidebar: shown at once, saved one after another so quick moves land in order. */
  function moveConnection(id: string, to: Place) {
    setConnections((list) => moveInList(list, id, to));
    movesRef.current = movesRef.current.then(async () => {
      try {
        await ipc.moveConnection(id, to.folderId, to.beforeId);
      } catch (e) {
        await refresh();
        setStatus({ text: `Could not move the connection: ${errorMessage(e)}`, error: true });
      }
    });
  }

  /** Closes a whole tab and every session in it. */
  function closePage(pageId: string) {
    const page = pages.find((p) => p.id === pageId);
    if (!page) return;
    const gone = new Set(panes(page.layout));
    const index = pages.indexOf(page);
    const next = pages.filter((p) => p.id !== pageId);
    setTabs((t) => t.filter((x) => !gone.has(x.tabId)));
    setPages(next);
    if (activePage === pageId) setActivePage(next[Math.min(index, next.length - 1)]?.id ?? null);
  }

  /** Closes one pane; the tab goes with its last pane. */
  function closePane(tabId: string) {
    const page = pages.find((p) => panes(p.layout).includes(tabId));
    if (!page) return;
    const layout = removePane(page.layout, tabId);
    if (!layout) {
      closePage(page.id);
      return;
    }
    setTabs((t) => t.filter((x) => x.tabId !== tabId));
    setPages((list) =>
      list.map((p) => (p.id === page.id ? { ...p, layout, focus: p.focus === tabId ? (panes(layout)[0] ?? "") : p.focus } : p)),
    );
  }

  /** Opens another session of the same connection beside or below a pane. */
  function split(tabId: string, direction: SplitDirection) {
    const page = pages.find((p) => panes(p.layout).includes(tabId));
    const source = tabs.find((t) => t.tabId === tabId);
    if (!page || !source) return;
    if (panes(page.layout).length >= MAX_PANES) {
      setStatus({ text: `A tab holds at most ${MAX_PANES} panes.`, error: true });
      return;
    }
    const added = crypto.randomUUID();
    const connection = connections.find((c) => c.id === source.connection.id) ?? source.connection;
    setTabs((t) => [...t, { tabId: added, connection, state: "connecting" }]);
    setPages((list) =>
      list.map((p) => (p.id === page.id ? { ...p, layout: splitPane(p.layout, tabId, added, direction), focus: added } : p)),
    );
  }

  const focusPane = useCallback((pageId: string, tabId: string) => {
    setPages((list) => list.map((p) => (p.id === pageId && p.focus !== tabId ? { ...p, focus: tabId } : p)));
  }, []);

  /** Drags a divider; double-click puts it back in the middle. */
  function dragDivider(e: React.MouseEvent, pageId: string, d: Divider) {
    const area = pagesRef.current?.getBoundingClientRect();
    if (!area || e.button !== 0) return;
    e.preventDefault();
    const row = d.direction === "row";
    const move = (ev: MouseEvent) => {
      const at = row ? (ev.clientX - area.left) / area.width : (ev.clientY - area.top) / area.height;
      const ratio = (at - (row ? d.box.x : d.box.y)) / (row ? d.box.w : d.box.h);
      setPages((list) => list.map((p) => (p.id === pageId ? { ...p, layout: setRatio(p.layout, d.path, ratio) } : p)));
    };
    const up = () => {
      window.removeEventListener("mousemove", move);
      window.removeEventListener("mouseup", up);
      document.body.classList.remove(row ? "resizing-row" : "resizing-column");
    };
    document.body.classList.add(row ? "resizing-row" : "resizing-column");
    window.addEventListener("mousemove", move);
    window.addEventListener("mouseup", up);
  }

  /** Arrow keys move a focused divider (Shift for bigger steps); Home puts it back in the middle. */
  function dividerKey(e: React.KeyboardEvent, pageId: string, d: Divider) {
    const row = d.direction === "row";
    const step = e.shiftKey ? 0.1 : 0.02;
    let ratio: number;
    if (e.key === (row ? "ArrowLeft" : "ArrowUp")) ratio = d.ratio - step;
    else if (e.key === (row ? "ArrowRight" : "ArrowDown")) ratio = d.ratio + step;
    else if (e.key === "Home") ratio = 0.5;
    else return;
    e.preventDefault();
    setPages((list) => list.map((p) => (p.id === pageId ? { ...p, layout: setRatio(p.layout, d.path, ratio) } : p)));
  }

  /** Arrow keys, Home and End move focus between the tabs (the tab list is one Tab stop); Enter or Space opens one. */
  function tabListKey(e: React.KeyboardEvent<HTMLDivElement>) {
    if (e.ctrlKey || e.altKey || e.metaKey || e.shiftKey) return;
    if (!["ArrowLeft", "ArrowRight", "Home", "End"].includes(e.key)) return;
    const list = [...e.currentTarget.querySelectorAll<HTMLElement>('[role="tab"]')];
    const at = list.indexOf(document.activeElement as HTMLElement);
    if (at < 0 || list.length === 0) return;
    e.preventDefault();
    const next =
      e.key === "Home" ? 0 : e.key === "End" ? list.length - 1 : (at + (e.key === "ArrowLeft" ? -1 : 1) + list.length) % list.length;
    list[next]?.focus();
  }

  /** Ctrl+Shift+PageUp/PageDown on a focused tab moves it one place left or right (the keyboard way to reorder). */
  function tabMoveKey(e: React.KeyboardEvent, pageId: string) {
    if (e.key === "Delete" && !e.ctrlKey && !e.shiftKey && !e.altKey && !e.metaKey) {
      // The keyboard way to close a tab (its × button is mouse only); focus goes to the tab that is shown next.
      e.preventDefault();
      closePage(pageId);
      requestAnimationFrame(() => {
        document.querySelector<HTMLElement>('.tabbar [role="tab"][tabindex="0"]')?.focus();
      });
      return;
    }
    if (!e.ctrlKey || !e.shiftKey || e.altKey || (e.key !== "PageUp" && e.key !== "PageDown")) return;
    e.preventDefault();
    const from = pages.findIndex((p) => p.id === pageId);
    const to = from + (e.key === "PageUp" ? -1 : 1);
    if (from < 0 || to < 0 || to >= pages.length) return;
    setPages((list) => reorder(list, from, to));
    // Moving the element in the DOM drops its focus; put it back once React has placed it.
    requestAnimationFrame(() => {
      document.querySelector<HTMLElement>(`.tab-label[data-page="${pageId}"]`)?.focus();
    });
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
    <div className="shell" style={sidebarWidth === null ? undefined : ({ "--sidebar-width": `${sidebarWidth}px` } as React.CSSProperties)}>
      <Toolbar
        onSnippets={() => setShowSnippets(true)}
        onHome={goHome}
        onQuickConnect={openQuick}
        onAppearance={() => setShowAppearance(true)}
        onSettings={() => setShowSettings(true)}
        onReportIssue={() => setShowReport(true)}
        onAbout={openAbout}
        updateVersion={update?.version ?? null}
      />
      <Sidebar
        folders={folders}
        connections={connections}
        selection={selection}
        onConnect={connect}
        onMove={moveConnection}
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
      <div
        className="sidebar-resizer"
        role="separator"
        aria-orientation="vertical"
        aria-label="Resize the connections list"
        aria-valuemin={SIDEBAR_MIN}
        aria-valuemax={sidebarMax()}
        aria-valuenow={Math.round(sidebarWidth ?? 364)}
        tabIndex={0}
        title="Drag to resize · double-click to reset"
        onPointerDown={dragSidebar}
        onDoubleClick={() => {
          setSidebarWidth(null);
          saveSidebarWidth(null);
        }}
        onKeyDown={sidebarKey}
      />
      {showSettings && <SettingsDialog onClose={() => setShowSettings(false)} />}
      {showAppearance && <AppearanceDialog onClose={() => setShowAppearance(false)} />}
      {showSnippets && <SnippetsDialog onClose={() => setShowSnippets(false)} />}
      {showQuick && (
        <QuickConnect
          connections={connections}
          folders={folders}
          onConnect={(c) => {
            closeQuick(false);
            connect(c);
          }}
          onEdit={(c) => {
            closeQuick(false);
            open({ kind: "connection", id: c.id, folderId: null });
          }}
          onAdd={(draft) => {
            closeQuick(false);
            open({ kind: "connection", id: null, folderId: null, draft });
          }}
          onClose={() => closeQuick(true)}
        />
      )}
      {about && (
        <AboutDialog
          info={about}
          update={update}
          onUpdate={setUpdate}
          onReportIssue={() => {
            setAbout(null);
            setShowReport(true);
          }}
          onClose={() => setAbout(null)}
        />
      )}
      {showReport && <ReportIssueDialog onClose={() => setShowReport(false)} />}
      <main className="workspace">
        <div className="tabbar" role="tablist" aria-label="Sessions" onKeyDown={tabListKey}>
          {pages.length > 0 && (
            <button
              type="button"
              role="tab"
              id="tab-home"
              className={`tab tab-home ${activePage === null ? "active" : ""}`}
              aria-selected={activePage === null}
              tabIndex={activePage === null ? 0 : -1}
              onClick={() => setActivePage(null)}
            >
              Connections
            </button>
          )}
          {pages.map((page, index) => {
            const members = panes(page.layout)
              .map((id) => tabs.find((t) => t.tabId === id))
              .filter((t): t is SessionTab => t !== undefined);
            const live = (t: SessionTab) => connections.find((c) => c.id === t.connection.id) ?? t.connection;
            const focused = members.find((t) => t.tabId === page.focus) ?? members[0];
            const label = members.map((t) => live(t).name).join(" | ");
            const target = (t: SessionTab) => fullTarget(live(t));
            const broadcasting = members.some((t) => broadcast.has(t.tabId));
            const stateWord = STATE_WORDS[focused?.state ?? "closed"];
            return (
              <div
                key={page.id}
                role="presentation"
                className={`tab ${activePage === page.id ? "active" : ""} ${dragPage === page.id ? "dragging" : ""}`}
                draggable
                onDragStart={(e) => {
                  setDragPage(page.id);
                  e.dataTransfer.effectAllowed = "move";
                }}
                onDragOver={(e) => {
                  if (!dragPage || dragPage === page.id) return;
                  e.preventDefault();
                  const from = pages.findIndex((x) => x.id === dragPage);
                  if (from >= 0) setPages((list) => reorder(list, from, index));
                }}
                onDragEnd={() => setDragPage(null)}
                onAuxClick={(e) => {
                  if (e.button === 1) closePage(page.id);
                }}
              >
                <button
                  type="button"
                  role="tab"
                  id={`tab-${page.id}`}
                  className="tab-label"
                  data-page={page.id}
                  aria-selected={activePage === page.id}
                  tabIndex={activePage === page.id ? 0 : -1}
                  aria-keyshortcuts="Delete Control+Shift+PageUp Control+Shift+PageDown"
                  onKeyDown={(e) => tabMoveKey(e, page.id)}
                  title={
                    `${stateWord[0]?.toUpperCase()}${stateWord.slice(1)}\n` +
                    members.map(target).join("\n") +
                    (broadcasting ? "\nBroadcast typing is on" : "")
                  }
                  onClick={() => setActivePage(page.id)}
                >
                  <span className={`dot dot-${focused?.state ?? "closed"}`} aria-hidden="true" />
                  {broadcasting && <BroadcastIcon />}
                  {members.length > 1 && (
                    <span className="tab-panes" aria-hidden="true">
                      {members.length}
                    </span>
                  )}
                  {label}
                  <span className="visually-hidden">
                    , {stateWord}
                    {members.length > 1 ? `, ${members.length} panes` : ""}
                  </span>
                </button>
                {/* Mouse only: the keyboard closes the focused tab with Delete, so this stays out of the tab order and
                    out of the tab list's accessibility tree (a tab list may hold only tabs). */}
                <button
                  type="button"
                  className="tab-close"
                  tabIndex={-1}
                  aria-hidden="true"
                  title="Close (Delete)"
                  onClick={() => closePage(page.id)}
                >
                  <CloseIcon size={1} />
                </button>
              </div>
            );
          })}
        </div>
        {status && (
          <div className={`status ${status.error ? "error" : ""}`} role="status">
            <span>{status.text}</span>
            <button type="button" className="link" onClick={() => setStatus(null)} aria-label="Dismiss">
              <CloseIcon size={1} />
            </button>
          </div>
        )}
        <div
          className="pages"
          ref={pagesRef}
          hidden={activePage === null}
          role="tabpanel"
          aria-labelledby={activePage ? `tab-${activePage}` : undefined}
        >
          {tabs.map((t) => {
            const page = pages.find((p) => panes(p.layout).includes(t.tabId));
            if (!page) return null;
            const box = arrange(page.layout).boxes.get(t.tabId);
            const shown = activePage === page.id;
            const inSplit = page.layout.kind === "split";
            const props = {
              connection: connections.find((c) => c.id === t.connection.id) ?? t.connection,
              active: shown,
              onState: (state: SessionState) => setTabState(t.tabId, state),
              onClose: () => closePane(t.tabId),
            };
            // The tab's own protocol decides the view, even if the saved connection is edited later.
            const protocol = t.connection.protocol;
            return (
              <div
                key={t.tabId}
                className="pane-slot"
                style={box ? boxStyle(box) : undefined}
                hidden={!shown}
                onFocus={() => focusPane(page.id, t.tabId)}
                onMouseDown={() => focusPane(page.id, t.tabId)}
              >
                {protocol === "rdp" || protocol === "vnc" ? (
                  <DesktopTab protocol={protocol} {...props} attach={t.attach} onPoppedOut={() => closePane(t.tabId)} />
                ) : (
                  <TerminalTab
                    tabId={t.tabId}
                    {...props}
                    focused={shown && page.focus === t.tabId}
                    inSplit={inSplit}
                    onSplit={(direction) => split(t.tabId, direction)}
                  />
                )}
              </div>
            );
          })}
          {pages
            .filter((p) => p.id === activePage)
            .flatMap((p) =>
              arrange(p.layout).dividers.map((d) => {
                const row = d.direction === "row";
                const at = row ? d.box.x + d.box.w * d.ratio : d.box.y + d.box.h * d.ratio;
                const style = row
                  ? { left: `${(at * 100).toFixed(4)}%`, top: `${(d.box.y * 100).toFixed(4)}%`, height: `${(d.box.h * 100).toFixed(4)}%` }
                  : { top: `${(at * 100).toFixed(4)}%`, left: `${(d.box.x * 100).toFixed(4)}%`, width: `${(d.box.w * 100).toFixed(4)}%` };
                return (
                  <div
                    key={`${p.id}:${d.path}`}
                    className={`pane-divider pane-divider-${d.direction}`}
                    style={style}
                    role="separator"
                    aria-orientation={row ? "vertical" : "horizontal"}
                    aria-label={row ? "Resize the panes side by side" : "Resize the panes above and below"}
                    aria-valuemin={10}
                    aria-valuemax={90}
                    aria-valuenow={Math.round(d.ratio * 100)}
                    tabIndex={0}
                    title="Drag or use the arrow keys to resize; double-click or Home to share evenly"
                    onMouseDown={(e) => dragDivider(e, p.id, d)}
                    onKeyDown={(e) => dividerKey(e, p.id, d)}
                    onDoubleClick={() =>
                      setPages((list) => list.map((x) => (x.id === p.id ? { ...x, layout: setRatio(x.layout, d.path, 0.5) } : x)))
                    }
                  />
                );
              }),
            )}
        </div>
        <section
          className="pane"
          hidden={activePage !== null}
          role={pages.length > 0 ? "tabpanel" : undefined}
          aria-labelledby={pages.length > 0 ? "tab-home" : undefined}
        >
          {pane.kind === "connection" && (pane.id === null || editing) ? (
            <ConnectionEditor
              key={paneKey}
              connection={editing ?? null}
              folders={folders}
              connections={connections}
              defaultFolderId={pane.folderId}
              draft={pane.draft}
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
            <Welcome
              recent={recent.map((id) => connections.find((c) => c.id === id)).filter((c) => c !== undefined)}
              onConnect={connect}
              onNewConnection={() => open({ kind: "connection", id: null, folderId: selectedFolderId() })}
              onQuickConnect={openQuick}
            />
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

/** How many recent connections the start page lists. */
const RECENT_SHOWN = 6;

interface WelcomeProps {
  /** Recently opened connections that still exist, newest first. */
  recent: Connection[];
  onConnect: (c: Connection) => void;
  onNewConnection: () => void;
  onQuickConnect: () => void;
}

function Welcome({ recent, onConnect, onNewConnection, onQuickConnect }: WelcomeProps) {
  return (
    <div className="welcome">
      <img src={eyes} alt="" />
      <h1>Nightprowl</h1>
      <p>Double-click a connection in the list to connect, or click it to edit.</p>
      <div className="welcome-actions">
        <button type="button" className="primary" onClick={onNewConnection}>
          New connection
        </button>
        <button type="button" title="Find a saved connection and open it (Ctrl+K)" onClick={onQuickConnect}>
          <SearchIcon />
          Quick connect
        </button>
      </div>
      {recent.length > 0 && (
        <section className="recent" aria-labelledby="recent-title">
          <h2 id="recent-title">Recent connections</h2>
          <ul>
            {recent.slice(0, RECENT_SHOWN).map((c) => (
              <li key={c.id}>
                <button type="button" title={`Connect to ${fullTarget(c)}`} onClick={() => onConnect(c)}>
                  <span className={`proto proto-${c.protocol}`}>{c.protocol.toUpperCase()}</span>
                  <span className="recent-name">{c.name}</span>
                  <span className="recent-target">{target(c)}</span>
                </button>
              </li>
            ))}
          </ul>
        </section>
      )}
      <ul className="tips">
        <li>Ctrl+K (Ctrl+Shift+K in a terminal) finds a saved connection by name, host or tag and opens it.</li>
        <li>Drag a connection in the list to reorder it or put it in a folder; Ctrl+Shift+PageUp/PageDown moves the focused one.</li>
        <li>Open the same host as many times as you like; every tab is its own session. Drag tabs to reorder them.</li>
        <li>In a terminal, Ctrl+Shift+C copies the selection and Ctrl+Shift+V pastes. Ctrl+click opens a link.</li>
        <li>Split a terminal with Alt+Shift+Plus or Alt+Shift+Minus; Broadcast (Ctrl+Shift+B) types into several at once; Ctrl+Shift+S types a saved snippet.</li>
        <li>Files opens an SFTP browser on the same SSH connection; transfers show in the bar below.</li>
        <li>SSH, SFTP, RDP, VNC, Telnet, serial ports, WSL and local shells. Smart cards (CAC/PIV) work for SSH sign-in and RDP redirection.</li>
      </ul>
    </div>
  );
}
