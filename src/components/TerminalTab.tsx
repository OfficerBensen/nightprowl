import { useCallback, useEffect, useRef, useState } from "react";
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import { WebLinksAddon } from "@xterm/addon-web-links";
import "@xterm/xterm/css/xterm.css";
import {
  errorMessage,
  ipc,
  listenSession,
  type Connection,
  type HostKeyRequest,
  type NegotiatedAlgorithms,
  type SessionState,
  type SessionStatus,
} from "../lib/ipc";
import { fontSizeKey, getAppearance, stepFontSize, terminalTheme, useAppearance } from "../lib/appearance";
import { FilesPanel } from "./FilesPanel";
import { HostKeyDialog, SecretDialog, type SecretKind } from "./SessionDialogs";

interface Props {
  connection: Connection;
  active: boolean;
  onState: (state: SessionState) => void;
  /** Closes this tab (Enter after the session has ended). */
  onClose: () => void;
}

const STATE_TEXT: Record<SessionState, string> = {
  connecting: "Connecting…",
  hostKey: "Waiting for host key confirmation…",
  authenticating: "Authenticating…",
  connected: "Connected",
  closed: "Disconnected",
  error: "Error",
};

/** One SSH terminal, with an optional SFTP files panel beside it. Keeps its xterm instance while hidden so the
 * scrollback survives tab switches. */
export function TerminalTab({ connection, active, onState, onClose }: Props) {
  const hostRef = useRef<HTMLDivElement>(null);
  const termRef = useRef<Terminal | null>(null);
  const fitRef = useRef<FitAddon | null>(null);
  const sessionRef = useRef<{ id: string; unlisten: () => void } | null>(null);
  const connectedRef = useRef(false);
  /** True once the session has closed or failed: R reconnects, Enter closes the tab. */
  const endedRef = useRef(false);
  /** Bumped whenever a session is torn down, so an in-flight connect knows it is stale. */
  const genRef = useRef(0);
  const connRef = useRef(connection);
  const onStateRef = useRef(onState);
  const onCloseRef = useRef(onClose);

  const [status, setStatus] = useState<SessionStatus>({ state: "connecting" });
  const [algorithms, setAlgorithms] = useState<NegotiatedAlgorithms | null>(null);
  const [hostKey, setHostKey] = useState<HostKeyRequest | null>(null);
  const [secretPrompt, setSecretPrompt] = useState<{ kind: SecretKind; message: string | null } | null>(null);
  const [showInfo, setShowInfo] = useState(false);
  /** Set while connected; the files panel uses it. */
  const [sessionId, setSessionId] = useState<string | null>(null);
  const [showFiles, setShowFiles] = useState(connection.protocol === "sftp");
  const appearance = useAppearance();

  useEffect(() => {
    connRef.current = connection;
    onStateRef.current = onState;
    onCloseRef.current = onClose;
  });

  const endSession = useCallback(() => {
    genRef.current += 1;
    connectedRef.current = false;
    const s = sessionRef.current;
    sessionRef.current = null;
    if (s) {
      s.unlisten();
      void ipc.closeSession(s.id).catch(() => undefined);
    }
  }, []);

  const applyStatus = useCallback((s: SessionStatus) => {
    setStatus(s);
    onStateRef.current(s.state);
    connectedRef.current = s.state === "connected";
    endedRef.current = s.state === "closed" || s.state === "error";
    setSessionId(s.state === "connected" ? (sessionRef.current?.id ?? null) : null);
    if (s.state !== "hostKey") setHostKey(null);
    if (s.state === "connected") {
      setAlgorithms(s.algorithms);
      const term = termRef.current;
      const id = sessionRef.current?.id;
      if (term && id) {
        void ipc.sessionResize(id, term.cols, term.rows).catch(() => undefined);
        term.focus();
      }
    } else if (s.state === "error") {
      if (s.error.kind === "secret_required") setSecretPrompt({ kind: "password", message: null });
      else if (s.error.kind === "passphrase_required")
        setSecretPrompt({ kind: "passphrase", message: s.error.message });
      else if (s.error.kind === "pin_required" || s.error.kind === "pin_incorrect")
        setSecretPrompt({ kind: "pin", message: s.error.message });
      // A rejected password (saved or typed) is asked for again rather than retried as is.
      else if (s.error.kind === "auth_failed" && connRef.current.authMethod === "password")
        setSecretPrompt({
          kind: "password",
          message: `The server rejected the password for "${connRef.current.username}". Check it and try again.`,
        });
    }
    if (s.state === "closed" || s.state === "error") {
      termRef.current?.write(
        `\r\n\x1b[90m[${s.state === "closed" ? "disconnected" : "connection failed"}] ` +
          `Press R to reconnect or Enter to close this tab.\x1b[0m\r\n`,
      );
    }
  }, []);

  const connect = useCallback(
    async (secret: string | null) => {
      endSession();
      const gen = genRef.current;
      const term = termRef.current;
      if (!term) return;
      setSecretPrompt(null);
      setHostKey(null);
      setAlgorithms(null);
      applyStatus({ state: "connecting" });
      const id = crypto.randomUUID();
      const unlisten = await listenSession(id, {
        onData: (text) => termRef.current?.write(text),
        onStatus: (s) => {
          if (sessionRef.current?.id === id) applyStatus(s);
        },
        onHostKey: (req) => {
          if (sessionRef.current?.id === id) setHostKey(req);
        },
      });
      if (gen !== genRef.current) {
        unlisten();
        return;
      }
      sessionRef.current = { id, unlisten };
      try {
        await ipc.openSshSession(id, connRef.current.id, term.cols, term.rows, secret);
      } catch (e) {
        if (sessionRef.current?.id === id) applyStatus({ state: "error", error: { kind: "invalid", message: errorMessage(e) } });
      }
    },
    [applyStatus, endSession],
  );

  // Create the terminal once, then connect (or ask for the password first).
  useEffect(() => {
    const host = hostRef.current;
    if (!host) return;
    const look = getAppearance();
    const term = new Terminal({
      cursorBlink: look.settings.cursorBlink,
      cursorStyle: look.settings.cursorStyle,
      fontFamily: '"Cascadia Mono", Consolas, Menlo, "DejaVu Sans Mono", monospace',
      fontSize: look.settings.terminalFontSize,
      scrollback: 5000,
      theme: terminalTheme(look),
    });
    const fit = new FitAddon();
    term.loadAddon(fit);
    term.loadAddon(
      new WebLinksAddon((event, uri) => {
        // Ctrl/Cmd+click opens the link in the system browser.
        if (event.ctrlKey || event.metaKey) void ipc.openExternalUrl(uri).catch(() => undefined);
      }),
    );
    term.attachCustomKeyEventHandler((ev) => {
      if (ev.type !== "keydown") return true;
      // Ctrl +/-/0: terminal text size (the window's own handler skips events from a terminal).
      const step = fontSizeKey(ev);
      if (step !== null) {
        ev.preventDefault();
        stepFontSize("terminal", step);
        return false;
      }
      if (!ev.ctrlKey || !ev.shiftKey) return true;
      if (ev.code === "KeyC") {
        if (term.hasSelection()) void navigator.clipboard.writeText(term.getSelection()).catch(() => undefined);
        return false;
      }
      if (ev.code === "KeyV") {
        void navigator.clipboard
          .readText()
          .then((text) => term.paste(text))
          .catch(() => undefined);
        return false;
      }
      return true;
    });
    term.open(host);
    fit.fit();
    termRef.current = term;
    fitRef.current = fit;

    const dataSub = term.onData((data) => {
      const s = sessionRef.current;
      if (s && connectedRef.current) {
        void ipc.sessionInput(s.id, data).catch(() => undefined);
      } else if (endedRef.current) {
        if (data === "r" || data === "R") {
          endedRef.current = false;
          void connect(null);
        } else if (data === "\r") {
          endedRef.current = false;
          onCloseRef.current();
        }
      }
    });
    const resizeSub = term.onResize(({ cols, rows }) => {
      const s = sessionRef.current;
      if (s && connectedRef.current) void ipc.sessionResize(s.id, cols, rows).catch(() => undefined);
    });
    const observer = new ResizeObserver(() => {
      if (host.offsetParent !== null) fit.fit();
    });
    observer.observe(host);

    const c = connRef.current;
    if (c.authMethod === "password" && !c.hasSecret) {
      setSecretPrompt({ kind: "password", message: null });
    } else {
      void connect(null);
    }

    return () => {
      endSession();
      observer.disconnect();
      dataSub.dispose();
      resizeSub.dispose();
      term.dispose();
      termRef.current = null;
      fitRef.current = null;
    };
  }, [connect, endSession]);

  // Follow appearance changes; a new font size changes the grid, which the resize handler sends to the server.
  useEffect(() => {
    const term = termRef.current;
    if (!term) return;
    const { settings } = appearance;
    term.options.theme = terminalTheme(appearance);
    term.options.cursorStyle = settings.cursorStyle;
    term.options.cursorBlink = settings.cursorBlink;
    if (term.options.fontSize !== settings.terminalFontSize) {
      term.options.fontSize = settings.terminalFontSize;
      if (hostRef.current?.offsetParent !== null) fitRef.current?.fit();
    }
  }, [appearance]);

  // Refit and focus when the tab is shown.
  useEffect(() => {
    if (!active) return;
    const raf = requestAnimationFrame(() => {
      fitRef.current?.fit();
      termRef.current?.focus();
    });
    return () => cancelAnimationFrame(raf);
  }, [active]);

  function disconnect() {
    endSession();
    setHostKey(null);
    applyStatus({ state: "closed", exitStatus: null });
  }

  function answerHostKey(accept: boolean) {
    const s = sessionRef.current;
    setHostKey(null);
    if (s) void ipc.answerHostKey(s.id, accept).catch(() => undefined);
  }

  const busy = status.state === "connecting" || status.state === "hostKey" || status.state === "authenticating";
  const ended = status.state === "closed" || status.state === "error";

  return (
    <div className="session" hidden={!active}>
      <div className="session-bar">
        <span className={`dot dot-${status.state}`} aria-hidden="true" />
        <span className="session-target">
          {connection.username ? `${connection.username}@` : ""}
          {connection.host}:{connection.port}
        </span>
        {connection.cryptoProfile === "legacy" && (
          <span
            className="badge badge-warn"
            title="This connection uses the Legacy crypto profile, which allows weak algorithms"
          >
            Legacy
          </span>
        )}
        <span className="muted">
          {status.state === "error"
            ? status.error.message
            : status.state === "closed" && status.exitStatus !== null
              ? `Disconnected (exit status ${status.exitStatus})`
              : STATE_TEXT[status.state]}
        </span>
        <span className="spacer" />
        <button type="button" onClick={() => setShowFiles((v) => !v)} aria-pressed={showFiles}>
          Files
        </button>
        <button type="button" onClick={() => setShowInfo((v) => !v)} aria-pressed={showInfo} disabled={!algorithms}>
          Info
        </button>
        {ended ? (
          <button type="button" onClick={() => void connect(null)}>
            Reconnect
          </button>
        ) : (
          <button type="button" onClick={disconnect}>
            {busy ? "Cancel" : "Disconnect"}
          </button>
        )}
      </div>

      {algorithms && algorithms.legacy.length > 0 && (
        <p className="session-warning" role="alert">
          Weak algorithms in use: {algorithms.legacy.join(", ")}. The server does not support the Modern profile.
        </p>
      )}

      {showInfo && algorithms && (
        <dl className="session-info">
          <dt>Profile</dt>
          <dd>{PROFILE_NAMES[algorithms.profile]}</dd>
          <dt>Key exchange</dt>
          <dd>
            {algorithms.kex}
            {algorithms.strictKex ? " (strict KEX)" : <span className="warn-text"> (strict KEX not supported by server)</span>}
          </dd>
          <dt>Host key</dt>
          <dd>
            {algorithms.hostKey}
            {algorithms.hostKeyFingerprint && <> {algorithms.hostKeyFingerprint}</>}
          </dd>
          <dt>Cipher</dt>
          <dd>
            {algorithms.cipherClientToServer === algorithms.cipherServerToClient
              ? algorithms.cipherClientToServer
              : `${algorithms.cipherClientToServer} / ${algorithms.cipherServerToClient}`}
          </dd>
          {!AEAD.has(algorithms.cipherClientToServer) && (
            <>
              <dt>MAC</dt>
              <dd>{algorithms.macClientToServer}</dd>
            </>
          )}
        </dl>
      )}

      <div className="session-body">
        <div className="terminal-wrap">
          <div className="terminal-host" ref={hostRef} />

          {hostKey && (
            <HostKeyDialog key={`${hostKey.status}:${hostKey.fingerprint}`} request={hostKey} onAnswer={answerHostKey} />
          )}
          {secretPrompt && (
            <SecretDialog
              kind={secretPrompt.kind}
              message={secretPrompt.message}
              onSubmit={(secret) => void connect(secret)}
              onCancel={() => {
                setSecretPrompt(null);
                disconnect();
              }}
            />
          )}
        </div>
        {showFiles && <FilesPanel sessionId={sessionId} label={connection.name} />}
      </div>
    </div>
  );
}

const PROFILE_NAMES: Record<NegotiatedAlgorithms["profile"], string> = {
  modern: "Modern",
  fips: "FIPS",
  legacy: "Legacy",
};

/** Ciphers with built-in integrity; the MAC is shown only for the others. */
const AEAD = new Set(["chacha20-poly1305@openssh.com", "aes256-gcm@openssh.com", "aes128-gcm@openssh.com"]);
