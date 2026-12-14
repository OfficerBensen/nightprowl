import { useEffect, useState } from "react";

interface Props {
  label: string;
  confirmLabel: string;
  onConfirm: () => void;
  className?: string;
}

/** Two-step button for destructive actions: first click arms it, second click runs it. */
export function ConfirmButton({ label, confirmLabel, onConfirm, className }: Props) {
  const [armed, setArmed] = useState(false);

  useEffect(() => {
    if (!armed) return;
    const t = window.setTimeout(() => setArmed(false), 4000);
    return () => window.clearTimeout(t);
  }, [armed]);

  return (
    <button
      type="button"
      className={`${className ?? ""} ${armed ? "danger" : ""}`}
      onClick={() => {
        if (armed) {
          setArmed(false);
          onConfirm();
        } else {
          setArmed(true);
        }
      }}
    >
      {armed ? confirmLabel : label}
    </button>
  );
}
