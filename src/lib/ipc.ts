import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

/** Mirrors `AppError` in src-tauri/src/error.rs (serialized as `{ kind, message }`). */
export interface AppError {
  kind: string;
  message: string;
}

export function isAppError(e: unknown): e is AppError {
  return typeof e === "object" && e !== null && "kind" in e && "message" in e;
}

export function errorMessage(e: unknown): string {
  return isAppError(e) ? e.message : String(e);
}

export interface AppInfo {
  name: string;
  version: string;
}

export type Protocol = "ssh" | "sftp" | "rdp" | "vnc";
export type AuthMethod = "none" | "password" | "key" | "agent" | "smartcard";
export type CryptoProfile = "modern" | "fips" | "legacy";

export interface Folder {
  id: string;
  parentId: string | null;
  name: string;
  createdAt: number;
}

export interface FolderInput {
  name: string;
  parentId: string | null;
}

/** Mirrors `db::models::Connection`. Secrets never reach the frontend: only `hasSecret`. */
export interface Connection {
  id: string;
  name: string;
  protocol: Protocol;
  host: string;
  port: number;
  username: string;
  authMethod: AuthMethod;
  keyPath: string | null;
  folderId: string | null;
  tags: string[];
  notes: string;
  cryptoProfile: CryptoProfile;
  hasSecret: boolean;
  createdAt: number;
  updatedAt: number;
}

export interface ConnectionInput {
  name: string;
  protocol: Protocol;
  host: string;
  port: number;
  username: string;
  authMethod: AuthMethod;
  keyPath: string | null;
  folderId: string | null;
  tags: string[];
  notes: string;
  cryptoProfile: CryptoProfile;
}

export type SecretUpdate =
  | { action: "keep" }
  | { action: "set"; value: string }
  | { action: "clear" };

export interface ImportSummary {
  folders: number;
  connections: number;
}

export const DEFAULT_PORTS: Record<Protocol, number> = { ssh: 22, sftp: 22, rdp: 3389, vnc: 5900 };

/** Same rules as `AuthMethod::allowed_for` in src-tauri/src/db/models.rs. */
export const AUTH_METHODS: Record<Protocol, AuthMethod[]> = {
  ssh: ["password", "key", "agent", "smartcard"],
  sftp: ["password", "key", "agent", "smartcard"],
  rdp: ["password", "smartcard", "none"],
  vnc: ["password", "none"],
};

/** Mirrors `ssh::client::NegotiatedAlgorithms`. */
export interface NegotiatedAlgorithms {
  kex: string;
  hostKey: string;
  cipherClientToServer: string;
  cipherServerToClient: string;
  macClientToServer: string;
  macServerToClient: string;
  strictKex: boolean;
}

/** Mirrors `ssh::client::SessionError`. */
export interface SessionError {
  kind: string;
  message: string;
}

/** Mirrors `session::SessionStatus`. */
export type SessionStatus =
  | { state: "connecting" }
  | { state: "hostKey" }
  | { state: "authenticating" }
  | { state: "connected"; algorithms: NegotiatedAlgorithms | null }
  | { state: "closed"; exitStatus: number | null }
  | { state: "error"; error: SessionError };

export type SessionState = SessionStatus["state"];

/** Mirrors `ssh::client::HostKeyRequest`. */
export interface HostKeyRequest {
  status: "unknown" | "changed";
  host: string;
  port: number;
  algorithm: string;
  fingerprint: string;
  knownFingerprints: string[];
}

export interface SessionHandlers {
  onData: (text: string) => void;
  onStatus: (status: SessionStatus) => void;
  onHostKey: (request: HostKeyRequest) => void;
}

/** Subscribes to a session's events; resolves to an unsubscribe function. */
export async function listenSession(id: string, h: SessionHandlers): Promise<() => void> {
  const offs = await Promise.all([
    listen<string>(`session:${id}:data`, (e) => h.onData(e.payload)),
    listen<SessionStatus>(`session:${id}:status`, (e) => h.onStatus(e.payload)),
    listen<HostKeyRequest>(`session:${id}:hostkey`, (e) => h.onHostKey(e.payload)),
  ]);
  return () => offs.forEach((off) => off());
}

export const ipc = {
  appInfo: () => invoke<AppInfo>("app_info"),

  listConnections: () => invoke<Connection[]>("list_connections"),
  createConnection: (input: ConnectionInput, secret: string | null) =>
    invoke<Connection>("create_connection", { input, secret }),
  updateConnection: (id: string, input: ConnectionInput, secret: SecretUpdate) =>
    invoke<Connection>("update_connection", { id, input, secret }),
  deleteConnection: (id: string) => invoke<null>("delete_connection", { id }),
  duplicateConnection: (id: string) => invoke<Connection>("duplicate_connection", { id }),

  listFolders: () => invoke<Folder[]>("list_folders"),
  createFolder: (input: FolderInput) => invoke<Folder>("create_folder", { input }),
  updateFolder: (id: string, input: FolderInput) => invoke<Folder>("update_folder", { id, input }),
  deleteFolder: (id: string) => invoke<null>("delete_folder", { id }),

  /** Opens a native save dialog; resolves to the file name, or null if cancelled. */
  exportConnections: () => invoke<string | null>("export_connections"),
  /** Opens a native open dialog; resolves to counts, or null if cancelled. */
  importConnections: () => invoke<ImportSummary | null>("import_connections"),

  /** Starts a session; subscribe with `listenSession(sessionId, …)` first. */
  openSshSession: (sessionId: string, connectionId: string, cols: number, rows: number, secret: string | null) =>
    invoke<null>("open_ssh_session", { sessionId, connectionId, cols, rows, secret }),
  sessionInput: (sessionId: string, data: string) => invoke<null>("session_input", { sessionId, data }),
  sessionResize: (sessionId: string, cols: number, rows: number) =>
    invoke<null>("session_resize", { sessionId, cols, rows }),
  closeSession: (sessionId: string) => invoke<null>("close_session", { sessionId }),
  answerHostKey: (sessionId: string, accept: boolean) => invoke<null>("answer_host_key", { sessionId, accept }),
  openExternalUrl: (url: string) => invoke<null>("open_external_url", { url }),
};
