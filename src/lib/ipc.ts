import { Channel, invoke } from "@tauri-apps/api/core";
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

/** Mirrors `UpdateCheck` in src-tauri/src/github.rs. `notes` is untrusted: show it as plain text only. */
export type UpdateCheck = { status: "up_to_date" } | AvailableUpdate;

export interface AvailableUpdate {
  status: "available";
  version: string;
  notes: string;
}

/** The text a new GitHub issue starts with. */
export interface IssueReport {
  title: string;
  body: string;
}

/** The project's own GitHub pages; the backend builds the address. */
export type ProjectPage = { page: "website" } | { page: "new_issue" } | { page: "releases" } | { page: "release"; version: string };

export type Protocol = "ssh" | "sftp" | "rdp" | "vnc" | "telnet" | "serial" | "wsl" | "shell";
/** Mirrors `db::models::LocalShell`: which shell a "shell" connection opens, saved in its `host`. */
export type LocalShell = "default" | "powershell" | "pwsh" | "cmd";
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
  /** Serial: the port's name. WSL: the distribution, empty for the default one. Shell: a `LocalShell`. */
  host: string;
  /** 0 for serial, WSL and local shells. */
  port: number;
  username: string;
  authMethod: AuthMethod;
  keyPath: string | null;
  folderId: string | null;
  tags: string[];
  notes: string;
  cryptoProfile: CryptoProfile;
  /** SSH only: forward X11 to the local X server. */
  x11Forwarding: boolean;
  /** RDP and VNC only: share the clipboard (text) with the remote desktop. */
  sharedClipboard: boolean;
  /** RDP and VNC only: how the desktop is shown when it opens. */
  desktopScaling: DesktopScaling;
  /** The saved SSH connection to go through: a jump host for SSH and SFTP, a tunnel for VNC and Telnet. */
  jumpHostId: string | null;
  /** SSH and SFTP only: port forwards opened with the session, in order. */
  portForwards: PortForward[];
  /** Serial only: the line settings. */
  serial: SerialSettings;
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
  x11Forwarding: boolean;
  sharedClipboard: boolean;
  desktopScaling: DesktopScaling;
  jumpHostId: string | null;
  portForwards: PortForward[];
  serial: SerialSettings;
}

/** Mirrors `db::models::SerialSettings`: a serial connection's line settings. */
export interface SerialSettings {
  baudRate: number;
  dataBits: number;
  parity: "none" | "odd" | "even";
  stopBits: number;
  flowControl: "none" | "xonxoff" | "rtscts";
}

/** 9600 8N1, what most console ports use. */
export const DEFAULT_SERIAL: SerialSettings = {
  baudRate: 9600,
  dataBits: 8,
  parity: "none",
  stopBits: 1,
  flowControl: "none",
};

/**
 * Mirrors `db::models::PortForward`. "local": listen here, connect to the target through the
 * server. "remote": the server listens (port 0: it picks), connections come back here to the
 * target. "dynamic": a SOCKS5 proxy here (no target).
 */
export type ForwardKind = "local" | "remote" | "dynamic";

export interface PortForward {
  kind: ForwardKind;
  /** Empty means loopback (127.0.0.1 here, localhost on the server). */
  bindAddress: string;
  bindPort: number;
  targetHost: string;
  targetPort: number;
  enabled: boolean;
}

/** Same rule as `db::models::is_loopback`: only this machine can connect. */
export function isLoopback(address: string): boolean {
  const a = address.trim().replace(/^\[|\]$/g, "").toLowerCase();
  return a === "" || a === "localhost" || a === "::1" || /^127\.\d+\.\d+\.\d+$/.test(a);
}

/** Mirrors `ssh::forward::ForwardStatus`: how a forward came up in a session. */
export interface ForwardStatus {
  kind: ForwardKind;
  listen: string;
  /** "host:port", or "SOCKS". */
  target: string;
  error: string | null;
}

/** "fit": scaled to the window, and the server asked to match its size; "actual": 1:1 with scrollbars. */
export type DesktopScaling = "fit" | "actual";

export type SecretUpdate =
  | { action: "keep" }
  | { action: "set"; value: string }
  | { action: "clear" };

export interface ImportSummary {
  folders: number;
  connections: number;
  /** Connections imported with the Legacy profile (weak SSH algorithms, or unencrypted VNC). */
  legacy: number;
  /** Connections that had X11 forwarding on; it is turned off on import. */
  x11Disabled: number;
  /** Connections that had the shared clipboard on; it is turned off on import. */
  clipboardDisabled: number;
  /** Connections that had port forwards on; they are kept but turned off on import. */
  forwardsDisabled: number;
}

export const DEFAULT_PORTS: Record<Protocol, number> = {
  ssh: 22,
  sftp: 22,
  rdp: 3389,
  vnc: 5900,
  telnet: 23,
  serial: 0,
  wsl: 0,
  shell: 0,
};

/** Same rules as `AuthMethod::allowed_for` in src-tauri/src/db/models.rs. */
export const AUTH_METHODS: Record<Protocol, AuthMethod[]> = {
  ssh: ["password", "key", "agent", "smartcard"],
  sftp: ["password", "key", "agent", "smartcard"],
  rdp: ["password", "smartcard", "none"],
  vnc: ["password", "none"],
  // These sign in inside the terminal, if at all.
  telnet: ["none"],
  serial: ["none"],
  wsl: ["none"],
  shell: ["none"],
};

export const SHELL_LABELS: Record<LocalShell, string> = {
  default: "Default shell",
  powershell: "Windows PowerShell",
  pwsh: "PowerShell 7",
  cmd: "Command Prompt",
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
  /** The profile the connection offered. */
  profile: CryptoProfile;
  /** SHA-256 fingerprint of the server's host key. */
  hostKeyFingerprint: string | null;
  /** Negotiated algorithms outside the Modern and FIPS profiles (only possible with Legacy). */
  legacy: string[];
}

/** Mirrors `db::known_hosts::KnownHost`. */
export interface KnownHost {
  host: string;
  port: number;
  keyType: string;
  fingerprint: string;
  /** Unix seconds. */
  addedAt: number;
}

/** Mirrors `ssh::client::SessionError`. */
export interface SessionError {
  kind: string;
  message: string;
}

/** Mirrors `rdp::RdpInfo`. */
export interface RdpInfo {
  /** Who signed in: the saved username, or the one typed at the prompt. */
  username: string;
  /** "NLA (CredSSP)" or "TLS". */
  security: string;
  tlsVersion: string;
  tlsCipherSuite: string;
  certificateFingerprint: string;
  certificateSubject: string;
  /** "system": chains to the OS trust store; "pinned": trusted by you at first connect. */
  certificateTrust: "system" | "pinned";
  width: number;
  height: number;
  /** The local smart-card readers are redirected to the server. */
  smartCard: boolean;
  /** The clipboard is shared with the server. */
  clipboard: boolean;
}

/** Mirrors `smartcard::TokenStatus`. */
export interface TokenStatus {
  label: string;
  manufacturer: string;
  model: string;
  serial: string;
  /** A logged-in card session is open (the PIN was entered and the card is still inserted). */
  unlocked: boolean;
}

/** Mirrors `smartcard::CardStatus`. */
export interface CardStatus {
  /** The module in use: the configured one, else the auto-detected one. */
  modulePath: string | null;
  /** True when `modulePath` was chosen by you rather than detected. */
  moduleConfigured: boolean;
  tokens: TokenStatus[];
  error: string | null;
}

/** Mirrors `vnc::VncInfo`. */
export interface VncInfo {
  /** e.g. "VeNCrypt X509Vnc", "VNC authentication", "None". */
  security: string;
  /** False for plain VNC (allowed only with the "Allow unencrypted" setting). */
  encrypted: boolean;
  rfbVersion: string;
  tlsVersion: string | null;
  tlsCipherSuite: string | null;
  certificateFingerprint: string | null;
  certificateSubject: string | null;
  certificateTrust: "system" | "pinned" | null;
  desktopName: string;
  /** The clipboard is shared with the server. */
  clipboard: boolean;
  width: number;
  height: number;
  /** The SSH tunnel's hops, outermost first; empty when connected directly. */
  tunnel: JumpHostInfo[];
}

/** Mirrors `vnc::input::InputEvent`: like RDP's, but keys are X11 keysyms. */
export type VncInputEvent =
  | { type: "mouseMove"; x: number; y: number }
  | { type: "mouseButton"; button: number; down: boolean }
  | { type: "wheel"; vertical: boolean; delta: number }
  | { type: "key"; keysym: number; down: boolean }
  | { type: "releaseAll" };

/** Mirrors `rdp::input::InputEvent`. */
export type RdpInputEvent =
  | { type: "mouseMove"; x: number; y: number }
  | { type: "mouseButton"; button: number; down: boolean }
  | { type: "wheel"; vertical: boolean; delta: number }
  | { type: "key"; scancode: number; down: boolean }
  | { type: "releaseAll" };

/** Mirrors `session::SessionStatus`. */
export type SessionStatus =
  | { state: "connecting" }
  | { state: "hostKey" }
  | { state: "authenticating" }
  | {
      state: "connected";
      algorithms: NegotiatedAlgorithms | null;
      rdp: RdpInfo | null;
      vnc: VncInfo | null;
      /** SSH only, when the connection goes through jump hosts: outermost first. */
      jumpHosts?: JumpHostInfo[];
      /** SSH only, when the connection has port forwards on. */
      forwards?: ForwardStatus[];
    }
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
  /** Set when this server is a jump host on the way: its connection's name. */
  jumpHost: string | null;
}

/** Mirrors `session::JumpHostInfo`. */
export interface JumpHostInfo {
  name: string;
  host: string;
  port: number;
  algorithms: NegotiatedAlgorithms | null;
}

/** Mirrors `session::SecretRequest`: a jump host needs a secret that is not stored. */
export interface SecretRequest {
  kind: "password" | "passphrase" | "pin";
  connectionName: string;
  host: string;
  /** Why it is asked again. */
  message: string | null;
}

export interface SessionHandlers {
  onData: (text: string) => void;
  onStatus: (status: SessionStatus) => void;
  onHostKey: (request: HostKeyRequest) => void;
  /** SSH with jump hosts: answer with `ipc.answerSecret`. */
  onSecret?: (request: SecretRequest) => void;
}

/** Subscribes to a session's events; resolves to an unsubscribe function. */
export async function listenSession(id: string, h: SessionHandlers): Promise<() => void> {
  const offs = await Promise.all([
    listen<string>(`session:${id}:data`, (e) => h.onData(e.payload)),
    listen<SessionStatus>(`session:${id}:status`, (e) => h.onStatus(e.payload)),
    listen<HostKeyRequest>(`session:${id}:hostkey`, (e) => h.onHostKey(e.payload)),
    listen<SecretRequest>(`session:${id}:secret`, (e) => h.onSecret?.(e.payload)),
  ]);
  return () => offs.forEach((off) => off());
}

/** Mirrors `sftp::RemoteEntry`. */
export interface RemoteEntry {
  name: string;
  path: string;
  kind: "dir" | "file" | "symlink" | "other";
  targetIsDir: boolean;
  size: number;
  /** Seconds since the Unix epoch. */
  modified: number | null;
  permissions: string | null;
}

/** Mirrors `sftp::transfer::TransferStatus`. */
export type TransferStatus =
  | { state: "scanning" }
  | { state: "running"; filesTotal: number; bytesTotal: number }
  | { state: "done"; files: number; skippedCount: number; skipped: string[] }
  | { state: "cancelled" }
  | { state: "error"; message: string };

/** Mirrors `sftp::transfer::TransferProgress`. */
export interface TransferProgress {
  filesDone: number;
  filesTotal: number;
  bytesDone: number;
  bytesTotal: number;
  current: string;
}

/** Mirrors `sftp::transfer::ConflictRequest`. */
export interface ConflictRequest {
  name: string;
  destination: string;
  sourceSize: number;
  existingSize: number | null;
}

export type ConflictDecision = "overwrite" | "skip" | "overwriteAll" | "skipAll" | "cancel";

export interface TransferHandlers {
  onStatus: (status: TransferStatus) => void;
  onProgress: (progress: TransferProgress) => void;
  onConflict: (request: ConflictRequest) => void;
}

/** Subscribes to a transfer's events; resolves to an unsubscribe function. */
export async function listenTransfer(id: string, h: TransferHandlers): Promise<() => void> {
  const offs = await Promise.all([
    listen<TransferStatus>(`transfer:${id}:status`, (e) => h.onStatus(e.payload)),
    listen<TransferProgress>(`transfer:${id}:progress`, (e) => h.onProgress(e.payload)),
    listen<ConflictRequest>(`transfer:${id}:conflict`, (e) => h.onConflict(e.payload)),
  ]);
  return () => offs.forEach((off) => off());
}

/** Mirrors `db::snippets::Snippet`: a saved command a terminal can type for you. */
export interface Snippet {
  id: string;
  name: string;
  command: string;
  createdAt: number;
  updatedAt: number;
}

export interface SnippetInput {
  name: string;
  command: string;
}

export const ipc = {
  appInfo: () => invoke<AppInfo>("app_info"),
  /** Asks GitHub for the newest release. */
  checkForUpdates: () => invoke<UpdateCheck>("check_for_updates"),
  startupUpdateCheck: () => invoke<boolean>("startup_update_check"),
  setStartupUpdateCheck: (enabled: boolean) => invoke<null>("set_startup_update_check", { enabled }),
  issueReport: () => invoke<IssueReport>("issue_report"),
  openProjectPage: (page: ProjectPage) => invoke<null>("open_project_page", { page }),

  listConnections: () => invoke<Connection[]>("list_connections"),
  createConnection: (input: ConnectionInput, secret: string | null) =>
    invoke<Connection>("create_connection", { input, secret }),
  updateConnection: (id: string, input: ConnectionInput, secret: SecretUpdate) =>
    invoke<Connection>("update_connection", { id, input, secret }),
  deleteConnection: (id: string) => invoke<null>("delete_connection", { id }),
  duplicateConnection: (id: string) => invoke<Connection>("duplicate_connection", { id }),
  /** Moves it into a folder (null: Ungrouped), before another connection there or (null) to the end. */
  moveConnection: (id: string, folderId: string | null, beforeId: string | null) =>
    invoke<null>("move_connection", { id, folderId, beforeId }),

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
  /** Starts a Telnet, serial, WSL or local shell session; subscribe with `listenSession(sessionId, …)` first. */
  openTerminalSession: (sessionId: string, connectionId: string, cols: number, rows: number) =>
    invoke<null>("open_terminal_session", { sessionId, connectionId, cols, rows }),
  /** Sends a break on a Telnet or serial session. */
  sessionBreak: (sessionId: string) => invoke<null>("session_break", { sessionId }),
  /** This computer's serial ports. */
  listSerialPorts: () => invoke<string[]>("list_serial_ports"),
  /** The installed WSL distributions (none elsewhere than on Windows). */
  listWslDistributions: () => invoke<string[]>("list_wsl_distributions"),
  /** The local shells this computer has. */
  listLocalShells: () => invoke<LocalShell[]>("list_local_shells"),
  /** Starts an RDP session; subscribe with `listenSession(sessionId, …)` first. Frames arrive on
   * `frames` as binary messages (see src-tauri/src/rdp/frames.rs). `username`, typed at the
   * prompt, replaces the saved one for this session. */
  openRdpSession: (
    sessionId: string,
    connectionId: string,
    width: number,
    height: number,
    username: string | null,
    secret: string | null,
    frames: Channel<ArrayBuffer>,
  ) => invoke<null>("open_rdp_session", { sessionId, connectionId, width, height, username, secret, frames }),
  rdpInput: (sessionId: string, events: RdpInputEvent[]) => invoke<null>("rdp_input", { sessionId, events }),
  rdpResize: (sessionId: string, width: number, height: number) =>
    invoke<null>("rdp_resize", { sessionId, width, height }),
  /** Starts a VNC session; like `openRdpSession`, but always with the saved username. */
  openVncSession: (
    sessionId: string,
    connectionId: string,
    width: number,
    height: number,
    secret: string | null,
    frames: Channel<ArrayBuffer>,
  ) => invoke<null>("open_vnc_session", { sessionId, connectionId, width, height, secret, frames }),
  vncInput: (sessionId: string, events: VncInputEvent[]) => invoke<null>("vnc_input", { sessionId, events }),
  /** Moves a connected RDP or VNC session into its own resizable window, which takes it over
   * with `attachDesktop`. `width` and `height` are the window's starting size. */
  openDesktopWindow: (sessionId: string, connectionId: string, width: number, height: number) =>
    invoke<null>("open_desktop_window", { sessionId, connectionId, width, height }),
  /** In a pop-out window: asks the main window to take the session back into a tab (it calls
   * `attachDesktop`, which then closes the pop-out). */
  returnDesktopToTab: (sessionId: string, connectionId: string) =>
    invoke<null>("return_desktop_to_tab", { sessionId, connectionId }),
  /** In a pop-out window: sends the session's frames to `frames` from now on (size first, then
   * the whole desktop); resolves to the session's info (one of the two is set). */
  attachDesktop: (sessionId: string, frames: Channel<ArrayBuffer>) =>
    invoke<{ rdp: RdpInfo | null; vnc: VncInfo | null }>("attach_desktop", { sessionId, frames }),
  vncResize: (sessionId: string, width: number, height: number) =>
    invoke<null>("vnc_resize", { sessionId, width, height }),
  /** The desktop got focus: if the connection shares its clipboard, the backend offers the local
   * clipboard's text to the server (the text never comes through here). */
  desktopClipboardSync: (sessionId: string) => invoke<null>("desktop_clipboard_sync", { sessionId }),
  sessionInput: (sessionId: string, data: string) => invoke<null>("session_input", { sessionId, data }),
  sessionResize: (sessionId: string, cols: number, rows: number) =>
    invoke<null>("session_resize", { sessionId, cols, rows }),
  closeSession: (sessionId: string) => invoke<null>("close_session", { sessionId }),
  answerHostKey: (sessionId: string, accept: boolean) => invoke<null>("answer_host_key", { sessionId, accept }),
  /** Answers a jump host's secret question; null cancels the connection. The secret is not kept. */
  answerSecret: (sessionId: string, secret: string | null) => invoke<null>("answer_secret", { sessionId, secret }),
  listSnippets: () => invoke<Snippet[]>("list_snippets"),
  saveSnippet: (id: string | null, input: SnippetInput) => invoke<Snippet>("save_snippet", { id, input }),
  deleteSnippet: (id: string) => invoke<null>("delete_snippet", { id }),

  listKnownHosts: () => invoke<KnownHost[]>("list_known_hosts"),
  removeKnownHost: (host: string, port: number, fingerprint: string) =>
    invoke<null>("remove_known_host", { host, port, fingerprint }),
  openExternalUrl: (url: string) => invoke<null>("open_external_url", { url }),

  smartCardStatus: () => invoke<CardStatus>("smart_card_status"),
  /** Sets the PKCS#11 module (an absolute path to a library), or null to go back to auto-detection. */
  setPkcs11Module: (path: string | null) => invoke<null>("set_pkcs11_module", { path }),
  /** Logs out of every card; the next use asks for the PIN again. */
  lockSmartCards: () => invoke<null>("lock_smart_cards"),

  /** Opens the session's SFTP channel if needed; resolves to the login folder. */
  sftpHome: (sessionId: string) => invoke<string>("sftp_home", { sessionId }),
  sftpList: (sessionId: string, path: string) => invoke<RemoteEntry[]>("sftp_list", { sessionId, path }),
  sftpMkdir: (sessionId: string, parent: string, name: string) =>
    invoke<string>("sftp_mkdir", { sessionId, parent, name }),
  /** Opens a native picker, then uploads; subscribe with `listenTransfer(transferId, …)` first.
   * Resolves to the number of items picked, or null if the picker was cancelled. */
  sftpUpload: (sessionId: string, transferId: string, remoteDir: string, folder: boolean) =>
    invoke<number | null>("sftp_upload", { sessionId, transferId, remoteDir, folder }),
  /** Opens a native folder picker, then downloads; resolves to the folder name, or null if cancelled. */
  sftpDownload: (sessionId: string, transferId: string, remotePaths: string[]) =>
    invoke<string | null>("sftp_download", { sessionId, transferId, remotePaths }),
  answerTransferConflict: (transferId: string, decision: ConflictDecision) =>
    invoke<null>("answer_transfer_conflict", { transferId, decision }),
  cancelTransfer: (transferId: string) => invoke<null>("cancel_transfer", { transferId }),
};
