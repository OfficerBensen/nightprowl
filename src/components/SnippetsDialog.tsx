import { useEffect, useMemo, useState } from "react";
import { useModalFocus } from "../lib/modalFocus";
import { errorMessage, type Snippet } from "../lib/ipc";
import { deleteSnippet, filterSnippets, saveSnippet, useSnippets } from "../lib/snippets";
import { ConfirmButton } from "./ConfirmButton";

interface Draft {
  id: string | null;
  name: string;
  command: string;
}

const EMPTY: Draft = { id: null, name: "", command: "" };

/** Add, edit and delete saved command snippets. Terminals offer them from their Snippets menu. */
export function SnippetsDialog({ onClose }: { onClose: () => void }) {
  const trap = useModalFocus();
  const { list, error: loadError } = useSnippets();
  const [query, setQuery] = useState("");
  const [draft, setDraft] = useState<Draft>(EMPTY);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  const shown = useMemo(() => (list ? filterSnippets(list, query) : null), [list, query]);
  const original = draft.id ? list?.find((s) => s.id === draft.id) : undefined;
  const dirty = original ? original.name !== draft.name || original.command !== draft.command : draft.name !== "" || draft.command !== "";

  function edit(s: Snippet | null) {
    setError(null);
    setDraft(s ? { id: s.id, name: s.name, command: s.command } : EMPTY);
  }

  async function save(e: React.FormEvent) {
    e.preventDefault();
    setSaving(true);
    setError(null);
    try {
      const saved = await saveSnippet(draft.id, { name: draft.name, command: draft.command });
      setDraft({ id: saved.id, name: saved.name, command: saved.command });
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setSaving(false);
    }
  }

  async function remove() {
    if (!draft.id) return;
    try {
      await deleteSnippet(draft.id);
      edit(null);
    } catch (err) {
      setError(errorMessage(err));
    }
  }

  return (
    <div className="overlay overlay-window" role="dialog" aria-modal="true" ref={trap} aria-labelledby="snippets-title">
      <div className="dialog snippets">
        <h3 id="snippets-title">Snippets</h3>
        <p className="hint">
          Commands you type often. In a terminal, open <strong>Snippets</strong> (or press Ctrl+Shift+S) to type one into
          the session, or to run it.
        </p>
        <div className="snippets-body">
          <div className="snippets-list">
            <input
              type="search"
              placeholder="Filter…"
              aria-label="Filter snippets"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
            />
            <button type="button" onClick={() => edit(null)} aria-pressed={draft.id === null}>
              New snippet
            </button>
            <ul>
              {shown === null ? (
                <li className="muted">{loadError ?? "Loading…"}</li>
              ) : shown.length === 0 ? (
                <li className="muted">{list?.length ? "No matches." : "No snippets yet."}</li>
              ) : (
                shown.map((s) => (
                  <li key={s.id}>
                    <button
                      type="button"
                      className={`snippet-item ${draft.id === s.id ? "selected" : ""}`}
                      onClick={() => edit(s)}
                      title={s.command}
                    >
                      <span>{s.name}</span>
                      <code>{s.command.split("\n")[0]}</code>
                    </button>
                  </li>
                ))
              )}
            </ul>
          </div>
          <form className="snippets-editor" onSubmit={(e) => void save(e)}>
            <label>
              Name
              <input
                value={draft.name}
                maxLength={100}
                onChange={(e) => setDraft({ ...draft, name: e.target.value })}
                placeholder="Disk usage"
                autoFocus
              />
            </label>
            <label>
              Command
              <textarea
                className="snippet-command"
                value={draft.command}
                rows={7}
                maxLength={8192}
                spellCheck={false}
                onChange={(e) => setDraft({ ...draft, command: e.target.value })}
                placeholder="df -h"
              />
            </label>
            <p className="hint">
              Several lines are typed as one paste. Snippets are saved as plain text in the app's database, so never put a
              password or key in one.
            </p>
            {error && (
              <p className="error" role="alert">
                {error}
              </p>
            )}
            <div className="editor-foot">
              {draft.id && <ConfirmButton label="Delete" confirmLabel="Really delete?" onConfirm={() => void remove()} />}
              <span className="spacer" />
              <button type="submit" className="primary" disabled={saving || !dirty || !draft.name.trim() || !draft.command.trim()}>
                {draft.id ? "Save" : "Add snippet"}
              </button>
            </div>
          </form>
        </div>
        <div className="editor-foot">
          <button type="button" onClick={onClose}>
            Close
          </button>
        </div>
      </div>
    </div>
  );
}
