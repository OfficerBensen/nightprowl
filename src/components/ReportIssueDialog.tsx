import { useEffect, useState } from "react";
import { useModalFocus } from "../lib/modalFocus";
import { errorMessage, ipc, type IssueReport } from "../lib/ipc";

/** Shows exactly what a new GitHub issue will start with, then opens it in the browser for the user to finish. */
export function ReportIssueDialog({ onClose }: { onClose: () => void }) {
  const trap = useModalFocus();
  const [report, setReport] = useState<IssueReport | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    ipc.issueReport().then(
      (r) => live && setReport(r),
      (e: unknown) => live && setError(errorMessage(e)),
    );
    return () => {
      live = false;
    };
  }, []);

  async function openIssue() {
    try {
      await ipc.openProjectPage({ page: "new_issue" });
      onClose();
    } catch (e) {
      setError(errorMessage(e));
    }
  }

  return (
    <div
      className="overlay overlay-window"
      role="dialog"
      aria-modal="true"
      ref={trap}
      aria-labelledby="report-title"
      onKeyDown={(e) => {
        if (e.key === "Escape") onClose();
      }}
    >
      <div className="dialog report-issue">
        <h3 id="report-title">Report an issue</h3>
        <p>
          Opens a new issue on Nightprowl's GitHub page in your browser. You fill it in and submit it there with your own
          GitHub account; nothing is sent until you do.
        </p>
        <p className="hint" id="report-preview-label">
          The issue starts with this text. It includes the app version, operating system and CPU type, and nothing else
          from this computer:
        </p>
        <div className="plain-text" role="region" aria-labelledby="report-preview-label" tabIndex={0}>
          {report ? `${report.title.trim()}\n\n${report.body.trim()}` : "Loading…"}
        </div>
        <p className="hint">
          Others may be able to read issues. Leave out passwords, host names, user names and anything private from a session.
        </p>
        {error && (
          <p className="error" role="alert">
            {error}
          </p>
        )}
        <div className="editor-foot">
          <button type="button" onClick={onClose}>
            Cancel
          </button>
          <button type="button" className="primary" autoFocus onClick={() => void openIssue()}>
            Open in browser
          </button>
        </div>
      </div>
    </div>
  );
}
