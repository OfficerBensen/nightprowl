import { useEffect, useState } from "react";
import { ipc, SHELL_LABELS, type LocalShell } from "../lib/ipc";

interface Props {
  value: LocalShell;
  onChange: (value: LocalShell) => void;
}

const ON_WINDOWS = navigator.userAgent.includes("Windows");
const OFFERED: LocalShell[] = ON_WINDOWS ? ["powershell", "pwsh", "cmd"] : ["default", "pwsh"];

/** The editor's choice of a shell on this computer. One that is missing here (not installed, or from another system's
 * export) stays selectable when the connection already uses it. */
export function LocalShellSelect({ value, onChange }: Props) {
  /** null while looking. */
  const [found, setFound] = useState<LocalShell[] | null>(null);

  useEffect(() => {
    let current = true;
    ipc
      .listLocalShells()
      .catch(() => [])
      .then((shells) => {
        if (current) setFound(shells);
      });
    return () => {
      current = false;
    };
  }, []);

  const missing = (s: LocalShell) => found !== null && !found.includes(s);
  const options = OFFERED.includes(value) ? OFFERED : [value, ...OFFERED];
  return (
    <label>
      Shell
      <select value={value} onChange={(e) => onChange(e.target.value as LocalShell)}>
        {options.map((s) => (
          <option key={s} value={s} disabled={missing(s) && s !== value}>
            {SHELL_LABELS[s]}
            {missing(s) ? " (not found)" : ""}
          </option>
        ))}
      </select>
      <span className="hint">Runs on this computer as you, with the same rights as Nightprowl.</span>
    </label>
  );
}
