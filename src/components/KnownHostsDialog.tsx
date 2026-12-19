import { useEffect, useMemo, useState } from "react";
import { useModalFocus } from "../lib/modalFocus";
import { errorMessage, ipc, type KnownHost } from "../lib/ipc";
import { ConfirmButton } from "./ConfirmButton";

/** Lists trusted SSH host keys. Removing one makes the next connection ask again, as on a first connect. */
export function KnownHostsDialog({ onClose }: { onClose: () => void }) {
  const trap = useModalFocus();
  const [hosts, setHosts] = useState<KnownHost[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [query, setQuery] = useState("");

  async function load() {
    try {
      setHosts(await ipc.listKnownHosts());
      setError(null);
    } catch (e) {
      setError(errorMessage(e));
    }
  }

  useEffect(() => {
    let live = true;
    ipc.listKnownHosts().then(
      (h) => live && setHosts(h),
      (e: unknown) => live && setError(errorMessage(e)),
    );
    return () => {
      live = false;
    };
  }, []);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  async function remove(h: KnownHost) {
    try {
      await ipc.removeKnownHost(h.host, h.port, h.fingerprint);
      await load();
    } catch (e) {
      setError(errorMessage(e));
    }
  }

  const shown = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!hosts || !q) return hosts;
    return hosts.filter((h) => `${h.host}:${h.port} ${h.keyType} ${h.fingerprint}`.toLowerCase().includes(q));
  }, [hosts, query]);

  return (
    <div className="overlay overlay-window" role="dialog" aria-modal="true" ref={trap} aria-labelledby="known-hosts-title">
      <div className="dialog known-hosts">
        <h3 id="known-hosts-title">Known hosts</h3>
        <p className="hint">
          Host keys you have trusted. Remove a key if a server was reinstalled on purpose; the next connection will
          show its new fingerprint for you to check.
        </p>
        <input
          type="search"
          placeholder="Filter by host or fingerprint…"
          aria-label="Filter known hosts"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          autoFocus
        />
        {error && (
          <p className="error" role="alert">
            {error}
          </p>
        )}
        <div className="known-hosts-list">
          {shown === null ? (
            <p className="muted">Loading…</p>
          ) : shown.length === 0 ? (
            <p className="muted">{hosts?.length ? "No matches." : "No trusted host keys yet."}</p>
          ) : (
            <table>
              <thead>
                <tr>
                  <th>Host</th>
                  <th>Key</th>
                  <th>Fingerprint</th>
                  <th>Trusted since</th>
                  <th />
                </tr>
              </thead>
              <tbody>
                {shown.map((h) => (
                  <tr key={`${h.host}:${h.port}:${h.fingerprint}`}>
                    <td>
                      {h.host}:{h.port}
                    </td>
                    <td>{h.keyType}</td>
                    <td>
                      <code>{h.fingerprint}</code>
                    </td>
                    <td>{new Date(h.addedAt * 1000).toLocaleDateString()}</td>
                    <td>
                      <ConfirmButton label="Remove" confirmLabel="Really remove?" onConfirm={() => void remove(h)} />
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </div>
        <div className="editor-foot">
          <button type="button" className="primary" onClick={onClose}>
            Close
          </button>
        </div>
      </div>
    </div>
  );
}
