import { useEffect, useState, type FormEvent } from "react";
import { useModalFocus } from "../lib/modalFocus";
import { errorMessage, ipc, type CardStatus } from "../lib/ipc";

/** Shows the PKCS#11 module and inserted cards, lets you choose the module, and locks every card. */
export function SmartCardDialog({ onClose }: { onClose: () => void }) {
  const trap = useModalFocus();
  const [status, setStatus] = useState<CardStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [path, setPath] = useState("");
  const [busy, setBusy] = useState(false);

  function show(s: CardStatus) {
    setStatus(s);
    setPath(s.moduleConfigured ? (s.modulePath ?? "") : "");
    setError(null);
  }

  async function load() {
    show(await ipc.smartCardStatus());
  }

  useEffect(() => {
    let live = true;
    ipc.smartCardStatus().then(
      (s) => {
        if (!live) return;
        setStatus(s);
        setPath(s.moduleConfigured ? (s.modulePath ?? "") : "");
      },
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

  async function run(action: () => Promise<unknown>) {
    setBusy(true);
    try {
      await action();
      await load();
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  function saveModule(e: FormEvent) {
    e.preventDefault();
    const p = path.trim();
    void run(() => ipc.setPkcs11Module(p || null));
  }

  return (
    <div className="overlay overlay-window" role="dialog" aria-modal="true" ref={trap} aria-labelledby="smart-cards-title">
      <div className="dialog known-hosts">
        <h3 id="smart-cards-title">Smart cards</h3>
        <p className="hint">
          SSH signs in with the PIV Authentication key on your card through its PKCS#11 module; the key never leaves the
          card. A card stays unlocked until it is removed or you lock it here.
        </p>
        <form className="module-row" onSubmit={saveModule}>
          <label>
            PKCS#11 module
            <input
              type="text"
              spellCheck={false}
              placeholder={
                status && !status.moduleConfigured && status.modulePath
                  ? `Detected: ${status.modulePath}`
                  : "Absolute path, e.g. C:\\Program Files\\OpenSC Project\\OpenSC\\pkcs11\\opensc-pkcs11.dll"
              }
              value={path}
              onChange={(e) => setPath(e.target.value)}
            />
          </label>
          <button type="submit" disabled={busy}>
            {path.trim() ? "Use this module" : "Auto-detect"}
          </button>
        </form>
        <p className="hint">
          Leave empty to detect OpenSC or ActivClient. Only choose a library you trust: the app loads and runs it.
        </p>
        {error && (
          <p className="error" role="alert">
            {error}
          </p>
        )}
        {status?.error && <p className="muted">{status.error}</p>}
        <div className="known-hosts-list">
          {status === null ? (
            <p className="muted">Loading…</p>
          ) : status.tokens.length === 0 ? (
            <p className="muted">{status.modulePath ? "No card inserted." : "No PKCS#11 module found."}</p>
          ) : (
            <table>
              <thead>
                <tr>
                  <th>Card</th>
                  <th>Model</th>
                  <th>Serial</th>
                  <th>State</th>
                </tr>
              </thead>
              <tbody>
                {status.tokens.map((t) => (
                  <tr key={t.serial}>
                    <td>{t.label}</td>
                    <td>{[t.manufacturer, t.model].filter(Boolean).join(" ")}</td>
                    <td>
                      <code>{t.serial}</code>
                    </td>
                    <td>{t.unlocked ? "Unlocked" : "Locked"}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </div>
        <div className="editor-foot">
          <button type="button" disabled={busy} onClick={() => void run(load)}>
            Refresh
          </button>
          <button
            type="button"
            disabled={busy || !status?.tokens.some((t) => t.unlocked)}
            onClick={() => void run(ipc.lockSmartCards)}
          >
            Lock smart cards
          </button>
          <button type="button" className="primary" onClick={onClose}>
            Close
          </button>
        </div>
      </div>
    </div>
  );
}
