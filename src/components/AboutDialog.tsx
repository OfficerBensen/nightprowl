import { useEffect, useState } from "react";
import eyes from "../assets/eyes.png";
import { useModalFocus } from "../lib/modalFocus";
import { errorMessage, ipc, type AppInfo, type AvailableUpdate, type ProjectPage } from "../lib/ipc";

type Check =
  | { state: "idle" }
  | { state: "checking" }
  | { state: "up_to_date" }
  | { state: "failed"; message: string };

interface Props {
  info: AppInfo;
  /** A newer release already found, by the check at startup or an earlier one here. */
  update: AvailableUpdate | null;
  onUpdate: (update: AvailableUpdate | null) => void;
  onReportIssue: () => void;
  onClose: () => void;
}

/** The app's version, the update check and its startup setting, and the way to report an issue. */
export function AboutDialog({ info, update, onUpdate, onReportIssue, onClose }: Props) {
  const trap = useModalFocus();
  const [check, setCheck] = useState<Check>({ state: "idle" });
  /** null until the saved setting has loaded. */
  const [atStartup, setAtStartup] = useState<boolean | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    ipc.startupUpdateCheck().then(
      (on) => live && setAtStartup(on),
      (e: unknown) => live && setError(errorMessage(e)),
    );
    return () => {
      live = false;
    };
  }, []);

  async function checkNow() {
    setCheck({ state: "checking" });
    try {
      const result = await ipc.checkForUpdates();
      onUpdate(result.status === "available" ? result : null);
      setCheck({ state: result.status === "available" ? "idle" : "up_to_date" });
    } catch (e) {
      setCheck({ state: "failed", message: errorMessage(e) });
    }
  }

  function openPage(page: ProjectPage) {
    setError(null);
    ipc.openProjectPage(page).catch((e: unknown) => setError(errorMessage(e)));
  }

  function changeAtStartup(on: boolean) {
    setError(null);
    setAtStartup(on);
    ipc.setStartupUpdateCheck(on).catch((e: unknown) => {
      setAtStartup(!on);
      setError(errorMessage(e));
    });
  }

  const checking = check.state === "checking";

  return (
    <div
      className="overlay overlay-window"
      role="dialog"
      aria-modal="true"
      ref={trap}
      aria-labelledby="about-title"
      onKeyDown={(e) => {
        if (e.key === "Escape") onClose();
      }}
    >
      <div className="dialog about">
        <img src={eyes} alt="" />
        <div className="about-text">
          <h3 id="about-title">
            {info.name} {info.version}
          </h3>
          <p>Remote connections in tabs: SSH and SFTP with Modern, FIPS and Legacy crypto profiles, RDP, VNC, and CAC/PIV smart cards.</p>
          <p className="muted">
            Local only: no cloud sync, no telemetry. Passwords and passphrases are kept in the operating system's keyring, never
            in the app's database.
          </p>
          <p>
            Website:{" "}
            <button type="button" className="link accent" title="Open in your browser" onClick={() => openPage({ page: "website" })}>
              nightprowl.dev
            </button>
          </p>

          <section className="about-updates" aria-label="Updates">
            <div role="status">
              {checking ? (
                <p>Checking GitHub…</p>
              ) : check.state === "failed" ? (
                <p className="error">Could not check for updates: {check.message}.</p>
              ) : update ? (
                <p>
                  <strong>Nightprowl {update.version} is available.</strong> The release page has the installers and the Windows
                  portable zip.
                </p>
              ) : check.state === "up_to_date" ? (
                <p>You have the latest version.</p>
              ) : null}
            </div>
            {update && !checking && update.notes && (
              <div className="plain-text" role="region" aria-label={`Release notes for ${update.version}`} tabIndex={0}>
                {update.notes}
              </div>
            )}
            <div className="about-actions">
              {update && !checking && (
                <button type="button" onClick={() => openPage({ page: "release", version: update.version })}>
                  Open release page
                </button>
              )}
              <button type="button" aria-disabled={checking} onClick={() => !checking && void checkNow()}>
                {check.state === "failed" ? "Try again" : update ? "Check again" : "Check for updates"}
              </button>
              {check.state === "failed" && !update && (
                <button type="button" onClick={() => openPage({ page: "releases" })}>
                  Open releases page
                </button>
              )}
            </div>
            <label className="check">
              <input
                type="checkbox"
                checked={atStartup ?? false}
                disabled={atStartup === null}
                onChange={(e) => changeAtStartup(e.target.checked)}
              />
              <span>
                Check for updates when Nightprowl starts
                <span className="hint check-hint">
                  A check asks GitHub for the list of releases. It sends nothing about you, your connections or your version;
                  GitHub sees your IP address.
                </span>
              </span>
            </label>
          </section>

          {error && (
            <p className="error" role="alert">
              {error}
            </p>
          )}
          <div className="editor-foot">
            <button type="button" onClick={onReportIssue}>
              Report issue
            </button>
            <button type="button" className="primary" autoFocus onClick={onClose}>
              Close
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
