import { useEffect, useId, useState } from "react";
import { ipc } from "../lib/ipc";

interface Props {
  protocol: "serial" | "wsl";
  value: string;
  onChange: (value: string) => void;
}

const TEXT = {
  serial: {
    label: "Serial port",
    placeholder: "COM3 or /dev/ttyUSB0",
    found: "Found on this computer",
    none: "No serial port found on this computer. Plug in the adapter, or type the port's name.",
  },
  wsl: {
    label: "Distribution",
    placeholder: "Leave empty for the default one",
    found: "Installed",
    none: "No WSL distribution found. Install one with: wsl --install",
  },
};

/** The editor's field for a target on this computer: a serial port or a WSL distribution. Suggests the ones that are
 * there now, and takes any other, since an adapter may be unplugged while its connection is edited. */
export function LocalTargetInput({ protocol, value, onChange }: Props) {
  const listId = useId();
  /** null while looking. */
  const [found, setFound] = useState<string[] | null>(null);
  const text = TEXT[protocol];

  useEffect(() => {
    let current = true;
    (protocol === "serial" ? ipc.listSerialPorts() : ipc.listWslDistributions())
      .catch(() => [])
      .then((names) => {
        if (current) setFound(names);
      });
    return () => {
      current = false;
    };
  }, [protocol]);

  return (
    <label>
      {text.label}
      <input
        required={protocol === "serial"}
        maxLength={255}
        spellCheck={false}
        placeholder={text.placeholder}
        list={listId}
        value={value}
        onChange={(e) => onChange(e.target.value)}
      />
      <datalist id={listId}>
        {found?.map((name) => (
          <option key={name} value={name} />
        ))}
      </datalist>
      <span className="hint">
        {found === null ? "Looking…" : found.length > 0 ? `${text.found}: ${found.join(", ")}` : text.none}
      </span>
    </label>
  );
}
