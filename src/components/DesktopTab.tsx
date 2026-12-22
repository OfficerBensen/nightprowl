import { useCallback, useEffect, useRef, useState, type KeyboardEvent, type PointerEvent, type WheelEvent } from "react";
import { Channel } from "@tauri-apps/api/core";
import {
  errorMessage,
  ipc,
  listenSession,
  isLoopback,
  type Connection,
  type HostKeyRequest,
  type JumpHostInfo,
  type RdpInfo,
  type RdpInputEvent,
  type SecretRequest,
  type SessionState,
  type SessionStatus,
  type VncInfo,
  type VncInputEvent,
} from "../lib/ipc";
import { KEYSYM_ALT_L, KEYSYM_CONTROL_L, KEYSYM_DELETE, keysymFor } from "../lib/keysyms";
import { SCANCODES, SC_ALT, SC_CONTROL, SC_DELETE } from "../lib/scancodes";
import { useAutoReconnect } from "../lib/reconnect";
import { ReconnectBar } from "./ReconnectBar";
import { HostKeyDialog, JumpSecretDialog, SecretDialog } from "./SessionDialogs";
import { MinusIcon, PlusIcon } from "./icons";

export type DesktopProtocol = "rdp" | "vnc";

interface Props {
  protocol: DesktopProtocol;
  connection: Connection;
  active: boolean;
  onState: (state: SessionState) => void;
  onClose: () => void;
  /** Take over this running session instead of connecting (a pop-out window, or a tab it
   * moved back to). */
  attach?: string;
  /** Shown in a pop-out window: offers "Back to tab"; ending closes the window, not a tab. */
  inWindow?: boolean;
  /** Offers "Pop out": called once the session has moved to its own window. */
  onPoppedOut?: () => void;
  /** Pop-out window: whether it is full screen now. */
  fullscreen?: boolean;
  /** Pop-out window: offers "Full screen" (F11). */
  onToggleFullscreen?: () => void;
}

type InputEvent = RdpInputEvent | VncInputEvent;

/** Per-protocol commands. Pointer and wheel events are the same for both; keys differ. */
const BACKEND = {
  rdp: {
    open: ipc.openRdpSession,
    input: (id: string, events: InputEvent[]) => ipc.rdpInput(id, events as RdpInputEvent[]),
    resize: ipc.rdpResize,
  },
  vnc: {
    open: (
      id: string,
      connectionId: string,
      width: number,
      height: number,
      _username: string | null,
      secret: string | null,
      frames: Channel<ArrayBuffer>,
    ) => ipc.openVncSession(id, connectionId, width, height, secret, frames),
    input: (id: string, events: InputEvent[]) => ipc.vncInput(id, events as VncInputEvent[]),
    resize: ipc.vncResize,
  },
} as const;

const CTRL_ALT_DEL: Record<DesktopProtocol, InputEvent[]> = {
  rdp: [SC_CONTROL, SC_ALT, SC_DELETE, -SC_DELETE, -SC_ALT, -SC_CONTROL].map((k) => ({
    type: "key",
    scancode: Math.abs(k),
    down: k > 0,
  })),
  vnc: [KEYSYM_CONTROL_L, KEYSYM_ALT_L, KEYSYM_DELETE, -KEYSYM_DELETE, -KEYSYM_ALT_L, -KEYSYM_CONTROL_L].map(
    (k) => ({ type: "key", keysym: Math.abs(k), down: k > 0 }),
  ),
};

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
/** Wheel units per notch (RDP's; the VNC backend turns notches into button clicks). */
const WHEEL_NOTCH = 120;

/** Message types on the frame channel (src-tauri/src/rdp/frames.rs). */
const MSG_RECTS = 1;
const MSG_SIZE = 2;
const MSG_POINTER = 3;
const MSG_POINTER_DEFAULT = 4;
const MSG_POINTER_HIDDEN = 5;

/** Zoom: "fit" scales the desktop down to the viewport (and the server may resize the desktop
 * to match); a number is a fixed scale, with scrollbars when the desktop is larger than the view. */
type Zoom = "fit" | number;
const ZOOM_LEVELS = [0.25, 0.5, 0.75, 1, 1.25, 1.5, 2, 3, 4];
const MIN_ZOOM = 0.25;
const MAX_ZOOM = 4;

/** The next zoom level above (`dir` 1) or below (-1) the current scale. */
function stepZoom(scale: number, dir: 1 | -1): number {
  const eps = 0.001;
  if (dir > 0) return ZOOM_LEVELS.find((z) => z > scale + eps) ?? MAX_ZOOM;
  return [...ZOOM_LEVELS].reverse().find((z) => z < scale - eps) ?? MIN_ZOOM;
}

/** Desktop size the server should use for a viewport, in CSS pixels (even width, 200–8192). */
function desktopSize(el: HTMLElement): { width: number; height: number } {
  const width = Math.min(8192, Math.max(200, Math.floor(el.clientWidth))) & ~1;
  const height = Math.min(8192, Math.max(200, Math.floor(el.clientHeight)));
  return { width, height };
}

/** One RDP or VNC desktop on a canvas. Frames arrive as binary messages; input is batched once per animation frame. */
export function DesktopTab({
  protocol,
  connection,
  active,
  onState,
  onClose,
  attach,
  inWindow = false,
  onPoppedOut,
  fullscreen = false,
  onToggleFullscreen,
}: Props) {
  const viewportRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const sessionRef = useRef<{ id: string; unlisten: () => void } | null>(null);
  const connectedRef = useRef(false);
  const genRef = useRef(0);
  const connRef = useRef(connection);
  const onStateRef = useRef(onState);
  const queueRef = useRef<InputEvent[]>([]);
  /** VNC: the keysym sent for each held physical key, so the release matches the press. */
  const heldRef = useRef(new Map<string, number>());
  const flushScheduledRef = useRef(false);
  const wheelRef = useRef({ x: 0, y: 0 });

  const [status, setStatus] = useState<SessionStatus>({ state: "connecting" });
  const [info, setInfo] = useState<{ rdp: RdpInfo | null; vnc: VncInfo | null } | null>(null);
  const [hostKey, setHostKey] = useState<HostKeyRequest | null>(null);
  const [secretPrompt, setSecretPrompt] = useState<string | null | false>(false);
  /** RDP: the username the sign-in prompt starts from (the saved one, or the last one typed). */
  const [promptUser, setPromptUser] = useState(connection.username);
  /** The username of the running attempt, for the "rejected" message. */
  const attemptUserRef = useRef(connection.username);
  /** A hop of the VNC connection's SSH tunnel needs a secret; answered straight to the backend. */
  const [jumpSecret, setJumpSecret] = useState<SecretRequest | null>(null);
  const [showInfo, setShowInfo] = useState(false);
  const [desktop, setDesktop] = useState<{ width: number; height: number } | null>(null);
  // Starts at the connection's saved scaling: fit to the window, or 1:1 with scrollbars.
  const [zoom, setZoomState] = useState<Zoom>(() => (connection.desktopScaling === "actual" ? 1 : "fit"));
  const zoomRef = useRef<Zoom>(zoom);
  /** Why "Pop out" failed. */
  const [notice, setNotice] = useState<string | null>(null);
  const connectRef = useRef<(secret: string | null) => Promise<void>>(async () => undefined);
  // A pop-out window cannot open a new session, so only tabs reconnect on their own.
  const {
    countdown,
    onStatus: reconnectOnStatus,
    cancel: cancelReconnect,
    now: reconnectNow,
  } = useAutoReconnect(() => void connectRef.current(null), !inWindow);

  useEffect(() => {
    connRef.current = connection;
    onStateRef.current = onState;
  });

  const endSession = useCallback(() => {
    genRef.current += 1;
    connectedRef.current = false;
    queueRef.current = [];
    heldRef.current.clear();
    const s = sessionRef.current;
    sessionRef.current = null;
    if (s) {
      s.unlisten();
      void ipc.closeSession(s.id).catch(() => undefined);
    }
  }, []);

  /** Has the backend offer the local clipboard's text to the server, if the connection shares
   * it and it changed. Called whenever the desktop gets focus, so text copied in another
   * window is there when the user comes back. */
  const syncClipboard = useCallback(() => {
    const s = sessionRef.current;
    if (!s || !connectedRef.current || !connRef.current.sharedClipboard) return;
    void ipc.desktopClipboardSync(s.id).catch(() => undefined);
  }, []);

  const applyStatus = useCallback((s: SessionStatus) => {
    setStatus(s);
    onStateRef.current(s.state);
    connectedRef.current = s.state === "connected";
    // Focus the viewport so R / Enter work (unless a dialog takes focus instead).
    if (s.state === "closed" || s.state === "error") requestAnimationFrame(() => viewportRef.current?.focus());
    if (s.state !== "hostKey") setHostKey(null);
    if (s.state === "connected" || s.state === "closed" || s.state === "error") setJumpSecret(null);
    if (s.state === "connected") {
      setInfo({ rdp: s.rdp, vnc: s.vnc });
      canvasRef.current?.focus();
      syncClipboard();
    } else if (s.state === "error") {
      if (s.error.kind === "secret_required") setSecretPrompt(null);
      else if (s.error.kind === "auth_failed" && connRef.current.authMethod === "password")
        setSecretPrompt(
          protocol === "rdp"
            ? `The server rejected the sign-in for "${attemptUserRef.current}". Check the username and password and try again.`
            : `The server rejected the sign-in for "${connRef.current.username}". Check the password and try again.`,
        );
    }
    reconnectOnStatus(s);
  }, [protocol, reconnectOnStatus, syncClipboard]);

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
    async (secret: string | null, username: string | null = null) => {
      endSession();
      const gen = genRef.current;
      const viewport = viewportRef.current;
      if (!viewport) return;
      attemptUserRef.current = username ?? connRef.current.username;
      if (username !== null) setPromptUser(username);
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
        onSecret: (req) => {
          if (sessionRef.current?.id === id) setJumpSecret(req);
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
        await BACKEND[protocol].open(id, connRef.current.id, width, height, username, secret, frames);
      } catch (e) {
        if (sessionRef.current?.id === id)
          applyStatus({ state: "error", error: { kind: "invalid", message: errorMessage(e) } });
      }
    },
    [applyStatus, drawMessage, endSession, protocol],
  );

  useEffect(() => {
    connectRef.current = connect;
  }, [connect]);

  /** A reconnect the user asked for: it starts its own count of automatic attempts. */
  function reconnectByHand() {
    cancelReconnect();
    void connect(null);
  }

  /** Pop-out window: takes over a session that a tab connected, then fits it to this window. */
  const adopt = useCallback(
    async (id: string) => {
      endSession();
      // Called once, on mount, while the status is still "connecting".
      const gen = genRef.current;
      const unlisten = await listenSession(id, {
        onData: () => undefined,
        onStatus: (s) => {
          if (sessionRef.current?.id === id) applyStatus(s);
        },
        onHostKey: () => undefined,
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
      try {
        const { rdp, vnc } = await ipc.attachDesktop(id, frames);
        if (sessionRef.current?.id !== id) return;
        applyStatus({ state: "connected", algorithms: null, rdp, vnc });
        const viewport = viewportRef.current;
        if (viewport && zoomRef.current === "fit") {
          const { width, height } = desktopSize(viewport);
          void BACKEND[protocol].resize(id, width, height).catch(() => undefined);
        }
      } catch (e) {
        if (sessionRef.current?.id === id)
          applyStatus({ state: "error", error: { kind: "invalid", message: errorMessage(e) } });
      }
    },
    [applyStatus, drawMessage, endSession, protocol],
  );

  const send = useCallback(
    (events: InputEvent[]) => {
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
        void BACKEND[protocol].input(cur.id, queue.slice(i, i + 256)).catch(() => undefined);
    });
    },
    [protocol],
  );

  // Connect once (or ask for the password first); follow the viewport size.
  useEffect(() => {
    const viewport = viewportRef.current;
    if (!viewport) return;
    const c = connRef.current;
    // eslint-disable-next-line react-hooks/set-state-in-effect -- status updates arrive after the backend answers
    if (attach) void adopt(attach);
    else if (c.authMethod === "password" && !c.hasSecret) setSecretPrompt(null);
    else void connect(null);

    let timer: number | undefined;
    const observer = new ResizeObserver(() => {
      window.clearTimeout(timer);
      timer = window.setTimeout(() => {
        const s = sessionRef.current;
        // At a fixed zoom the remote desktop keeps its size; the view scrolls instead.
        if (!s || !connectedRef.current || viewport.offsetParent === null || zoomRef.current !== "fit") return;
        const { width, height } = desktopSize(viewport);
        void BACKEND[protocol].resize(s.id, width, height).catch(() => undefined);
      }, RESIZE_DEBOUNCE_MS);
    });
    observer.observe(viewport);
    return () => {
      window.clearTimeout(timer);
      observer.disconnect();
      endSession();
    };
  }, [adopt, attach, connect, endSession, protocol]);

  // Zoomed: Shift+wheel scrolls the view instead of going to the remote desktop. A native
  // listener, because React's wheel listeners are passive and cannot stop the browser's own
  // scrolling; it also keeps the event from reaching onWheel.
  useEffect(() => {
    const canvas = canvasRef.current;
    const viewport = viewportRef.current;
    if (!canvas || !viewport) return;
    const onShiftWheel = (e: globalThis.WheelEvent) => {
      if (!e.shiftKey || zoomRef.current === "fit") return;
      e.preventDefault();
      e.stopPropagation();
      const scale = e.deltaMode === 1 ? 40 : e.deltaMode === 2 ? 800 : 1;
      viewport.scrollBy({ left: e.deltaX * scale, top: e.deltaY * scale });
    };
    canvas.addEventListener("wheel", onShiftWheel, { passive: false });
    return () => canvas.removeEventListener("wheel", onShiftWheel);
  }, []);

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
    const events: InputEvent[] = [{ type: "mouseMove", ...p }];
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
    const events: InputEvent[] = [];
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
    if (protocol === "rdp") {
      const scancode = SCANCODES[e.code];
      if (scancode === undefined) return;
      e.preventDefault();
      send([{ type: "key", scancode, down }]);
      return;
    }
    if (e.nativeEvent.isComposing) return;
    const held = heldRef.current;
    // The release uses the press's keysym: Shift may have been let go in between ("A" down, "a" up).
    const keysym = down ? keysymFor(e) : (held.get(e.code) ?? keysymFor(e));
    if (keysym === null) return;
    e.preventDefault();
    if (down) held.set(e.code, keysym);
    else held.delete(e.code);
    send([{ type: "key", keysym, down }]);
  }

  /** Sets the zoom. Back to "fit", the server is asked again for a desktop the size of the view. */
  function setZoom(z: Zoom) {
    zoomRef.current = z;
    setZoomState(z);
    const s = sessionRef.current;
    const viewport = viewportRef.current;
    if (z === "fit" && s && connectedRef.current && viewport) {
      const { width, height } = desktopSize(viewport);
      void BACKEND[protocol].resize(s.id, width, height).catch(() => undefined);
    }
    canvasRef.current?.focus();
  }

  /** The scale the desktop is shown at now (in "fit", what fitting it gives). */
  function currentScale(): number {
    if (zoom !== "fit") return zoom;
    const canvas = canvasRef.current;
    if (!canvas || canvas.width === 0) return 1;
    return canvas.getBoundingClientRect().width / canvas.width;
  }

  function sendCtrlAltDel() {
    send(CTRL_ALT_DEL[protocol]);
    canvasRef.current?.focus();
  }

  /** Moves the session to its own window, sized to the current desktop (within the screen). */
  async function popOut() {
    const s = sessionRef.current;
    const viewport = viewportRef.current;
    const canvas = canvasRef.current;
    if (!s || !connectedRef.current || !viewport || !canvas) return;
    setNotice(null);
    const bar = viewport.closest(".session")?.querySelector<HTMLElement>(".session-bar");
    const width = Math.min(canvas.width || viewport.clientWidth, window.screen.availWidth - 40);
    const height = Math.min(
      (canvas.height || viewport.clientHeight) + (bar?.offsetHeight ?? 40),
      window.screen.availHeight - 80,
    );
    try {
      await ipc.openDesktopWindow(s.id, connRef.current.id, width, height);
    } catch (e) {
      setNotice(errorMessage(e));
      return;
    }
    if (sessionRef.current !== s) return;
    // The window owns the session now: let go of it without closing it.
    genRef.current += 1;
    sessionRef.current = null;
    connectedRef.current = false;
    queueRef.current = [];
    heldRef.current.clear();
    s.unlisten();
    onPoppedOut?.();
  }

  /** Pop-out window: hands the session back to the main window, which closes this one. */
  async function backToTab() {
    const s = sessionRef.current;
    if (!s) return;
    setNotice(null);
    try {
      await ipc.returnDesktopToTab(s.id, connRef.current.id);
    } catch (e) {
      setNotice(errorMessage(e));
    }
  }

  /** After the session has ended: R reconnects, Enter closes the tab (as in terminal tabs).
   * A pop-out window cannot reconnect; Enter closes it. */
  function onEndedKey(e: KeyboardEvent<HTMLDivElement>) {
    if (!ended || secretPrompt !== false || hostKey) return;
    // Only keys pressed on the desktop itself, not in a dialog inside the viewport.
    if (e.target !== viewportRef.current && e.target !== canvasRef.current) return;
    if (e.repeat || e.ctrlKey || e.altKey || e.metaKey) return;
    if (!inWindow && (e.key === "r" || e.key === "R")) {
      e.preventDefault();
      reconnectByHand();
    } else if (e.key === "Escape") {
      if (cancelReconnect()) e.preventDefault();
    } else if (e.key === "Enter") {
      e.preventDefault();
      cancelReconnect();
      onClose();
    }
  }

  function disconnect() {
    endSession();
    setHostKey(null);
    applyStatus({ state: "closed", exitStatus: null });
  }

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
  const connected = status.state === "connected";

  /** RDP: who actually signed in, which may not be the saved username. */
  const shownUser = info?.rdp?.username ?? connection.username;
  /** The VNC connection's SSH tunnel, outermost hop first. */
  const tunnel = info?.vnc?.tunnel ?? [];

  return (
    <div className="session" hidden={!active}>
      <div className="session-bar">
        <span className={`dot dot-${status.state}`} aria-hidden="true" />
        <span className="session-target">
          {shownUser ? `${shownUser}@` : ""}
          {connection.host}:{connection.port}
        </span>
        {info?.rdp?.security === "TLS" && (
          <span className="badge badge-warn" title="Signed in on the server's own screen, without Network Level Authentication">
            No NLA
          </span>
        )}
        {info?.rdp?.smartCard && (
          <span className="badge" title="Your smart-card readers are redirected; enter the PIN on the server's sign-in screen">
            Smart card
          </span>
        )}
        {(info?.rdp?.clipboard || info?.vnc?.clipboard) && (
          <span
            className="badge"
            title="Text copied on the remote desktop goes to your clipboard; your clipboard is offered to it whenever you click into the desktop"
          >
            Clipboard shared
          </span>
        )}
        {tunnel.length > 0 && (
          <span
            className="badge"
            title={`Through SSH: ${tunnel.map((j) => `${j.name} (${j.host}:${j.port})`).join(", then ")}. ${connection.host}:${connection.port} is reached from ${tunnel[tunnel.length - 1]?.name ?? "the SSH server"}.`}
          >
            via {tunnel.map((j) => j.name).join(" → ")}
          </span>
        )}
        {info?.vnc && !info.vnc.encrypted && tunnel.length === 0 && (
          <span
            className="badge badge-warn badge-plain"
            title="Plain VNC: the session, and the password challenge, cross the network unencrypted"
          >
            Not encrypted
          </span>
        )}
        {info?.vnc && !info.vnc.encrypted && tunnel.length > 0 && (
          <span
            className="badge"
            title={`Plain VNC inside SSH: only the stretch from ${tunnel[tunnel.length - 1]?.name ?? "the SSH server"} to ${connection.host} is unencrypted${isLoopback(connection.host) ? ", and that stays on the SSH server" : ""}`}
          >
            SSH tunnel
          </span>
        )}
        <span className="muted">{status.state === "error" ? status.error.message : STATE_TEXT[status.state]}</span>
        {notice && <span className="error" role="alert">{notice}</span>}
        <span className="spacer" />
        {onPoppedOut && (
          <button
            type="button"
            onClick={() => void popOut()}
            disabled={!connected}
            title="Move this desktop to its own window, which you can resize"
          >
            Pop out
          </button>
        )}
        <span className="zoom-group" role="group" aria-label="Zoom">
          <button
            type="button"
            onClick={() => setZoom(stepZoom(currentScale(), -1))}
            disabled={!connected || zoom === MIN_ZOOM}
            title="Zoom out"
            aria-label="Zoom out"
          >
            <MinusIcon size={1} />
          </button>
          <button
            type="button"
            className="zoom-level"
            onClick={() => setZoom(zoom === "fit" ? 1 : "fit")}
            disabled={!connected}
            title={
              zoom === "fit"
                ? "Fit to window. Click for actual size (100%), with scrollbars"
                : "Zoomed: move around with the scrollbars or Shift+wheel. Click to fit the desktop to the window"
            }
          >
            {zoom === "fit" ? "Fit" : `${Math.round(zoom * 100)}%`}
          </button>
          <button
            type="button"
            onClick={() => setZoom(stepZoom(currentScale(), 1))}
            disabled={!connected || zoom === MAX_ZOOM}
            title="Zoom in"
            aria-label="Zoom in"
          >
            <PlusIcon size={1} />
          </button>
        </span>
        <button type="button" onClick={sendCtrlAltDel} disabled={!connected} title="Send Ctrl+Alt+Del to the remote desktop">
          Ctrl+Alt+Del
        </button>
        <button type="button" onClick={() => setShowInfo((v) => !v)} aria-pressed={showInfo} disabled={!info}>
          Info
        </button>
        {onToggleFullscreen && (
          <button
            type="button"
            onClick={() => {
              onToggleFullscreen();
              canvasRef.current?.focus();
            }}
            aria-pressed={fullscreen}
            title={
              fullscreen
                ? "Leave full screen (F11). The toolbar shows when you move the pointer to the top edge"
                : "Fill the whole screen with this desktop (F11)"
            }
          >
            {fullscreen ? "Exit full screen" : "Full screen"}
          </button>
        )}
        {inWindow && connected && (
          <button
            type="button"
            onClick={() => void backToTab()}
            title="Move this desktop back into a tab of the main window"
          >
            Back to tab
          </button>
        )}
        {ended && inWindow ? (
          <button type="button" onClick={onClose}>
            Close window
          </button>
        ) : ended ? (
          <>
            <button type="button" onClick={reconnectByHand}>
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

      {countdown && (
        <ReconnectBar
          countdown={countdown}
          onNow={reconnectNow}
          onCancel={() => {
            cancelReconnect();
            viewportRef.current?.focus();
          }}
        />
      )}
      {showInfo && info && <InfoPanel rdp={info.rdp} vnc={info.vnc} desktop={desktop} tunnel={tunnel} />}

      <div className="session-body">
        <div
          className={`desktop-viewport${zoom === "fit" ? "" : " desktop-viewport-zoomed"}`}
          ref={viewportRef}
          tabIndex={-1}
          onKeyDown={onEndedKey}
        >
          <canvas
            ref={canvasRef}
            className="desktop-canvas"
            width={0}
            height={0}
            style={
              zoom !== "fit" && desktop
                ? { width: desktop.width * zoom, height: desktop.height * zoom }
                : undefined
            }
            hidden={!connected && !desktop}
            tabIndex={0}
            aria-label={`Remote desktop ${connection.name}`}
            onPointerMove={(e) => onPointer(e, null)}
            onPointerDown={(e) => onPointer(e, true)}
            onPointerUp={(e) => onPointer(e, false)}
            onWheel={onWheel}
            onKeyDown={(e) => onKey(e, true)}
            onKeyUp={(e) => onKey(e, false)}
            onFocus={syncClipboard}
            onBlur={() => send([{ type: "releaseAll" }])}
            onContextMenu={(e) => e.preventDefault()}
          />
          {!connected && (
            <div className="desktop-message">
              <p className="muted">
                {status.state === "error" ? status.error.message : STATE_TEXT[status.state]}
                {ended && (
                  <>
                    <br />
                    {inWindow
                      ? "Press Enter to close this window."
                      : countdown
                        ? `Reconnecting in ${countdown.secondsLeft} s. Press R to reconnect now, Esc to stop, or Enter to close this tab.`
                        : "Press R to reconnect or Enter to close this tab."}
                  </>
                )}
              </p>
            </div>
          )}
          {hostKey && (
            <HostKeyDialog
              key={`${hostKey.status}:${hostKey.fingerprint}`}
              request={hostKey}
              onAnswer={answerHostKey}
              noun={hostKey.jumpHost ? "host key" : "certificate"}
            />
          )}
          {jumpSecret && <JumpSecretDialog request={jumpSecret} onAnswer={answerJumpSecret} />}
          {secretPrompt !== false && (
            <SecretDialog
              kind="password"
              message={secretPrompt}
              username={protocol === "rdp" ? promptUser : undefined}
              onSubmit={(secret, username) => void connect(secret, username)}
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

function TlsRows(p: {
  version: string | null;
  cipher: string | null;
  subject: string | null;
  trust: "system" | "pinned" | null;
  fingerprint: string | null;
}) {
  return (
    <>
      <dt>TLS</dt>
      <dd>
        {p.version} {p.cipher}
      </dd>
      <dt>Certificate</dt>
      <dd>
        {p.subject} ({p.trust === "system" ? "trusted by the system" : "pinned"})
      </dd>
      <dt>Fingerprint</dt>
      <dd>
        <code>SHA-256 {p.fingerprint}</code>
      </dd>
    </>
  );
}

/** One hop of a VNC connection's SSH tunnel in the info panel. */
function TunnelRow({ hop, index }: { hop: JumpHostInfo; index: number }) {
  const a = hop.algorithms;
  return (
    <>
      <dt>{index === 0 ? "SSH tunnel" : "then"}</dt>
      <dd>
        {hop.name} ({hop.host}:{hop.port})
        {a && ` ${a.kex}, ${a.cipherClientToServer}`}
        {a && a.legacy.length > 0 && <span className="warn-text"> weak: {a.legacy.join(", ")}</span>}
      </dd>
    </>
  );
}

function InfoPanel({
  rdp,
  vnc,
  desktop,
  tunnel,
}: {
  rdp: RdpInfo | null;
  vnc: VncInfo | null;
  desktop: { width: number; height: number } | null;
  tunnel: JumpHostInfo[];
}) {
  const plain = vnc !== null && !vnc.encrypted;
  return (
    <dl className="session-info">
      <dt>Security</dt>
      <dd>
        {rdp?.security ??
          (vnc && `${vnc.security}${plain ? (tunnel.length > 0 ? " (unencrypted, inside SSH)" : " (not encrypted)") : ""}`)}
      </dd>
      {tunnel.map((j, i) => (
        <TunnelRow key={`${i}:${j.name}`} hop={j} index={i} />
      ))}
      {rdp && (
        <TlsRows
          version={rdp.tlsVersion}
          cipher={rdp.tlsCipherSuite}
          subject={rdp.certificateSubject}
          trust={rdp.certificateTrust}
          fingerprint={rdp.certificateFingerprint}
        />
      )}
      {vnc?.encrypted && (
        <TlsRows
          version={vnc.tlsVersion}
          cipher={vnc.tlsCipherSuite}
          subject={vnc.certificateSubject}
          trust={vnc.certificateTrust}
          fingerprint={vnc.certificateFingerprint}
        />
      )}
      {vnc && (
        <>
          <dt>Protocol</dt>
          <dd>RFB {vnc.rfbVersion}</dd>
          <dt>Name</dt>
          <dd>{vnc.desktopName || "—"}</dd>
        </>
      )}
      {rdp?.smartCard && (
        <>
          <dt>Smart card</dt>
          <dd>Local readers redirected</dd>
        </>
      )}
      <dt>Clipboard</dt>
      <dd>{rdp?.clipboard || vnc?.clipboard ? `Shared (text${vnc ? ", Latin-1" : ""})` : "Not shared"}</dd>
      <dt>Desktop</dt>
      <dd>{desktop ? `${desktop.width} × ${desktop.height}` : "—"}</dd>
    </dl>
  );
}
