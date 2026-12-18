import type { ReconnectCountdown } from "../lib/reconnect";

/** The strip under a session bar while an automatic reconnect counts down. */
export function ReconnectBar({
  countdown,
  onNow,
  onCancel,
}: {
  countdown: ReconnectCountdown;
  onNow: () => void;
  onCancel: () => void;
}) {
  return (
    <div className="session-reconnect" role="status">
      <span>
        {countdown.attempt === 1 ? "Connection lost. " : "Still unreachable. "}
        Reconnecting in {countdown.secondsLeft} s
        {countdown.total > 1 && ` (attempt ${countdown.attempt} of ${countdown.total})`}
      </span>
      <button type="button" onClick={onNow}>
        Reconnect now
      </button>
      <button type="button" onClick={onCancel} title="Stop reconnecting automatically (Esc)">
        Cancel
      </button>
    </div>
  );
}
