import { useCallback, useEffect, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { errorMessage, ipc, type Connection, type SessionState } from "../lib/ipc";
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
 * desktop (when the server allows it; otherwise the picture is scaled down to fit). F11 or the
 * "Full screen" button toggles full screen, where the toolbar slides in from the top edge. */
export function DesktopWindow({ sessionId, connectionId }: Props) {
  const [connection, setConnection] = useState<Connection | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [fullscreen, setFullscreenState] = useState(false);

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

  const setFullscreen = useCallback((on: boolean) => {
    const win = getCurrentWindow();
    void win
      .setFullscreen(on)
      .then(() => win.isFullscreen())
      .then(setFullscreenState)
      .catch(() => undefined);
  }, []);

  const toggleFullscreen = useCallback(() => {
    void getCurrentWindow()
      .isFullscreen()
      .then((on) => setFullscreen(!on))
      .catch(() => undefined);
  }, [setFullscreen]);

  // Follow full screen changes made outside the app (the window manager, for one).
  useEffect(() => {
    const win = getCurrentWindow();
    let unlisten: (() => void) | undefined;
    let gone = false;
    void win
      .onResized(() => {
        void win.isFullscreen().then(setFullscreenState).catch(() => undefined);
      })
      .then((u) => {
        if (gone) u();
        else unlisten = u;
      });
    return () => {
      gone = true;
      unlisten?.();
    };
  }, []);

  // F11 toggles full screen and never reaches the remote desktop: a capture listener on the
  // window runs before the canvas's own key handlers. Its key-up is swallowed too, so the server
  // never sees a release without a press.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.code !== "F11") return;
      e.preventDefault();
      e.stopPropagation();
      if (e.type === "keydown" && !e.repeat) toggleFullscreen();
    };
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("keyup", onKey, true);
    return () => {
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("keyup", onKey, true);
    };
  }, [toggleFullscreen]);

  const onState = useCallback(
    (state: SessionState) => {
      // Once the session ends, leave full screen so the window's controls are in reach.
      if ((state === "closed" || state === "error") && fullscreen) setFullscreen(false);
    },
    [fullscreen, setFullscreen],
  );

  return (
    <div className={`desktop-window${fullscreen ? " desktop-window-fullscreen" : ""}`}>
      {connection && (connection.protocol === "rdp" || connection.protocol === "vnc") ? (
        <DesktopTab
          protocol={connection.protocol}
          connection={connection}
          active
          attach={sessionId}
          inWindow
          fullscreen={fullscreen}
          onToggleFullscreen={toggleFullscreen}
          onState={onState}
          onClose={closeWindow}
        />
      ) : (
        <p className={error ? "error" : "muted"}>{error ?? "Opening…"}</p>
      )}
    </div>
  );
}
