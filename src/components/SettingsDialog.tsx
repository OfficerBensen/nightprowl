import { useEffect, useState } from "react";
import { useModalFocus } from "../lib/modalFocus";
import { KnownHostsIcon, SmartCardIcon } from "./icons";
import { KnownHostsSettings } from "./KnownHostsSettings";
import { SmartCardSettings } from "./SmartCardSettings";

const SECTIONS = [
  { id: "known-hosts", label: "Known hosts", Icon: KnownHostsIcon, Panel: KnownHostsSettings },
  { id: "smart-cards", label: "Smart cards", Icon: SmartCardIcon, Panel: SmartCardSettings },
] as const;

/** Settings: a list of sections on the left, the chosen one on the right. */
export function SettingsDialog({ onClose }: { onClose: () => void }) {
  const trap = useModalFocus();
  const [index, setIndex] = useState(0);
  const { id, Panel } = SECTIONS[index] ?? SECTIONS[0];

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  /** The section list is one Tab stop; arrow keys, Home and End move through it. */
  function onSectionKey(e: React.KeyboardEvent<HTMLDivElement>) {
    let next: number;
    if (e.key === "ArrowDown") next = (index + 1) % SECTIONS.length;
    else if (e.key === "ArrowUp") next = (index - 1 + SECTIONS.length) % SECTIONS.length;
    else if (e.key === "Home") next = 0;
    else if (e.key === "End") next = SECTIONS.length - 1;
    else return;
    e.preventDefault();
    setIndex(next);
    e.currentTarget.querySelectorAll<HTMLElement>('[role="tab"]')[next]?.focus();
  }

  return (
    <div className="overlay overlay-window" role="dialog" aria-modal="true" ref={trap} aria-labelledby="settings-title">
      <div className="dialog settings">
        <h3 id="settings-title">Settings</h3>
        <div className="settings-body">
          <div className="settings-nav" role="tablist" aria-orientation="vertical" aria-label="Settings sections" onKeyDown={onSectionKey}>
            {SECTIONS.map((s, i) => (
              <button
                key={s.id}
                type="button"
                role="tab"
                id={`settings-tab-${s.id}`}
                aria-selected={i === index}
                aria-controls="settings-panel"
                tabIndex={i === index ? 0 : -1}
                onClick={() => setIndex(i)}
              >
                <s.Icon size={1.3} />
                {s.label}
              </button>
            ))}
          </div>
          <div className="settings-panel" id="settings-panel" role="tabpanel" aria-labelledby={`settings-tab-${id}`}>
            <Panel />
          </div>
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
