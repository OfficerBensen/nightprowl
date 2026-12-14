import { useEffect, useState } from "react";
import { ipc, isAppError, type AppInfo } from "./lib/ipc";

export default function App() {
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    ipc
      .appInfo()
      .then(setInfo)
      .catch((e: unknown) => setError(isAppError(e) ? e.message : String(e)));
  }, []);

  return (
    <div className="shell">
      <aside className="sidebar">
        <h1 className="brand">Nightprowl</h1>
        <p className="muted">No saved connections yet.</p>
      </aside>
      <main className="workspace">
        <div className="tabbar" role="tablist" aria-label="Sessions" />
        <section className="empty">
          {error ? (
            <p className="error">Backend error: {error}</p>
          ) : (
            <p className="muted">{info ? `${info.name} ${info.version}` : "Connecting to backend…"}</p>
          )}
        </section>
      </main>
    </div>
  );
}
