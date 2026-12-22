import { useEffect, useMemo, useState } from "react";
import { errorMessage, ipc, type KnownHost } from "../lib/ipc";
import { ConfirmButton } from "./ConfirmButton";

/** Settings, Known hosts: lists trusted SSH host keys. Removing one makes the next connection ask again, as on a first connect. */
export function KnownHostsSettings() {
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
    <div className="known-hosts">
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
    </div>
  );
}
