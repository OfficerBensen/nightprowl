import { useState } from "react";
import { formatSize, plural } from "../lib/format";
import { ENDED, useTransferGroups, type TransferItem } from "../lib/transfers";
import { ChevronIcon } from "./icons";

/** The bar along the bottom of the window: every session's SFTP transfers in one list. */
export function TransfersDrawer() {
  const groups = useTransferGroups();
  const [open, setOpen] = useState(false);
  const total = groups.reduce((n, g) => n + g.items.length, 0);
  const running = groups.reduce((n, g) => n + g.items.filter((t) => !ENDED.has(t.status.state)).length, 0);

  // Open the bar when a transfer starts (the count grows), so its progress is visible.
  const [seen, setSeen] = useState(total);
  if (total !== seen) {
    setSeen(total);
    if (total > seen) setOpen(true);
  }

  const summary = running > 0 ? `(${running} running)` : total > 0 ? `(${total})` : "— none yet";

  return (
    <section className={`drawer ${open ? "open" : ""}`} aria-label="Transfers">
      <div className="drawer-head">
        <button type="button" className="drawer-toggle" aria-expanded={open} onClick={() => setOpen((o) => !o)}>
          <span>Transfers {summary}</span>
          <span className="spacer" />
          <ChevronIcon direction={open ? "down" : "up"} size={0.9} />
        </button>
        {open && total > running && (
          <button type="button" className="link" onClick={() => groups.forEach((g) => g.clearFinished())}>
            Clear finished
          </button>
        )}
      </div>
      {open && (
        <div className="drawer-body">
          {total === 0 ? (
            <p className="muted drawer-empty">Uploads and downloads from a session's Files panel show up here.</p>
          ) : (
            <ul>
              {groups.flatMap((g) =>
                g.items.map((t) => <TransferRow key={t.id} item={t} session={g.session} onCancel={() => g.cancel(t.id)} />),
              )}
            </ul>
          )}
        </div>
      )}
    </section>
  );
}

function TransferRow({ item, session, onCancel }: { item: TransferItem; session: string; onCancel: () => void }) {
  const { status, progress } = item;
  const ended = ENDED.has(status.state);
  let detail: string;
  switch (status.state) {
    case "scanning":
      detail = "Preparing…";
      break;
    case "running":
      detail = progress
        ? `${progress.filesDone}/${progress.filesTotal} files · ${formatSize(progress.bytesDone)} of ${formatSize(progress.bytesTotal)}`
        : `${plural(status.filesTotal, "file")} · ${formatSize(status.bytesTotal)}`;
      break;
    case "done":
      detail =
        `Done: ${plural(status.files, "file")}` +
        (status.skippedCount > 0
          ? `, ${status.skippedCount} skipped (${status.skipped.join(", ")}${status.skippedCount > status.skipped.length ? ", …" : ""})`
          : "");
      break;
    case "cancelled":
      detail = "Cancelled";
      break;
    case "error":
      detail = status.message;
      break;
  }
  const total = progress?.bytesTotal ?? 0;
  const pct = status.state === "done" ? 100 : total > 0 ? Math.min(100, ((progress?.bytesDone ?? 0) / total) * 100) : null;
  return (
    <li className={`xfer xfer-${status.state}`}>
      <div className="xfer-top">
        <span className="xfer-name" title={item.label}>
          {item.label}
        </span>
        <span className="muted xfer-session">{session}</span>
        <span className="spacer" />
        <span className={`xfer-state ${status.state}`}>{status.state}</span>
        {!ended && (
          <button type="button" onClick={onCancel} aria-label={`Cancel ${item.label}`}>
            Cancel
          </button>
        )}
      </div>
      {status.state !== "cancelled" && status.state !== "error" && (
        <div
          className={`bar ${pct === null ? "indeterminate" : ""}`}
          role="progressbar"
          aria-label={item.label}
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={pct === null ? undefined : Math.round(pct)}
        >
          <div style={pct === null ? undefined : { width: `${pct}%` }} />
        </div>
      )}
      <div className="xfer-detail" title={progress?.current}>
        {detail}
        {status.state === "running" && progress?.current ? ` · ${progress.current}` : ""}
      </div>
    </li>
  );
}
