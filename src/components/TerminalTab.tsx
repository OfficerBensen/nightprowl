import { useCallback, useEffect, useRef, useState } from "react";
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import { WebLinksAddon } from "@xterm/addon-web-links";
import "@xterm/xterm/css/xterm.css";
import {
  errorMessage,
  ipc,
  isLoopback,
  listenSession,
  type Connection,
  type ForwardStatus,
  type HostKeyRequest,
  type JumpHostInfo,
  type NegotiatedAlgorithms,
  type SecretRequest,
  type SessionState,
  type SessionStatus,
} from "../lib/ipc";
import { fontSizeKey, getAppearance, stepFontSize, terminalTheme, useAppearance } from "../lib/appearance";
import { broadcastInput, isBroadcasting, registerTerminal, setBroadcasting, stopBroadcasting, useBroadcast } from "../lib/broadcast";
import { fullTarget } from "../lib/connectionSearch";
import type { SplitDirection } from "../lib/layout";
import { useAutoReconnect } from "../lib/reconnect";
import { FilesPanel } from "./FilesPanel";
import { ReconnectBar } from "./ReconnectBar";
import { HostKeyDialog, JumpSecretDialog, SecretDialog, type SecretKind } from "./SessionDialogs";
import { SnippetPicker } from "./SnippetPicker";
import { SnippetsDialog } from "./SnippetsDialog";
import { CloseIcon } from "./icons";

interface Props {
  /** This terminal's id in the app (its pane), shared with the broadcast group. */
  tabId: string;
  connection: Connection;
  /** Its tab is the one shown. */
  active: boolean;
  /** Shown and the pane last used in its tab: it gets the keyboard. */
  focused: boolean;
  /** Its tab has other panes: show a close button for this one. */
  inSplit: boolean;
  onState: (state: SessionState) => void;
  /** Closes this pane, and its tab with it if it is the only one (Enter after the session has ended). */
  onClose: () => void;
  /** Opens another session of the same connection beside it ("row") or below it ("column"). */
  onSplit: (direction: SplitDirection) => void;
}

const STATE_TEXT: Record<SessionState, string> = {
  connecting: "Connecting…",
  hostKey: "Waiting for host key confirmation…",
  authenticating: "Authenticating…",
  connected: "Connected",
  closed: "Disconnected",
  error: "Error",
};

/** One terminal: SSH, with an optional SFTP files panel beside it, or Telnet, serial, WSL or a local shell. Keeps its xterm instance while hidden so the
 * scrollback survives tab switches. */
export function TerminalTab({ tabId, connection, active, focused, inSplit, onState, onClose, onSplit }: Props) {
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
  const onSplitRef = useRef(onSplit);
  const tabIdRef = useRef(tabId);
  /** Sends typed input the way the user meant it: to this session, or to the broadcast group. */
  const typeRef = useRef<(data: string) => void>(() => undefined);

  const [status, setStatus] = useState<SessionStatus>({ state: "connecting" });
  const [algorithms, setAlgorithms] = useState<NegotiatedAlgorithms | null>(null);
  const [hostKey, setHostKey] = useState<HostKeyRequest | null>(null);
  const [secretPrompt, setSecretPrompt] = useState<{ kind: SecretKind; message: string | null } | null>(null);
  /** A jump host on the way needs a secret; answered straight to the backend. */
  const [jumpSecret, setJumpSecret] = useState<SecretRequest | null>(null);
  const [jumpHosts, setJumpHosts] = useState<JumpHostInfo[]>([]);
  const [forwards, setForwards] = useState<ForwardStatus[]>([]);
  const [showInfo, setShowInfo] = useState(false);
  /** Set while connected; the files panel uses it. */
  const [sessionId, setSessionId] = useState<string | null>(null);
  const [showFiles, setShowFiles] = useState(connection.protocol === "sftp");
  const [showSnippets, setShowSnippets] = useState(false);
  const [manageSnippets, setManageSnippets] = useState(false);
  const broadcast = useBroadcast();
  const broadcasting = broadcast.has(tabId);
  const appearance = useAppearance();
  const connectRef = useRef<(secret: string | null) => Promise<void>>(async () => undefined);
  const {
    countdown,
    onStatus: reconnectOnStatus,
    cancel: cancelReconnect,
    now: reconnectNow,
  } = useAutoReconnect(() => void connectRef.current(null));

  useEffect(() => {
    connRef.current = connection;
    onStateRef.current = onState;
    onCloseRef.current = onClose;
    onSplitRef.current = onSplit;
    tabIdRef.current = tabId;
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
    if (s.state === "connected" || s.state === "closed" || s.state === "error") setJumpSecret(null);
    if (s.state === "connected") {
      setAlgorithms(s.algorithms);
      setJumpHosts(s.jumpHosts ?? []);
      setForwards(s.forwards ?? []);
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
    const reconnect = reconnectOnStatus(s);
    if (reconnect === "start") {
      termRef.current?.write(
        "\r\n\x1b[90m[connection lost] Reconnecting automatically. " +
          "Press R to reconnect now, Esc to stop, or Enter to close this tab.\x1b[0m\r\n",
      );
    } else if (reconnect === "retry" && s.state === "error") {
      termRef.current?.write(`\x1b[90m[still unreachable: ${s.error.message}] Trying again.\x1b[0m\r\n`);
    } else if (s.state === "closed" || s.state === "error") {
      termRef.current?.write(
        `\r\n\x1b[90m[${s.state === "closed" ? "disconnected" : "connection failed"}] ` +
          `Press R to reconnect or Enter to close this tab.\x1b[0m\r\n`,
      );
    }
  }, [reconnectOnStatus]);

  const connect = useCallback(
    async (secret: string | null) => {
      endSession();
      const gen = genRef.current;
      const term = termRef.current;
      if (!term) return;
      setSecretPrompt(null);
      setHostKey(null);
      setJumpSecret(null);
      setAlgorithms(null);
      setJumpHosts([]);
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
        onSecret: (req) => {
          if (sessionRef.current?.id === id) setJumpSecret(req);
        },
      });
      if (gen !== genRef.current) {
        unlisten();
        return;
      }
      sessionRef.current = { id, unlisten };
      try {
        const c = connRef.current;
        if (c.protocol === "ssh" || c.protocol === "sftp") await ipc.openSshSession(id, c.id, term.cols, term.rows, secret);
        else await ipc.openTerminalSession(id, c.id, term.cols, term.rows);
      } catch (e) {
        if (sessionRef.current?.id === id) applyStatus({ state: "error", error: { kind: "invalid", message: errorMessage(e) } });
      }
    },
    [applyStatus, endSession],
  );

  useEffect(() => {
    connectRef.current = connect;
  }, [connect]);

  /** A reconnect the user asked for: it starts its own count of automatic attempts. */
  const reconnectByHand = useCallback(() => {
    cancelReconnect();
    void connect(null);
  }, [cancelReconnect, connect]);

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
      // Alt+Shift+Plus / Alt+Shift+Minus: split this pane beside / below.
      if (ev.altKey && ev.shiftKey && !ev.ctrlKey && (ev.code === "Equal" || ev.code === "Minus")) {
        ev.preventDefault();
        if (connRef.current.protocol !== "serial") onSplitRef.current(ev.code === "Equal" ? "row" : "column");
        return false;
      }
      if (!ev.ctrlKey || !ev.shiftKey) return true;
      if (ev.code === "KeyS") {
        ev.preventDefault();
        if (connectedRef.current) setShowSnippets(true);
        return false;
      }
      if (ev.code === "KeyB") {
        ev.preventDefault();
        setBroadcasting(tabIdRef.current, !isBroadcasting(tabIdRef.current));
        return false;
      }
      // Ctrl+Shift+K is Quick connect (the app handles it); plain Ctrl+K stays the shell's.
      if (ev.code === "KeyK") return false;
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

    /** Input to this session only; nothing while it is not connected. */
    const sendOwn = (data: string) => {
      const s = sessionRef.current;
      if (s && connectedRef.current) void ipc.sessionInput(s.id, data).catch(() => undefined);
    };
    const unregister = registerTerminal(tabIdRef.current, sendOwn);
    const typed = (data: string) => {
      if (sessionRef.current && connectedRef.current) {
        // Broadcast only from a connected terminal, so R or Enter on an ended one stays local.
        if (isBroadcasting(tabIdRef.current)) broadcastInput(data);
        else sendOwn(data);
      } else if (endedRef.current) {
        if (data === "r" || data === "R") {
          endedRef.current = false;
          reconnectByHand();
        } else if (data === "\x1b") {
          if (cancelReconnect())
            term.write("\x1b[90m[stopped reconnecting] Press R to reconnect or Enter to close this tab.\x1b[0m\r\n");
        } else if (data === "\r") {
          endedRef.current = false;
          cancelReconnect();
          onCloseRef.current();
        }
      }
    };
    typeRef.current = typed;
    const dataSub = term.onData(typed);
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
      unregister();
      typeRef.current = () => undefined;
      observer.disconnect();
      dataSub.dispose();
      resizeSub.dispose();
      term.dispose();
      termRef.current = null;
      fitRef.current = null;
    };
  }, [cancelReconnect, connect, endSession, reconnectByHand]);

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

  // Refit when the tab is shown, and take the keyboard when this pane is the one in use.
  useEffect(() => {
    if (!active) return;
    const raf = requestAnimationFrame(() => {
      fitRef.current?.fit();
      if (focused) termRef.current?.focus();
    });
    return () => cancelAnimationFrame(raf);
  }, [active, focused]);

  /** Types a snippet as one paste (so a shell with bracketed paste runs nothing early), then Enter if asked. Goes
   * wherever typing goes, so a broadcasting terminal sends it to the whole group. */
  function pickSnippet(command: string, run: boolean) {
    setShowSnippets(false);
    const term = termRef.current;
    if (!term || !connectedRef.current) return;
    term.paste(command);
    if (run) typeRef.current("\r");
    term.focus();
  }

  function disconnect() {
    endSession();
    setHostKey(null);
    applyStatus({ state: "closed", exitStatus: null });
  }

  /** Sends a jump host's secret (or null to cancel) to the backend; nothing keeps it here. */
  function answerJumpSecret(secret: string | null) {
    const s = sessionRef.current;
    setJumpSecret(null);
    if (s) void ipc.answerSecret(s.id, secret).catch(() => undefined);
  }

  function answerHostKey(accept: boolean) {
    const s = sessionRef.current;
    setHostKey(null);
    if (s) void ipc.answerHostKey(s.id, accept).catch(() => undefined);
  }

  const busy = status.state === "connecting" || status.state === "hostKey" || status.state === "authenticating";
  const ended = status.state === "closed" || status.state === "error";
  const { protocol } = connection;
  const isSsh = protocol === "ssh" || protocol === "sftp";
  // A serial port can be open only once.
  const canSplit = protocol !== "serial";
  const noSplit = "A serial port can be open in one terminal only";

  /** Sends a break, which network gear takes as the way into its boot loader. */
  function sendBreak() {
    const s = sessionRef.current;
    if (s && connectedRef.current) void ipc.sessionBreak(s.id).catch(() => undefined);
    termRef.current?.focus();
  }

  return (
    <div className={`session ${inSplit && focused ? "session-focused" : ""}`} hidden={!active}>
      <div className="session-bar">
        <span className={`dot dot-${status.state}`} aria-hidden="true" />
        <span className="session-target">{fullTarget(connection)}</span>
        {protocol === "telnet" && !(connection.jumpHostId && isLoopback(connection.host)) && (
          <span
            className="badge badge-warn badge-plain"
            title={
              connection.jumpHostId
                ? `Telnet inside SSH: the stretch from the SSH server to ${connection.host} is not encrypted`
                : "Telnet is not encrypted: anyone on the network path can read what you type, passwords included"
            }
          >
            {connection.jumpHostId ? "Partly encrypted" : "Not encrypted"}
          </span>
        )}
        {isSsh && connection.cryptoProfile === "legacy" && (
          <span
            className="badge badge-warn"
            title="This connection uses the Legacy crypto profile, which allows weak algorithms"
          >
            Legacy
          </span>
        )}
        {connection.jumpHostId && (
          <span
            className="badge"
            title={
              jumpHosts.length > 0
                ? `Through ${jumpHosts.map((j) => `${j.name} (${j.host}:${j.port})`).join(", then ")}`
                : protocol === "telnet"
                  ? "Connects through an SSH tunnel"
                  : "Connects through a jump host"
            }
          >
            {jumpHosts.length > 0 ? `via ${jumpHosts.map((j) => j.name).join(" → ")}` : protocol === "telnet" ? "SSH tunnel" : "Jump host"}
          </span>
        )}
        {forwards.length > 0 && <ForwardsBadge forwards={forwards} />}
        <span className="muted">
          {status.state === "error"
            ? status.error.message
            : status.state === "closed" && status.exitStatus !== null
              ? `Disconnected (exit status ${status.exitStatus})`
              : STATE_TEXT[status.state]}
        </span>
        <span className="spacer" />
        <button
          type="button"
          onClick={() => setShowSnippets((v) => !v)}
          aria-pressed={showSnippets}
          aria-haspopup="dialog"
          disabled={status.state !== "connected"}
          title="Type a saved command (Ctrl+Shift+S)"
        >
          Snippets
        </button>
        <button
          type="button"
          onClick={() => setBroadcasting(tabId, !broadcasting)}
          aria-pressed={broadcasting}
          title="Send what you type here to every terminal with Broadcast on (Ctrl+Shift+B)"
        >
          Broadcast
        </button>
        {(protocol === "telnet" || protocol === "serial") && (
          <button
            type="button"
            onClick={sendBreak}
            disabled={status.state !== "connected"}
            title="Send a break signal; many routers and switches enter their boot loader on it"
          >
            Break
          </button>
        )}
        <span className="split-group">
          <button type="button" className="icon-btn" onClick={() => onSplit("row")} disabled={!canSplit} aria-label="Split right" title={canSplit ? "Split right: another session of this connection beside this one (Alt+Shift+Plus)" : noSplit}>
            <SplitIcon direction="row" />
          </button>
          <button type="button" className="icon-btn" onClick={() => onSplit("column")} disabled={!canSplit} aria-label="Split down" title={canSplit ? "Split down: another session of this connection below this one (Alt+Shift+Minus)" : noSplit}>
            <SplitIcon direction="column" />
          </button>
        </span>
        {isSsh && (
          <button type="button" onClick={() => setShowFiles((v) => !v)} aria-pressed={showFiles}>
            Files
          </button>
        )}
        {(isSsh || connection.jumpHostId) && (
          <button
            type="button"
            onClick={() => setShowInfo((v) => !v)}
            aria-pressed={showInfo}
            disabled={!algorithms && jumpHosts.length === 0}
          >
            Info
          </button>
        )}
        {ended ? (
          <button type="button" onClick={reconnectByHand}>
            Reconnect
          </button>
        ) : (
          <button type="button" onClick={disconnect}>
            {busy ? "Cancel" : "Disconnect"}
          </button>
        )}
        {inSplit && (
          <button type="button" className="icon-btn pane-close" onClick={onClose} aria-label={`Close this pane (${connection.name})`} title="Close this pane">
            <CloseIcon size={1} />
          </button>
        )}
      </div>
      {showSnippets && (
        <SnippetPicker
          onPick={(s, run) => pickSnippet(s.command, run)}
          onManage={() => {
            setShowSnippets(false);
            setManageSnippets(true);
          }}
          onClose={() => {
            setShowSnippets(false);
            termRef.current?.focus();
          }}
        />
      )}
      {manageSnippets && (
        <SnippetsDialog
          onClose={() => {
            setManageSnippets(false);
            termRef.current?.focus();
          }}
        />
      )}
      {broadcasting && (
        <div className="session-broadcast" role="status">
          <span>
            Broadcasting: what you type goes to {broadcast.size === 1 ? "this terminal only, until another one turns Broadcast on" : `all ${broadcast.size} terminals with Broadcast on`}.
          </span>
          <button type="button" onClick={() => setBroadcasting(tabId, false)}>
            Stop here
          </button>
          {broadcast.size > 1 && (
            <button type="button" onClick={stopBroadcasting}>
              Stop all
            </button>
          )}
        </div>
      )}

      {countdown && (
        <ReconnectBar
          countdown={countdown}
          onNow={reconnectNow}
          onCancel={() => {
            cancelReconnect();
            termRef.current?.focus();
          }}
        />
      )}
      {algorithms && algorithms.legacy.length > 0 && (
        <p className="session-warning" role="alert">
          Weak algorithms in use: {algorithms.legacy.join(", ")}. The server does not support the Modern profile.
        </p>
      )}
      {jumpHosts
        .filter((j) => j.algorithms && j.algorithms.legacy.length > 0)
        .map((j) => (
          <p key={j.name} className="session-warning" role="alert">
            Weak algorithms in use on jump host {j.name}: {j.algorithms?.legacy.join(", ")}.
          </p>
        ))}

      {showInfo && (algorithms || jumpHosts.length > 0) && (
        <dl className="session-info">
          {jumpHosts.map((j, i) => (
            <AlgorithmRows
              key={`${i}:${j.name}`}
              heading={`Jump host ${i + 1}: ${j.name} (${j.host}:${j.port})`}
              algorithms={j.algorithms}
            />
          ))}
          {algorithms && (
            <AlgorithmRows
              heading={jumpHosts.length > 0 ? `${connection.name} (${connection.host}:${connection.port})` : null}
              algorithms={algorithms}
            />
          )}
          {forwards.length > 0 && (
            <>
              <dt className="session-info-heading">Port forwards</dt>
              {forwards.map((f, i) => (
                <ForwardRow key={i} forward={f} />
              ))}
            </>
          )}
        </dl>
      )}

      <div className="session-body">
        <div className={`terminal-wrap ${broadcasting ? "terminal-broadcast" : ""}`}>
          <div className="terminal-host" ref={hostRef} />

          {hostKey && (
            <HostKeyDialog key={`${hostKey.status}:${hostKey.fingerprint}`} request={hostKey} onAnswer={answerHostKey} />
          )}
          {jumpSecret && <JumpSecretDialog request={jumpSecret} onAnswer={answerJumpSecret} />}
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

function SplitIcon({ direction }: { direction: SplitDirection }) {
  return (
    <svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true">
      <rect x="1.5" y="2.5" width="13" height="11" rx="1.5" fill="none" stroke="currentColor" strokeWidth="1.2" />
      {direction === "row" ? (
        <path d="M8 2.5v11" stroke="currentColor" strokeWidth="1.2" />
      ) : (
        <path d="M1.5 8h13" stroke="currentColor" strokeWidth="1.2" />
      )}
    </svg>
  );
}

const FORWARD_NAMES: Record<ForwardStatus["kind"], string> = {
  local: "Local",
  remote: "Remote",
  dynamic: "SOCKS",
};

/** "127.0.0.1:8080 → db:5432 (from the server)", saying which side each end is on. */
function forwardRoute(f: ForwardStatus): string {
  switch (f.kind) {
    case "local":
      return `${f.listen} → ${f.target} (from the server)`;
    case "remote":
      return `${f.listen} on the server → ${f.target} (from here)`;
    case "dynamic":
      return `${f.listen} (SOCKS5, out from the server)`;
  }
}

/** The tab bar's summary of the session's port forwards. */
function ForwardsBadge({ forwards }: { forwards: ForwardStatus[] }) {
  const failed = forwards.filter((f) => f.error).length;
  const title = forwards
    .map((f) => `${FORWARD_NAMES[f.kind]} ${forwardRoute(f)}${f.error ? `: off, ${f.error}` : ""}`)
    .join("\n");
  return (
    <span className={failed > 0 ? "badge badge-warn" : "badge"} title={title}>
      {failed > 0
        ? `${failed} of ${forwards.length} forward${forwards.length === 1 ? "" : "s"} off`
        : `${forwards.length} forward${forwards.length === 1 ? "" : "s"}`}
    </span>
  );
}

/** One port forward in the info panel. */
function ForwardRow({ forward: f }: { forward: ForwardStatus }) {
  return (
    <>
      <dt>{FORWARD_NAMES[f.kind]}</dt>
      <dd>
        {forwardRoute(f)}
        {f.error && <span className="warn-text"> off: {f.error}</span>}
      </dd>
    </>
  );
}

/** One SSH hop's negotiated algorithms in the info panel. */
function AlgorithmRows({ heading, algorithms }: { heading: string | null; algorithms: NegotiatedAlgorithms | null }) {
  return (
    <>
      {heading && <dt className="session-info-heading">{heading}</dt>}
      {algorithms && (
        <>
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
        </>
      )}
    </>
  );
}

const PROFILE_NAMES: Record<NegotiatedAlgorithms["profile"], string> = {
  modern: "Modern",
  fips: "FIPS",
  legacy: "Legacy",
};

/** Ciphers with built-in integrity; the MAC is shown only for the others. */
const AEAD = new Set(["chacha20-poly1305@openssh.com", "aes256-gcm@openssh.com", "aes128-gcm@openssh.com"]);
