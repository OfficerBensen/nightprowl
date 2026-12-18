import { useEffect, useMemo, useRef, useState } from "react";
import type { Snippet } from "../lib/ipc";
import { filterSnippets, useSnippets } from "../lib/snippets";

interface Props {
  /** Types the snippet into the session; with `run`, presses Enter after it. */
  onPick: (snippet: Snippet, run: boolean) => void;
  onManage: () => void;
  onClose: () => void;
}

/** The terminal's Snippets menu: filter as you type, Enter types the snippet, Ctrl+Enter runs it. */
export function SnippetPicker({ onPick, onManage, onClose }: Props) {
  const { list, error } = useSnippets();
  const [query, setQuery] = useState("");
  const [index, setIndex] = useState(0);
  const rootRef = useRef<HTMLDivElement>(null);
  const shown = useMemo(() => (list ? filterSnippets(list, query) : []), [list, query]);
  const current = Math.min(index, Math.max(shown.length - 1, 0));

  // A click anywhere else closes it.
  useEffect(() => {
    const onDown = (e: MouseEvent) => {
      if (rootRef.current && e.target instanceof Node && !rootRef.current.contains(e.target)) onClose();
    };
    window.addEventListener("mousedown", onDown);
    return () => window.removeEventListener("mousedown", onDown);
  }, [onClose]);

  useEffect(() => {
    rootRef.current?.querySelector(".snippet-item.selected")?.scrollIntoView({ block: "nearest" });
  }, [current]);

  function onKeyDown(e: React.KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      onClose();
    } else if (e.key === "ArrowDown") {
      e.preventDefault();
      setIndex(Math.min(current + 1, shown.length - 1));
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      setIndex(Math.max(current - 1, 0));
    } else if (e.key === "Enter") {
      e.preventDefault();
      const s = shown[current];
      if (s) onPick(s, e.ctrlKey || e.metaKey);
    }
  }

  return (
    <div className="snippet-picker" ref={rootRef} role="dialog" aria-label="Snippets" onKeyDown={onKeyDown}>
      <input
        type="search"
        placeholder="Find a snippet…"
        aria-label="Find a snippet"
        aria-controls="snippet-picker-list"
        value={query}
        onChange={(e) => {
          setQuery(e.target.value);
          setIndex(0);
        }}
        autoFocus
      />
      <ul id="snippet-picker-list" role="listbox" aria-label="Snippets">
        {list === null ? (
          <li className="muted">{error ?? "Loading…"}</li>
        ) : shown.length === 0 ? (
          <li className="muted">{list.length ? "No matches." : "No snippets yet. Add some with Manage snippets."}</li>
        ) : (
          shown.map((s, i) => (
            <li key={s.id} role="option" aria-selected={i === current}>
              <button
                type="button"
                className={`snippet-item ${i === current ? "selected" : ""}`}
                title={s.command}
                tabIndex={-1}
                onMouseEnter={() => setIndex(i)}
                onClick={() => onPick(s, false)}
              >
                <span>{s.name}</span>
                <code>{s.command.split("\n")[0]}</code>
              </button>
              <button type="button" className="snippet-run" tabIndex={-1} onClick={() => onPick(s, true)} title="Type it and press Enter">
                Run
              </button>
            </li>
          ))
        )}
      </ul>
      <div className="snippet-picker-foot">
        <span className="hint">Enter types it · Ctrl+Enter runs it</span>
        <button type="button" className="link" onClick={onManage}>
          Manage snippets…
        </button>
      </div>
    </div>
  );
}
