import { useEffect, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { errorMessage, ipc, type Connection } from "../lib/ipc";
import { DesktopTab } from "./DesktopTab";

interface Props {
  sessionId: string;
  connectionId: string;
}

function closeWindow() {
  // Closing the window ends the session (lib.rs).
  void getCurrentWindow().close();
}

/** A popped-out RDP or VNC desktop filling its own window; resizing the window resizes the remote
 * desktop (when the server allows it; otherwise the picture is scaled down to fit). */
export function DesktopWindow({ sessionId, connectionId }: Props) {
  const [connection, setConnection] = useState<Connection | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    ipc
      .listConnections()
      .then((list) => {
        const c = list.find((x) => x.id === connectionId);
        if (c && (c.protocol === "rdp" || c.protocol === "vnc")) setConnection(c);
        else setError("This connection no longer exists. Close the window to end the session.");
      })
      .catch((e: unknown) => setError(errorMessage(e)));
  }, [connectionId]);

  return (
    <div className="desktop-window">
      {connection && (connection.protocol === "rdp" || connection.protocol === "vnc") ? (
        <DesktopTab
          protocol={connection.protocol}
          connection={connection}
          active
          attach={sessionId}
          inWindow
          onState={() => undefined}
          onClose={closeWindow}
        />
      ) : (
        <p className={error ? "error" : "muted"}>{error ?? "Opening…"}</p>
      )}
    </div>
  );
}
