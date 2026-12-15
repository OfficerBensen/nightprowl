import { useCallback, useEffect, useRef, useState, type KeyboardEvent, type PointerEvent, type WheelEvent } from "react";
import { Channel } from "@tauri-apps/api/core";
import {
  errorMessage,
  ipc,
  listenSession,
  type Connection,
  type HostKeyRequest,
  type RdpInfo,
  type RdpInputEvent,
  type SessionState,
  type SessionStatus,
} from "../lib/ipc";
import { SCANCODES, SC_ALT, SC_CONTROL, SC_DELETE } from "../lib/scancodes";
import { HostKeyDialog, SecretDialog } from "./SessionDialogs";

interface Props {
  connection: Connection;
  active: boolean;
  onState: (state: SessionState) => void;
  onClose: () => void;
}

const STATE_TEXT: Record<SessionState, string> = {
  connecting: "Connecting…",
  hostKey: "Waiting for certificate confirmation…",
  authenticating: "Signing in…",
  connected: "Connected",
  closed: "Disconnected",
  error: "Error",
};

/** Wait this long after the tab stops resizing before asking the server for a new desktop size. */
const RESIZE_DEBOUNCE_MS = 400;
/** RDP wheel units per notch. */
const WHEEL_NOTCH = 120;

/** Message types on the frame channel (src-tauri/src/rdp/frames.rs). */
const MSG_RECTS = 1;
const MSG_SIZE = 2;
const MSG_POINTER = 3;
const MSG_POINTER_DEFAULT = 4;
const MSG_POINTER_HIDDEN = 5;

/** Desktop size the server should use for a viewport, in CSS pixels (even width, 200–8192). */
function desktopSize(el: HTMLElement): { width: number; height: number } {
  const width = Math.min(8192, Math.max(200, Math.floor(el.clientWidth))) & ~1;
  const height = Math.min(8192, Math.max(200, Math.floor(el.clientHeight)));
  return { width, height };
}

/** One RDP desktop on a canvas. Frames arrive as binary messages; input is batched once per animation frame. */
export function RdpTab({ connection, active, onState, onClose }: Props) {
  const viewportRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const sessionRef = useRef<{ id: string; unlisten: () => void } | null>(null);
  const connectedRef = useRef(false);
  const genRef = useRef(0);
  const connRef = useRef(connection);
  const onStateRef = useRef(onState);
  const queueRef = useRef<RdpInputEvent[]>([]);
  const flushScheduledRef = useRef(false);
  const wheelRef = useRef({ x: 0, y: 0 });

  const [status, setStatus] = useState<SessionStatus>({ state: "connecting" });
  const [info, setInfo] = useState<RdpInfo | null>(null);
  const [hostKey, setHostKey] = useState<HostKeyRequest | null>(null);
  const [secretPrompt, setSecretPrompt] = useState<string | null | false>(false);
  const [showInfo, setShowInfo] = useState(false);
  const [desktop, setDesktop] = useState<{ width: number; height: number } | null>(null);

  useEffect(() => {
    connRef.current = connection;
    onStateRef.current = onState;
  });

  const endSession = useCallback(() => {
    genRef.current += 1;
    connectedRef.current = false;
    queueRef.current = [];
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
    if (s.state !== "hostKey") setHostKey(null);
    if (s.state === "connected") {
      setInfo(s.rdp);
      canvasRef.current?.focus();
    } else if (s.state === "error") {
      if (s.error.kind === "secret_required") setSecretPrompt(null);
      else if (s.error.kind === "auth_failed" && connRef.current.authMethod === "password")
        setSecretPrompt(`The server rejected the sign-in for "${connRef.current.username}". Check the password and try again.`);
    }
  }, []);

  const drawMessage = useCallback((buf: ArrayBuffer) => {
    const canvas = canvasRef.current;
    if (!canvas || buf.byteLength < 2) return;
    const view = new DataView(buf);
    const type = view.getUint8(0);
    if (type === MSG_SIZE) {
      const width = view.getUint16(2, true);
      const height = view.getUint16(4, true);
      canvas.width = width;
      canvas.height = height;
      setDesktop({ width, height });
      return;
    }
    if (type === MSG_RECTS) {
      const ctx = canvas.getContext("2d");
      if (!ctx) return;
      const count = view.getUint16(2, true);
      let off = 4;
      for (let i = 0; i < count && off + 8 <= buf.byteLength; i++) {
        const x = view.getUint16(off, true);
        const y = view.getUint16(off + 2, true);
        const w = view.getUint16(off + 4, true);
        const h = view.getUint16(off + 6, true);
        off += 8;
        const len = w * h * 4;
        if (off + len > buf.byteLength || w === 0 || h === 0) break;
        ctx.putImageData(new ImageData(new Uint8ClampedArray(buf, off, len), w, h), x, y);
        off += len;
      }
      return;
    }
    if (type === MSG_POINTER) {
      const w = view.getUint16(2, true);
      const h = view.getUint16(4, true);
      const hx = view.getUint16(6, true);
      const hy = view.getUint16(8, true);
      if (w === 0 || h === 0 || 10 + w * h * 4 > buf.byteLength) return;
      const c = document.createElement("canvas");
      c.width = w;
      c.height = h;
      c.getContext("2d")?.putImageData(new ImageData(new Uint8ClampedArray(buf, 10, w * h * 4), w, h), 0, 0);
      canvas.style.cursor = `url(${c.toDataURL()}) ${Math.min(hx, w - 1)} ${Math.min(hy, h - 1)}, default`;
      return;
    }
    if (type === MSG_POINTER_DEFAULT) canvas.style.cursor = "default";
    else if (type === MSG_POINTER_HIDDEN) canvas.style.cursor = "none";
  }, []);

  const connect = useCallback(
    async (secret: string | null) => {
      endSession();
      const gen = genRef.current;
      const viewport = viewportRef.current;
      if (!viewport) return;
      setSecretPrompt(false);
      setHostKey(null);
      setInfo(null);
      applyStatus({ state: "connecting" });
      const id = crypto.randomUUID();
      const unlisten = await listenSession(id, {
        onData: () => undefined,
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
      const frames = new Channel<ArrayBuffer>();
      frames.onmessage = (buf) => {
        if (sessionRef.current?.id === id) drawMessage(buf);
      };
      const { width, height } = desktopSize(viewport);
      try {
        await ipc.openRdpSession(id, connRef.current.id, width, height, secret, frames);
      } catch (e) {
        if (sessionRef.current?.id === id)
          applyStatus({ state: "error", error: { kind: "invalid", message: errorMessage(e) } });
      }
    },
    [applyStatus, drawMessage, endSession],
  );

  const send = useCallback((events: RdpInputEvent[]) => {
    const s = sessionRef.current;
    if (!s || !connectedRef.current) return;
    const q = queueRef.current;
    for (const ev of events) {
      // Only the latest pointer position matters within one frame.
      const last = q[q.length - 1];
      if (ev.type === "mouseMove" && last?.type === "mouseMove") q[q.length - 1] = ev;
      else q.push(ev);
    }
    if (flushScheduledRef.current) return;
    flushScheduledRef.current = true;
    requestAnimationFrame(() => {
      flushScheduledRef.current = false;
      const cur = sessionRef.current;
      const queue = queueRef.current;
      queueRef.current = [];
      // The backend accepts at most 256 events per call.
      for (let i = 0; cur && i < queue.length; i += 256)
        void ipc.rdpInput(cur.id, queue.slice(i, i + 256)).catch(() => undefined);
    });
  }, []);

  // Connect once (or ask for the password first); follow the viewport size.
  useEffect(() => {
    const viewport = viewportRef.current;
    if (!viewport) return;
    const c = connRef.current;
    if (c.authMethod === "password" && !c.hasSecret) setSecretPrompt(null);
    else void connect(null);

    let timer: number | undefined;
    const observer = new ResizeObserver(() => {
      window.clearTimeout(timer);
      timer = window.setTimeout(() => {
        const s = sessionRef.current;
        if (!s || !connectedRef.current || viewport.offsetParent === null) return;
        const { width, height } = desktopSize(viewport);
        void ipc.rdpResize(s.id, width, height).catch(() => undefined);
      }, RESIZE_DEBOUNCE_MS);
    });
    observer.observe(viewport);
    return () => {
      window.clearTimeout(timer);
      observer.disconnect();
      endSession();
    };
  }, [connect, endSession]);

  useEffect(() => {
    if (!active) return;
    const raf = requestAnimationFrame(() => canvasRef.current?.focus());
    return () => cancelAnimationFrame(raf);
  }, [active]);

  function position(e: { clientX: number; clientY: number }): { x: number; y: number } | null {
    const canvas = canvasRef.current;
    if (!canvas || canvas.width === 0) return null;
    const r = canvas.getBoundingClientRect();
    if (r.width === 0 || r.height === 0) return null;
    const x = Math.round(((e.clientX - r.left) * canvas.width) / r.width);
    const y = Math.round(((e.clientY - r.top) * canvas.height) / r.height);
    return { x: Math.min(Math.max(x, 0), canvas.width - 1), y: Math.min(Math.max(y, 0), canvas.height - 1) };
  }

  function onPointer(e: PointerEvent<HTMLCanvasElement>, down: boolean | null) {
    const p = position(e);
    if (!p) return;
    const events: RdpInputEvent[] = [{ type: "mouseMove", ...p }];
    if (down !== null) {
      e.preventDefault();
      if (down) {
        canvasRef.current?.focus();
        e.currentTarget.setPointerCapture(e.pointerId);
      }
      events.push({ type: "mouseButton", button: e.button, down });
    }
    send(events);
  }

  function onWheel(e: WheelEvent<HTMLCanvasElement>) {
    // Pixel deltas are about 100 per notch; line and page deltas are scaled to match.
    const scale = e.deltaMode === 1 ? 40 : e.deltaMode === 2 ? 800 : 1;
    const acc = wheelRef.current;
    acc.y += (-e.deltaY * scale * WHEEL_NOTCH) / 100;
    acc.x += (e.deltaX * scale * WHEEL_NOTCH) / 100;
    const events: RdpInputEvent[] = [];
    for (const vertical of [true, false]) {
      const key = vertical ? "y" : "x";
      while (Math.abs(acc[key]) >= 1) {
        const delta = Math.max(-255, Math.min(255, Math.trunc(acc[key])));
        acc[key] -= delta;
        events.push({ type: "wheel", vertical, delta });
      }
    }
    send(events);
  }

  function onKey(e: KeyboardEvent<HTMLCanvasElement>, down: boolean) {
    const scancode = SCANCODES[e.code];
    if (scancode === undefined) return;
    e.preventDefault();
    send([{ type: "key", scancode, down }]);
  }

  function sendCtrlAltDel() {
    send([
      { type: "key", scancode: SC_CONTROL, down: true },
      { type: "key", scancode: SC_ALT, down: true },
      { type: "key", scancode: SC_DELETE, down: true },
      { type: "key", scancode: SC_DELETE, down: false },
      { type: "key", scancode: SC_ALT, down: false },
      { type: "key", scancode: SC_CONTROL, down: false },
    ]);
    canvasRef.current?.focus();
  }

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
  const connected = status.state === "connected";

  return (
    <div className="session" hidden={!active}>
      <div className="session-bar">
        <span className={`dot dot-${status.state}`} aria-hidden="true" />
        <span className="session-target">
          {connection.username ? `${connection.username}@` : ""}
          {connection.host}:{connection.port}
        </span>
        {info?.security === "TLS" && (
          <span className="badge badge-warn" title="Signed in on the server's own screen, without Network Level Authentication">
            No NLA
          </span>
        )}
        <span className="muted">{status.state === "error" ? status.error.message : STATE_TEXT[status.state]}</span>
        <span className="spacer" />
        <button type="button" onClick={sendCtrlAltDel} disabled={!connected} title="Send Ctrl+Alt+Del to the remote desktop">
          Ctrl+Alt+Del
        </button>
        <button type="button" onClick={() => setShowInfo((v) => !v)} aria-pressed={showInfo} disabled={!info}>
          Info
        </button>
        {ended ? (
          <>
            <button type="button" onClick={() => void connect(null)}>
              Reconnect
            </button>
            <button type="button" onClick={onClose}>
              Close tab
            </button>
          </>
        ) : (
          <button type="button" onClick={disconnect}>
            {busy ? "Cancel" : "Disconnect"}
          </button>
        )}
      </div>

      {showInfo && info && (
        <dl className="session-info">
          <dt>Security</dt>
          <dd>{info.security}</dd>
          <dt>TLS</dt>
          <dd>
            {info.tlsVersion} {info.tlsCipherSuite}
          </dd>
          <dt>Certificate</dt>
          <dd>
            {info.certificateSubject} ({info.certificateTrust === "system" ? "trusted by the system" : "pinned"})
          </dd>
          <dt>Fingerprint</dt>
          <dd>
            <code>SHA-256 {info.certificateFingerprint}</code>
          </dd>
          <dt>Desktop</dt>
          <dd>{desktop ? `${desktop.width} × ${desktop.height}` : "—"}</dd>
        </dl>
      )}

      <div className="session-body">
        <div className="rdp-viewport" ref={viewportRef}>
          <canvas
            ref={canvasRef}
            className="rdp-canvas"
            width={0}
            height={0}
            hidden={!connected && !desktop}
            tabIndex={0}
            aria-label={`Remote desktop ${connection.name}`}
            onPointerMove={(e) => onPointer(e, null)}
            onPointerDown={(e) => onPointer(e, true)}
            onPointerUp={(e) => onPointer(e, false)}
            onWheel={onWheel}
            onKeyDown={(e) => onKey(e, true)}
            onKeyUp={(e) => onKey(e, false)}
            onBlur={() => send([{ type: "releaseAll" }])}
            onContextMenu={(e) => e.preventDefault()}
          />
          {!connected && (
            <div className="rdp-message">
              <p className="muted">
                {status.state === "error" ? status.error.message : STATE_TEXT[status.state]}
              </p>
            </div>
          )}
          {hostKey && (
            <HostKeyDialog
              key={`${hostKey.status}:${hostKey.fingerprint}`}
              request={hostKey}
              onAnswer={answerHostKey}
              noun="certificate"
            />
          )}
          {secretPrompt !== false && (
            <SecretDialog
              kind="password"
              message={secretPrompt}
              onSubmit={(secret) => void connect(secret)}
              onCancel={() => {
                setSecretPrompt(false);
                disconnect();
              }}
            />
          )}
        </div>
      </div>
    </div>
  );
}
