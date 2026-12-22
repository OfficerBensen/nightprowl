import { DEFAULT_PORTS, SHELL_LABELS, type Connection, type LocalShell, type Protocol, type SerialSettings } from "./ipc";

/** Every word of the query appears in the name, host, user, protocol, notes or tags. */
export function matches(c: Connection, q: string): boolean {
  const shell = c.protocol === "shell" ? fullTarget(c) : "";
  const hay = [c.name, c.host, shell, c.username, c.protocol, c.notes, ...c.tags].join("\n").toLowerCase();
  return q
    .toLowerCase()
    .split(/\s+/)
    .filter(Boolean)
    .every((term) => hay.includes(term));
}

/** A serial line's settings the usual short way: "9600 8N1". */
export function lineSettings(s: SerialSettings): string {
  const flow = { none: "", xonxoff: " XON/XOFF", rtscts: " RTS/CTS" }[s.flowControl];
  return `${s.baudRate} ${s.dataBits}${s.parity.charAt(0).toUpperCase()}${s.stopBits}${flow}`;
}

/** Where a connection goes, with the port even when it is the default: user@host:22, COM3 · 9600 8N1, a WSL
 * distribution or a local shell. */
export function fullTarget(c: Connection): string {
  if (c.protocol === "serial") return `${c.host} · ${lineSettings(c.serial)}`;
  if (c.protocol === "shell") return SHELL_LABELS[c.host as LocalShell] ?? c.host;
  const user = c.username ? `${c.username}@` : "";
  if (c.protocol === "wsl") return `${user}${c.host || "default distribution"}`;
  return `${user}${c.host}:${c.port}`;
}

/** Like `fullTarget`, with the port only when it is not the protocol's default. */
export function target(c: Connection): string {
  if (c.port === 0 || c.port !== DEFAULT_PORTS[c.protocol]) return fullTarget(c);
  return `${c.username ? `${c.username}@` : ""}${c.host}`;
}

/** How well the query fits a connection: lower is better. Name matches rank above host matches, which rank above the rest. */
function score(c: Connection, q: string): number {
  const name = c.name.toLowerCase();
  const host = c.host.toLowerCase();
  if (name === q) return 0;
  if (name.startsWith(q)) return 1;
  if (name.split(/[\s\-_.]+/).some((w) => w.startsWith(q))) return 2;
  if (name.includes(q)) return 3;
  if (host.startsWith(q) || `${c.username}@${host}`.startsWith(q)) return 4;
  return 5;
}

/** Alphabetical, for lists that are not grouped by folder (the saved order counts within one folder). */
export function byName(a: Connection, b: Connection): number {
  return a.name.localeCompare(b.name, undefined, { sensitivity: "base" });
}

/** Connections that match the query, best first; ties go to the most recently opened, then by name. With no query,
 * the recently opened ones come first, then the rest by name. */
export function rankConnections(connections: Connection[], query: string, recent: string[]): Connection[] {
  const q = query.trim().toLowerCase();
  const recency = new Map(recent.map((id, i) => [id, i]));
  const rec = (c: Connection) => recency.get(c.id) ?? Number.MAX_SAFE_INTEGER;
  if (!q) return [...connections].sort((a, b) => rec(a) - rec(b) || byName(a, b));
  return connections
    .filter((c) => matches(c, q))
    .map((c) => ({ c, s: score(c, q) }))
    .sort((a, b) => a.s - b.s || rec(a.c) - rec(b.c) || byName(a.c, b.c))
    .map((x) => x.c);
}

/** An address typed in Quick connect, to start a new connection with. */
export interface HostDraft {
  protocol: Protocol;
  host: string;
  port: number;
  /** Whether the port was typed, or is the protocol's default. */
  portTyped: boolean;
  username: string;
}

/** Protocols a port gives away; any other port, or none, means SSH. */
const PORT_PROTOCOLS: Partial<Record<number, Protocol>> = { 23: "telnet", 3389: "rdp", 5900: "vnc" };

/** Reads host, host:port, user@host or [IPv6]:port. Null when the text cannot be a host name or address. */
export function parseHost(text: string): HostDraft | null {
  const typed = text.trim();
  const at = typed.lastIndexOf("@");
  const username = at < 0 ? "" : typed.slice(0, at);
  const address = typed.slice(at + 1);
  if (at === 0 || /\s/.test(typed) || typed.length > 255) return null;

  const ipv6 = /^[0-9a-f:.]*:[0-9a-f:.]*:[0-9a-f:.]*(%[\w.-]+)?$/i;
  const bracketed = /^\[(.+)\](?::(\d+))?$/.exec(address);
  const plain = /^([\p{L}\p{N}][\p{L}\p{N}._-]*)(?::(\d+))?$/u.exec(address);
  let host: string | undefined;
  let portText: string | undefined;
  if (bracketed) {
    if (!ipv6.test(bracketed[1] ?? "")) return null;
    [, host, portText] = bracketed;
  } else if (ipv6.test(address)) host = address;
  else if (plain) [, host, portText] = plain;
  if (!host) return null;

  const typedPort = portText === undefined ? null : Number(portText);
  if (typedPort !== null && (typedPort < 1 || typedPort > 65535)) return null;
  const protocol = (typedPort !== null && PORT_PROTOCOLS[typedPort]) || "ssh";
  return {
    protocol,
    host,
    port: typedPort ?? DEFAULT_PORTS[protocol],
    portTyped: typedPort !== null,
    username: protocol === "telnet" ? "" : username,
  };
}

/** The typed address as a new connection, or null when it is not one, or when a saved connection has that name or
 * already goes there. A saved one counts whatever its port or user, unless the text names them. */
export function unsavedHost(connections: Connection[], query: string): HostDraft | null {
  const draft = parseHost(query);
  if (!draft) return null;
  const name = query.trim().toLowerCase();
  const saved = connections.some(
    (c) =>
      c.name.toLowerCase() === name ||
      (c.port !== 0 &&
        c.host.toLowerCase() === draft.host.toLowerCase() &&
        (!draft.portTyped || c.port === draft.port) &&
        (!draft.username || c.username === draft.username)),
  );
  return saved ? null : draft;
}

// Recently opened connections, newest first: only their ids, in localStorage (nothing secret).
const RECENT_KEY = "nightprowl.recentConnections";
const RECENT_MAX = 10;

export function recentConnections(): string[] {
  try {
    const v: unknown = JSON.parse(localStorage.getItem(RECENT_KEY) ?? "[]");
    return Array.isArray(v) ? v.filter((x): x is string => typeof x === "string").slice(0, RECENT_MAX) : [];
  } catch {
    return [];
  }
}

export function noteConnectionOpened(id: string): void {
  try {
    const next = [id, ...recentConnections().filter((x) => x !== id)].slice(0, RECENT_MAX);
    localStorage.setItem(RECENT_KEY, JSON.stringify(next));
  } catch {
    // Storage full or unavailable: the order just isn't remembered.
  }
}
