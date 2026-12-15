import { useCallback, useEffect, useRef, useState, type FormEvent, type MouseEvent } from "react";
import {
  errorMessage,
  ipc,
  listenTransfer,
  type ConflictDecision,
  type ConflictRequest,
  type RemoteEntry,
  type TransferProgress,
  type TransferStatus,
} from "../lib/ipc";

interface Props {
  /** The connected session, or null while it is not connected. */
  sessionId: string | null;
}

interface TransferItem {
  id: string;
  label: string;
  /** True while the native picker is open; not shown yet. */
  pending: boolean;
  status: TransferStatus;
  progress: TransferProgress | null;
  conflict: ConflictRequest | null;
}

const ENDED = new Set<TransferStatus["state"]>(["done", "cancelled", "error"]);

function parentOf(path: string): string {
  const trimmed = path.replace(/\/+$/, "");
  const i = trimmed.lastIndexOf("/");
  return i <= 0 ? "/" : trimmed.slice(0, i);
}

function formatSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  const units = ["KiB", "MiB", "GiB", "TiB"];
  let v = bytes / 1024;
  let u = 0;
  while (v >= 1024 && u < units.length - 1) {
    v /= 1024;
    u += 1;
  }
  return `${v < 10 ? v.toFixed(1) : Math.round(v)} ${units[u]}`;
}

function isDir(e: RemoteEntry): boolean {
  return e.kind === "dir" || e.targetIsDir;
}

function plural(n: number, word: string): string {
  return `${n} ${word}${n === 1 ? "" : "s"}`;
}

/** Remote file browser and transfers for one SSH session, over its SFTP channel. */
export function FilesPanel({ sessionId }: Props) {
  const [cwd, setCwd] = useState<string | null>(null);
  const [home, setHome] = useState<string | null>(null);
  const [entries, setEntries] = useState<RemoteEntry[]>([]);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [anchor, setAnchor] = useState<number | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [pathInput, setPathInput] = useState("");
  const [newFolder, setNewFolder] = useState<string | null>(null);
  const [transfers, setTransfers] = useState<TransferItem[]>([]);

  const unlistenRef = useRef(new Map<string, () => void>());
  const loadGen = useRef(0);
  const cwdRef = useRef<string | null>(null);
  const sessionRef = useRef(sessionId);

  useEffect(() => {
    sessionRef.current = sessionId;
  });

  const load = useCallback(async (sid: string, path: string) => {
    const gen = ++loadGen.current;
    setLoading(true);
    setError(null);
    try {
      const list = await ipc.sftpList(sid, path);
      if (gen !== loadGen.current) return;
      setEntries(list);
      setCwd(path);
      cwdRef.current = path;
      setPathInput(path);
      setSelected(new Set());
      setAnchor(null);
    } catch (e) {
      if (gen === loadGen.current) setError(errorMessage(e));
    } finally {
      if (gen === loadGen.current) setLoading(false);
    }
  }, []);

  // When the session connects (or reconnects), open SFTP and show the last folder or home.
  useEffect(() => {
    if (!sessionId) return;
    let stale = false;
    void (async () => {
      try {
        const h = await ipc.sftpHome(sessionId);
        if (stale) return;
        setHome(h);
        await load(sessionId, cwdRef.current ?? h);
      } catch (e) {
        if (!stale) setError(errorMessage(e));
      }
    })();
    return () => {
      stale = true;
    };
  }, [sessionId, load]);

  // Closing the tab stops its transfers.
  useEffect(() => {
    const listeners = unlistenRef.current;
    return () => {
      listeners.forEach((off, id) => {
        off();
        void ipc.cancelTransfer(id).catch(() => undefined);
      });
      listeners.clear();
    };
  }, []);

  const refresh = () => {
    if (sessionId && cwd) void load(sessionId, cwd);
  };

  async function startTransfer(
    describe: (result: number | string) => string,
    refreshDir: string | null,
    begin: (sid: string, id: string) => Promise<number | string | null>,
  ) {
    const sid = sessionRef.current;
    if (!sid) return;
    const id = crypto.randomUUID();
    const update = (patch: Partial<TransferItem>) =>
      setTransfers((list) => list.map((t) => (t.id === id ? { ...t, ...patch } : t)));
    const off = await listenTransfer(id, {
      onStatus: (status) => {
        update(ENDED.has(status.state) ? { status, conflict: null } : { status });
        const current = sessionRef.current;
        if (status.state === "done" && refreshDir && refreshDir === cwdRef.current && current)
          void load(current, refreshDir);
      },
      onProgress: (progress) => update({ progress }),
      onConflict: (conflict) => update({ conflict }),
    });
    unlistenRef.current.set(id, off);
    setTransfers((list) => [
      ...list,
      { id, label: "", pending: true, status: { state: "scanning" }, progress: null, conflict: null },
    ]);
    try {
      const result = await begin(sid, id);
      if (result === null) {
        off();
        unlistenRef.current.delete(id);
        setTransfers((list) => list.filter((t) => t.id !== id));
      } else {
        update({ label: describe(result), pending: false });
      }
    } catch (e) {
      update({ label: "Transfer", pending: false, status: { state: "error", message: errorMessage(e) } });
    }
  }

  function upload(folder: boolean) {
    const dir = cwd;
    if (!dir) return;
    void startTransfer(
      (n) => `Upload ${folder ? "folder" : plural(Number(n), "file")} to ${dir}`,
      dir,
      (sid, id) => ipc.sftpUpload(sid, id, dir, folder),
    );
  }

  function download(paths: string[]) {
    if (paths.length === 0) return;
    const first = paths[0] ?? "";
    const what = paths.length === 1 ? (first.split("/").filter(Boolean).pop() ?? first) : plural(paths.length, "item");
    void startTransfer(
      (folder) => `Download ${what} to ${folder}`,
      null,
      (sid, id) => ipc.sftpDownload(sid, id, paths),
    );
  }

  function cancelTransfer(id: string) {
    void ipc.cancelTransfer(id).catch(() => undefined);
  }

  function answerConflict(id: string, decision: ConflictDecision) {
    setTransfers((list) => list.map((t) => (t.id === id ? { ...t, conflict: null } : t)));
    void ipc.answerTransferConflict(id, decision).catch(() => undefined);
  }

  function clearFinished() {
    setTransfers((list) =>
      list.filter((t) => {
        if (!ENDED.has(t.status.state)) return true;
        unlistenRef.current.get(t.id)?.();
        unlistenRef.current.delete(t.id);
        return false;
      }),
    );
  }

  function clickRow(e: MouseEvent, index: number) {
    const path = entries[index]?.path;
    if (path === undefined) return;
    if (e.shiftKey && anchor !== null) {
      const [a, b] = anchor < index ? [anchor, index] : [index, anchor];
      setSelected(new Set(entries.slice(a, b + 1).map((x) => x.path)));
      return;
    }
    if (e.ctrlKey || e.metaKey) {
      setSelected((s) => {
        const next = new Set(s);
        if (next.has(path)) next.delete(path);
        else next.add(path);
        return next;
      });
    } else {
      setSelected(new Set([path]));
    }
    setAnchor(index);
  }

  function openEntry(e: RemoteEntry) {
    if (!sessionId) return;
    if (isDir(e)) void load(sessionId, e.path);
    else download([e.path]);
  }

  function goTo(ev: FormEvent) {
    ev.preventDefault();
    const path = pathInput.trim();
    if (sessionId && path) void load(sessionId, path);
  }

  async function createFolder(ev: FormEvent) {
    ev.preventDefault();
    const name = newFolder?.trim();
    if (!sessionId || !cwd || !name) return;
    try {
      await ipc.sftpMkdir(sessionId, cwd, name);
      setNewFolder(null);
      await load(sessionId, cwd);
    } catch (e) {
      setError(errorMessage(e));
    }
  }

  const connected = sessionId !== null;
  const ready = connected && cwd !== null;
  const conflict = transfers.find((t) => t.conflict);
  const visible = transfers.filter((t) => !t.pending);

  return (
    <aside className="files" aria-label="Remote files">
      <form className="files-path" onSubmit={goTo}>
        <button type="button" title="Up" aria-label="Up one folder" disabled={!ready || cwd === "/"} onClick={() => sessionId && cwd && void load(sessionId, parentOf(cwd))}>
          ↑
        </button>
        <button type="button" title="Home folder" aria-label="Home folder" disabled={!ready || !home} onClick={() => sessionId && home && void load(sessionId, home)}>
          ⌂
        </button>
        <input aria-label="Remote path" value={pathInput} onChange={(e) => setPathInput(e.target.value)} disabled={!connected} spellCheck={false} />
        <button type="button" title="Refresh" aria-label="Refresh" disabled={!ready} onClick={refresh}>
          ⟳
        </button>
      </form>

      <div className="files-actions">
        <button type="button" disabled={!ready} onClick={() => upload(false)}>
          Upload files
        </button>
        <button type="button" disabled={!ready} onClick={() => upload(true)}>
          Upload folder
        </button>
        <button type="button" disabled={!ready || selected.size === 0} onClick={() => download([...selected])}>
          Download{selected.size > 1 ? ` (${selected.size})` : ""}
        </button>
        <button type="button" disabled={!ready} onClick={() => setNewFolder((v) => (v === null ? "" : null))} aria-pressed={newFolder !== null}>
          New folder
        </button>
      </div>

      {newFolder !== null && (
        <form className="files-newfolder" onSubmit={(e) => void createFolder(e)}>
          <input aria-label="New folder name" value={newFolder} onChange={(e) => setNewFolder(e.target.value)} autoFocus placeholder="Folder name" />
          <button type="submit" className="primary" disabled={!newFolder.trim()}>
            Create
          </button>
        </form>
      )}

      {error && (
        <p className="files-error error" role="alert">
          {error}
        </p>
      )}

      <div className="files-list" aria-busy={loading}>
        {!connected ? (
          <p className="muted files-empty">Files are available while the session is connected.</p>
        ) : cwd === null ? (
          <p className="muted files-empty">Opening SFTP…</p>
        ) : entries.length === 0 && !loading ? (
          <p className="muted files-empty">This folder is empty.</p>
        ) : (
          <table>
            <thead>
              <tr>
                <th>Name</th>
                <th className="num">Size</th>
                <th>Modified</th>
              </tr>
            </thead>
            <tbody>
              {entries.map((e, i) => (
                <tr
                  key={e.path}
                  tabIndex={0}
                  aria-selected={selected.has(e.path)}
                  className={selected.has(e.path) ? "selected" : ""}
                  title={e.permissions ?? undefined}
                  onClick={(ev) => clickRow(ev, i)}
                  onDoubleClick={() => openEntry(e)}
                  onKeyDown={(ev) => {
                    if (ev.key === "Enter") openEntry(e);
                    else if (ev.key === " ") {
                      ev.preventDefault();
                      clickRow(ev as unknown as MouseEvent, i);
                    }
                  }}
                >
                  <td className="files-name">
                    <span className={`files-icon files-icon-${isDir(e) ? "dir" : e.kind}`} aria-hidden="true" />
                    {e.name}
                    {e.kind === "symlink" && <span className="muted"> →</span>}
                  </td>
                  <td className="num">{isDir(e) ? "" : formatSize(e.size)}</td>
                  <td className="muted">{e.modified ? new Date(e.modified * 1000).toLocaleString() : ""}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </div>

      {visible.length > 0 && (
        <div className="transfers">
          <div className="transfers-head">
            <span>Transfers</span>
            <button type="button" className="link" onClick={clearFinished}>
              Clear finished
            </button>
          </div>
          <ul>
            {visible.map((t) => (
              <TransferRow key={t.id} item={t} onCancel={() => cancelTransfer(t.id)} />
            ))}
          </ul>
        </div>
      )}

      {conflict?.conflict && (
        <ConflictDialog request={conflict.conflict} onAnswer={(d) => answerConflict(conflict.id, d)} />
      )}
    </aside>
  );
}

function TransferRow({ item, onCancel }: { item: TransferItem; onCancel: () => void }) {
  const { status, progress } = item;
  const ended = ENDED.has(status.state);
  let detail: string;
  switch (status.state) {
    case "scanning":
      detail = "Preparing…";
      break;
    case "running":
      detail = progress
        ? `${progress.filesDone}/${progress.filesTotal} files · ${formatSize(progress.bytesDone)} of ${formatSize(progress.bytesTotal)}`
        : `${plural(status.filesTotal, "file")} · ${formatSize(status.bytesTotal)}`;
      break;
    case "done":
      detail =
        `Done: ${plural(status.files, "file")}` +
        (status.skippedCount > 0 ? `, ${status.skippedCount} skipped (${status.skipped.join(", ")}${status.skippedCount > status.skipped.length ? ", …" : ""})` : "");
      break;
    case "cancelled":
      detail = "Cancelled";
      break;
    case "error":
      detail = status.message;
      break;
  }
  const total = progress?.bytesTotal ?? 0;
  return (
    <li className={`transfer transfer-${status.state}`}>
      <div className="transfer-line">
        <span className="transfer-label" title={item.label}>
          {item.label}
        </span>
        {!ended && (
          <button type="button" className="link" onClick={onCancel} aria-label={`Cancel ${item.label}`}>
            Cancel
          </button>
        )}
      </div>
      {status.state === "running" && (
        <progress value={total > 0 ? progress?.bytesDone : undefined} max={total > 0 ? total : undefined} />
      )}
      <div className="transfer-detail" title={progress?.current}>
        {detail}
        {status.state === "running" && progress?.current ? ` · ${progress.current}` : ""}
      </div>
    </li>
  );
}

function ConflictDialog({ request, onAnswer }: { request: ConflictRequest; onAnswer: (d: ConflictDecision) => void }) {
  return (
    <div className="overlay" role="dialog" aria-modal="true" aria-labelledby="conflict-title">
      <div className="dialog">
        <h3 id="conflict-title">File already exists</h3>
        <p>
          <code>{request.destination}</code> already exists
          {request.existingSize !== null ? ` (${formatSize(request.existingSize)})` : ""}. Replace it with the{" "}
          {formatSize(request.sourceSize)} file being transferred?
        </p>
        <div className="editor-foot conflict-actions">
          <button type="button" onClick={() => onAnswer("cancel")}>
            Cancel transfer
          </button>
          <span className="spacer" />
          <button type="button" onClick={() => onAnswer("skipAll")}>
            Skip all
          </button>
          <button type="button" onClick={() => onAnswer("overwriteAll")}>
            Replace all
          </button>
          <button type="button" autoFocus onClick={() => onAnswer("skip")}>
            Skip
          </button>
          <button type="button" className="danger" onClick={() => onAnswer("overwrite")}>
            Replace
          </button>
        </div>
      </div>
    </div>
  );
}
