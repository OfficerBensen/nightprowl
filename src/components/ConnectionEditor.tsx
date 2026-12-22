import { useRef, useState, type FormEvent, type ReactNode } from "react";
import { byName, type HostDraft } from "../lib/connectionSearch";
import { useModalFocus } from "../lib/modalFocus";
import {
  AUTH_METHODS,
  DEFAULT_PORTS,
  DEFAULT_SERIAL,
  errorMessage,
  ipc,
  type AuthMethod,
  type Connection,
  type ConnectionInput,
  type CryptoProfile,
  type DesktopScaling,
  type Folder,
  type LocalShell,
  type Protocol,
  isLoopback,
  type SecretUpdate,
  type SerialSettings,
} from "../lib/ipc";
import { ConfirmButton } from "./ConfirmButton";
import { folderOptions } from "./folders";
import { LocalShellSelect } from "./LocalShellSelect";
import { LocalTargetInput } from "./LocalTargetInput";
import { PortForwardsEditor } from "./PortForwardsEditor";

interface Props {
  /** null when creating a new connection. */
  connection: Connection | null;
  folders: Folder[];
  /** Every saved connection, to choose a jump host from. */
  connections: Connection[];
  defaultFolderId: string | null;
  /** A new connection's address, typed in Quick connect. */
  draft?: HostDraft;
  onSaved: (c: Connection) => void | Promise<void>;
  onDeleted: () => void;
  onDuplicated: (c: Connection) => void;
  onConnect: (c: Connection) => void;
  onCancel: () => void;
}

const AUTH_LABELS: Record<AuthMethod, string> = {
  password: "Password",
  key: "Private key",
  agent: "SSH agent",
  smartcard: "Smart card (CAC/PIV)",
  none: "None / ask when connecting",
};

const PROFILE_LABELS: Record<CryptoProfile, string> = {
  modern: "Modern (default)",
  fips: "FIPS",
  legacy: "Legacy (insecure)",
};

/** VNC uses the profile field for one choice: whether plain (unencrypted) VNC is allowed. */
const VNC_SECURITY_LABELS: Partial<Record<CryptoProfile, string>> = {
  modern: "Require TLS (default)",
  legacy: "Allow unencrypted (insecure)",
};

function toInput(c: Connection | null, folderId: string | null, draft?: HostDraft): ConnectionInput {
  if (!c) {
    return {
      name: draft?.host ?? "",
      protocol: draft?.protocol ?? "ssh",
      host: draft?.host ?? "",
      port: draft?.port ?? 22,
      username: draft?.username ?? "",
      authMethod: AUTH_METHODS[draft?.protocol ?? "ssh"][0] ?? "password",
      keyPath: null,
      folderId,
      tags: [],
      notes: "",
      cryptoProfile: "modern",
      x11Forwarding: false,
      sharedClipboard: false,
      desktopScaling: "fit",
      jumpHostId: null,
      portForwards: [],
      serial: DEFAULT_SERIAL,
    };
  }
  const { name, protocol, host, port, username, authMethod, keyPath, folderId: f, tags, notes, cryptoProfile } = c;
  const { x11Forwarding, sharedClipboard, desktopScaling, jumpHostId, portForwards, serial } = c;
  return {
    name,
    protocol,
    host,
    port,
    username,
    authMethod,
    keyPath,
    folderId: f,
    tags,
    notes,
    cryptoProfile,
    x11Forwarding,
    sharedClipboard,
    desktopScaling,
    jumpHostId,
    portForwards,
    serial,
  };
}

const isSsh = (p: Protocol) => p === "ssh" || p === "sftp";

/** What the host field holds: a network address, a serial port, a WSL distribution or a local shell. */
const targetKind = (p: Protocol) => (p === "serial" || p === "wsl" || p === "shell" ? p : "network");

/** WSL exists only on Windows; elsewhere it is offered only for a connection that already uses it. */
const ON_WINDOWS = navigator.userAgent.includes("Windows");

/** The shell a new local shell connection starts with; every computer has it. */
const FIRST_SHELL: LocalShell = ON_WINDOWS ? "powershell" : "default";

const BAUD_RATES = [1200, 2400, 4800, 9600, 19200, 38400, 57600, 115200, 230400, 460800, 921600];

/** SSH connections that can carry `selfId`: not itself, and not one that already goes through it
 * (which would make a loop). The backend checks this again when saving. */
function jumpHostOptions(connections: Connection[], selfId: string | null): Connection[] {
  const byId = new Map(connections.map((c) => [c.id, c]));
  const throughSelf = (c: Connection) => {
    const seen = new Set<string>();
    for (let cur: Connection | undefined = c; cur; cur = cur.jumpHostId ? byId.get(cur.jumpHostId) : undefined) {
      if (cur.id === selfId || seen.has(cur.id)) return true;
      seen.add(cur.id);
    }
    return false;
  };
  return connections.filter((c) => isSsh(c.protocol) && !(selfId !== null && throughSelf(c))).sort(byName);
}

const parseTags = (text: string) =>
  text
    .split(",")
    .map((t) => t.trim())
    .filter(Boolean);

/** Whether the form differs from the saved connection (fields, tags or a pending secret change). */
function isDirty(
  saved: Connection,
  form: ConnectionInput,
  tagText: string,
  secret: string,
  secretMode: "keep" | "set" | "clear",
): boolean {
  const base = toInput(saved, null);
  const fields: (keyof ConnectionInput)[] = [
    "name", "protocol", "host", "port", "username", "authMethod", "folderId", "notes", "cryptoProfile", "x11Forwarding",
    "sharedClipboard", "desktopScaling", "jumpHostId",
  ];
  if (fields.some((k) => form[k] !== base[k])) return true;
  if (isSsh(form.protocol) && JSON.stringify(form.portForwards) !== JSON.stringify(base.portForwards)) return true;
  if (form.protocol === "serial" && JSON.stringify(form.serial) !== JSON.stringify(base.serial)) return true;
  if (form.authMethod === "key" && (form.keyPath ?? "") !== (base.keyPath ?? "")) return true;
  if (parseTags(tagText).join("\u0000") !== base.tags.join("\u0000")) return true;
  return secret !== "" || (saved.hasSecret && secretMode === "clear");
}

export function ConnectionEditor(props: Props) {
  const { connection, folders, connections } = props;
  const [form, setForm] = useState<ConnectionInput>(() => toInput(connection, props.defaultFolderId, props.draft));
  const [tagText, setTagText] = useState(() => (connection?.tags ?? []).join(", "));
  // The secret lives here only until the form is submitted; it is then cleared.
  const [secret, setSecret] = useState("");
  const [secretMode, setSecretMode] = useState<"keep" | "set" | "clear">(connection?.hasSecret ? "keep" : "set");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  /** Shown when Connect is pressed with unsaved edits. */
  const [askSave, setAskSave] = useState(false);
  const formRef = useRef<HTMLFormElement>(null);

  // Moved in the sidebar while open here: follow it, or saving would move it back. A folder picked in the form stays.
  const savedFolder = connection?.folderId ?? null;
  const [knownFolder, setKnownFolder] = useState(savedFolder);
  if (connection && savedFolder !== knownFolder) {
    setKnownFolder(savedFolder);
    if (form.folderId === knownFolder) setForm({ ...form, folderId: savedFolder });
  }

  const set = <K extends keyof ConnectionInput>(key: K, value: ConnectionInput[K]) =>
    setForm((f) => ({ ...f, [key]: value }));

  const setSerial = (change: Partial<SerialSettings>) => setForm((f) => ({ ...f, serial: { ...f.serial, ...change } }));

  const changeProtocol = (protocol: Protocol) =>
    setForm((f) => ({
      ...f,
      protocol,
      host: targetKind(protocol) === targetKind(f.protocol) ? f.host : protocol === "shell" ? FIRST_SHELL : "",
      port:
        targetKind(protocol) !== "network" || f.port === DEFAULT_PORTS[f.protocol] ? DEFAULT_PORTS[protocol] : f.port,
      authMethod: AUTH_METHODS[protocol].includes(f.authMethod) ? f.authMethod : (AUTH_METHODS[protocol][0] ?? "password"),
    }));

  const storesSecret = form.authMethod === "password" || form.authMethod === "key";
  const authChanged = connection !== null && connection.authMethod !== form.authMethod;
  const hasSavedSecret = connection?.hasSecret === true && !authChanged;
  const secretLabel = form.authMethod === "key" ? "Key passphrase" : "Password";

  const dirty = connection !== null && isDirty(connection, form, tagText, secret, secretMode);

  /** Saves the form; returns the saved connection, or null (with the error shown) on failure. */
  async function save(): Promise<Connection | null> {
    setBusy(true);
    setError(null);
    const input: ConnectionInput = {
      ...form,
      keyPath: form.authMethod === "key" ? form.keyPath : null,
      tags: parseTags(tagText),
    };
    try {
      let saved: Connection;
      if (connection) {
        let update: SecretUpdate = { action: "keep" };
        if (storesSecret) {
          if (!hasSavedSecret || secretMode === "set") {
            update = secret ? { action: "set", value: secret } : hasSavedSecret ? { action: "keep" } : { action: "clear" };
          } else if (secretMode === "clear") {
            update = { action: "clear" };
          }
        }
        saved = await ipc.updateConnection(connection.id, input, update);
      } else {
        saved = await ipc.createConnection(input, storesSecret && secret ? secret : null);
      }
      setSecret("");
      return saved;
    } catch (err) {
      setError(errorMessage(err));
      return null;
    } finally {
      setBusy(false);
    }
  }

  async function submit(e: FormEvent) {
    e.preventDefault();
    const saved = await save();
    if (saved) void props.onSaved(saved);
  }

  function connectClicked(c: Connection) {
    if (dirty) setAskSave(true);
    else props.onConnect(c);
  }

  async function saveAndConnect() {
    setAskSave(false);
    // Same checks as the Save button (required fields, port range).
    if (!formRef.current?.reportValidity()) return;
    const saved = await save();
    if (!saved) return;
    // onSaved re-opens the editor pane, so the tab must be opened after it finishes.
    await props.onSaved(saved);
    props.onConnect(saved);
  }

  async function run(action: () => Promise<void>) {
    setError(null);
    try {
      await action();
    } catch (err) {
      setError(errorMessage(err));
    }
  }

  return (
    <form ref={formRef} className="editor" onSubmit={submit} autoComplete="off">
      <header className="editor-head">
        <h2>{connection ? `Edit ${connection.name}` : "New connection"}</h2>
        {connection && (
          <div className="editor-actions">
            <button type="button" className="primary" disabled={busy} onClick={() => connectClicked(connection)}>
              Connect
            </button>
            <button
              type="button"
              onClick={() => run(async () => props.onDuplicated(await ipc.duplicateConnection(connection.id)))}
            >
              Duplicate
            </button>
            <ConfirmButton
              label="Delete"
              confirmLabel="Confirm delete"
              onConfirm={() =>
                run(async () => {
                  await ipc.deleteConnection(connection.id);
                  props.onDeleted();
                })
              }
            />
          </div>
        )}
      </header>

      {error && (
        <p className="error" role="alert">
          {error}
        </p>
      )}

      <div className="grid">
        <label className="span-2">
          Name
          <input
            required
            maxLength={200}
            value={form.name}
            onChange={(e) => set("name", e.target.value)}
            autoFocus={props.draft !== undefined}
          />
        </label>

        <label>
          Protocol
          <select value={form.protocol} onChange={(e) => changeProtocol(e.target.value as Protocol)}>
            <option value="ssh">SSH</option>
            <option value="sftp">SFTP</option>
            <option value="rdp">RDP</option>
            <option value="vnc">VNC</option>
            <option value="telnet">Telnet</option>
            <option value="serial">Serial port</option>
            {(ON_WINDOWS || form.protocol === "wsl") && <option value="wsl">WSL</option>}
            <option value="shell">Local shell</option>
          </select>
        </label>

        <label>
          Folder
          <select value={form.folderId ?? ""} onChange={(e) => set("folderId", e.target.value || null)}>
            <option value="">(top level)</option>
            {folderOptions(folders).map(({ folder, label }) => (
              <option key={folder.id} value={folder.id}>
                {label}
              </option>
            ))}
          </select>
        </label>

        {form.protocol === "shell" ? (
          <LocalShellSelect value={form.host as LocalShell} onChange={(v) => set("host", v)} />
        ) : form.protocol === "serial" || form.protocol === "wsl" ? (
          <LocalTargetInput
            key={form.protocol}
            protocol={form.protocol}
            value={form.host}
            onChange={(v) => set("host", v)}
          />
        ) : (
          <>
            <label>
              Host
              <input
                required
                maxLength={255}
                spellCheck={false}
                value={form.host}
                onChange={(e) => set("host", e.target.value)}
              />
            </label>

            <label>
              Port
              <input
                required
                type="number"
                min={1}
                max={65535}
                value={form.port}
                onChange={(e) => set("port", Number(e.target.value))}
              />
            </label>
          </>
        )}

        {form.protocol !== "telnet" && form.protocol !== "serial" && form.protocol !== "shell" && (
          <label>
            {form.protocol === "wsl" ? "Linux user" : "Username"}
            <input
              maxLength={255}
              placeholder={form.protocol === "wsl" ? "Leave empty for the default one" : undefined}
              spellCheck={false}
              value={form.username}
              onChange={(e) => set("username", e.target.value)}
            />
          </label>
        )}

        {form.protocol === "serial" && <SerialFields settings={form.serial} onChange={setSerial} />}

        {AUTH_METHODS[form.protocol].length > 1 && (
          <label>
            Authentication
            <select value={form.authMethod} onChange={(e) => set("authMethod", e.target.value as AuthMethod)}>
              {AUTH_METHODS[form.protocol].map((m) => (
                <option key={m} value={m}>
                  {AUTH_LABELS[m]}
                </option>
              ))}
            </select>
          </label>
        )}

        {form.authMethod === "key" && (
          <label className="span-2">
            Private key file
            <input
              required
              spellCheck={false}
              placeholder="~/.ssh/id_ed25519"
              value={form.keyPath ?? ""}
              onChange={(e) => set("keyPath", e.target.value)}
            />
          </label>
        )}

        {storesSecret && (
          <fieldset className="span-2 secret">
            <legend>{secretLabel}</legend>
            {hasSavedSecret && (
              <div className="radio-row">
                {(["keep", "set", "clear"] as const).map((mode) => (
                  <label key={mode} className="radio">
                    <input
                      type="radio"
                      name="secret-mode"
                      checked={secretMode === mode}
                      onChange={() => setSecretMode(mode)}
                    />
                    {mode === "keep" ? "Keep saved" : mode === "set" ? "Replace" : "Forget"}
                  </label>
                ))}
              </div>
            )}
            {(!hasSavedSecret || secretMode === "set") && (
              <input
                type="password"
                aria-label={secretLabel}
                placeholder={form.authMethod === "key" ? "Leave empty if the key has none" : "Leave empty to ask when connecting"}
                value={secret}
                onChange={(e) => setSecret(e.target.value)}
              />
            )}
            <p className="hint">Stored in the OS keyring, never in the app database.</p>
            {authChanged && connection?.hasSecret && (
              <p className="hint">Changing the auth method forgets the saved secret.</p>
            )}
          </fieldset>
        )}

        {form.authMethod === "smartcard" && (
          <p className="hint span-2">
            {form.protocol === "rdp"
              ? "Your smart-card readers are redirected to the server; sign in with the card and its PIN on the " +
                "remote sign-in screen. The server must allow connections without Network Level Authentication."
              : "Signs in with the card's PIV Authentication key. The PIN is asked for once per card session and " +
                "is never saved."}
          </p>
        )}

        {isSsh(form.protocol) && (
          <label>
            Crypto profile
            <select value={form.cryptoProfile} onChange={(e) => set("cryptoProfile", e.target.value as CryptoProfile)}>
              {(Object.keys(PROFILE_LABELS) as CryptoProfile[]).map((p) => (
                <option key={p} value={p}>
                  {PROFILE_LABELS[p]}
                </option>
              ))}
            </select>
          </label>
        )}

        {isSsh(form.protocol) && (
          <label className="span-2">
            Jump host
            <select value={form.jumpHostId ?? ""} onChange={(e) => set("jumpHostId", e.target.value || null)}>
              <option value="">None (connect directly)</option>
              {jumpHostOptions(connections, connection?.id ?? null).map((c) => (
                <option key={c.id} value={c.id}>
                  {c.name} ({c.username ? `${c.username}@` : ""}
                  {c.host}:{c.port})
                </option>
              ))}
            </select>
            <span className="hint">
              Connects through another saved SSH connection, like ProxyJump. Each jump host signs in with its own
              settings and its host key is checked like any other; the host and port above are reached from it.
            </span>
          </label>
        )}

        {isSsh(form.protocol) && (
          <PortForwardsEditor forwards={form.portForwards} onChange={(f) => set("portForwards", f)} />
        )}

        {form.protocol === "vnc" && (
          <label>
            Security
            <select
              value={form.cryptoProfile === "legacy" ? "legacy" : "modern"}
              onChange={(e) => set("cryptoProfile", e.target.value as CryptoProfile)}
            >
              {Object.entries(VNC_SECURITY_LABELS).map(([p, label]) => (
                <option key={p} value={p}>
                  {label}
                </option>
              ))}
            </select>
          </label>
        )}

        <label className={isSsh(form.protocol) || form.protocol === "vnc" ? "" : "span-2"}>
          Tags
          <input placeholder="prod, eu" value={tagText} onChange={(e) => setTagText(e.target.value)} />
        </label>

        {isSsh(form.protocol) && form.cryptoProfile === "legacy" && (
          <p className="warning span-2" role="alert">
            Legacy also allows CBC ciphers, SHA-1 key exchange and MACs, ssh-rsa and 1024-bit RSA host keys. Modern
            algorithms are still preferred, but a server can choose the weak ones. Use it only for old devices that
            cannot do better.
          </p>
        )}

        {form.protocol === "vnc" && form.cryptoProfile !== "legacy" && (
          <p className="hint span-2">
            Connects only with VeNCrypt X.509 (TLS with a certificate, checked like an RDP certificate). Many VNC servers
            offer only unencrypted VNC; those need "Allow unencrypted".
          </p>
        )}

        {(form.protocol === "vnc" || form.protocol === "telnet") && (
          <label className="span-2">
            SSH tunnel
            <select value={form.jumpHostId ?? ""} onChange={(e) => set("jumpHostId", e.target.value || null)}>
              <option value="">None (connect directly)</option>
              {jumpHostOptions(connections, connection?.id ?? null).map((c) => (
                <option key={c.id} value={c.id}>
                  {c.name} ({c.username ? `${c.username}@` : ""}
                  {c.host}:{c.port})
                </option>
              ))}
            </select>
            <span className="hint">
              Carries the {form.protocol === "vnc" ? "VNC" : "Telnet"} session inside a saved SSH connection (and its
              jump hosts), whose host key is checked as usual. The host and port above are reached from the SSH server:
              use localhost when the {form.protocol === "vnc" ? "VNC" : "Telnet"} server runs on it.
            </span>
          </label>
        )}

        {form.protocol === "telnet" && !(form.jumpHostId && isLoopback(form.host)) && (
          <p className="warning span-2" role="alert">
            {form.jumpHostId
              ? `The SSH tunnel encrypts the way to its server, but from there to ${form.host || "the device"} Telnet is ` +
                "not encrypted."
              : "Telnet is not encrypted and cannot tell you which device answered. Anyone on the network path can read " +
                "and change the session, including the password you type. Use SSH if the device has it, or choose an " +
                "SSH tunnel above."}
          </p>
        )}

        {form.protocol === "vnc" && form.cryptoProfile === "legacy" && !form.jumpHostId && (
          <p className="warning span-2" role="alert">
            TLS is still used when the server offers it. Otherwise the session, including everything typed, crosses the
            network unencrypted, and the password is protected only by a weak DES challenge (and only its first 8
            characters count). Use it on a trusted network, or choose an SSH tunnel above to encrypt it.
          </p>
        )}

        {form.protocol === "vnc" && form.cryptoProfile === "legacy" && form.jumpHostId && !isLoopback(form.host) && (
          <p className="warning span-2" role="alert">
            The SSH tunnel encrypts the way to its server, but from there to {form.host || "the VNC server"} plain VNC
            is still unencrypted. If the VNC server runs on the SSH server, set the host to localhost.
          </p>
        )}

        {form.protocol === "ssh" && (
          <label className="check span-2">
            <input
              type="checkbox"
              checked={form.x11Forwarding}
              onChange={(e) => set("x11Forwarding", e.target.checked)}
            />
            <span>
              Forward X11 (run graphical programs from the server on this computer)
              <span className="hint check-hint">
                Needs a local X server: VcXsrv or Xming on Windows (display localhost:0), XQuartz on macOS, or your
                desktop's X/XWayland on Linux. The server needs X11Forwarding yes and xauth.
              </span>
            </span>
          </label>
        )}

        {form.protocol === "ssh" && form.x11Forwarding && (
          <p className="warning span-2" role="alert">
            Programs on the server can see your other windows on this X display and read what you type into them. Turn
            this on only for servers you trust.
          </p>
        )}

        {(form.protocol === "rdp" || form.protocol === "vnc") && (
          <label className="span-2">
            Desktop scaling
            <select
              value={form.desktopScaling}
              onChange={(e) => set("desktopScaling", e.target.value as DesktopScaling)}
            >
              <option value="fit">Fit to window</option>
              <option value="actual">Actual size (1:1), with scrollbars</option>
            </select>
            <span className="hint">
              {form.desktopScaling === "fit"
                ? "The desktop is scaled to the window, and the server is asked to resize it to match when the window changes size."
                : "The desktop keeps its own size and is shown pixel for pixel; scroll with the scrollbars or Shift+wheel."}{" "}
              You can switch while connected with the zoom buttons.
            </span>
          </label>
        )}

        {(form.protocol === "rdp" || form.protocol === "vnc") && (
          <label className="check span-2">
            <input
              type="checkbox"
              checked={form.sharedClipboard}
              onChange={(e) => set("sharedClipboard", e.target.checked)}
            />
            <span>
              Share clipboard (text)
              <span className="hint check-hint">
                Text copied on the remote desktop is put on this computer's clipboard. Text copied here is offered to the
                remote desktop when you connect and whenever you click into it.{" "}
                {form.protocol === "vnc" && "VNC carries only Latin-1 text; other characters arrive as \"?\"."}
              </span>
            </span>
          </label>
        )}

        {(form.protocol === "rdp" || form.protocol === "vnc") && form.sharedClipboard && (
          <p className="warning span-2" role="alert">
            The server can read whatever you copy on this computer while the desktop has focus, passwords included, and
            can change your clipboard. Turn this on only for servers you trust.
          </p>
        )}

        <label className="span-2">
          Notes
          <textarea rows={4} maxLength={10000} value={form.notes} onChange={(e) => set("notes", e.target.value)} />
        </label>
      </div>

      <footer className="editor-foot">
        <button type="button" onClick={props.onCancel}>
          Cancel
        </button>
        <button type="submit" className="primary" disabled={busy}>
          {connection ? "Save" : "Create"}
        </button>
      </footer>

      {askSave && connection && (
        <ModalOverlay labelledBy="save-first-title">
          <div className="dialog">
            <h3 id="save-first-title">Save changes before connecting?</h3>
            <p>
              {connection.name} has unsaved changes. Connecting without saving uses the settings that were last saved.
            </p>
            <div className="editor-foot">
              <button type="button" onClick={() => setAskSave(false)}>
                Cancel
              </button>
              <button
                type="button"
                onClick={() => {
                  setAskSave(false);
                  props.onConnect(connection);
                }}
              >
                Connect without saving
              </button>
              <button type="button" className="primary" autoFocus onClick={() => void saveAndConnect()}>
                Save and connect
              </button>
            </div>
          </div>
        </ModalOverlay>
      )}
    </form>
  );
}

/** The line settings of a serial connection; they must match the device's. */
function SerialFields(props: { settings: SerialSettings; onChange: (change: Partial<SerialSettings>) => void }) {
  const { settings: s, onChange } = props;
  return (
    <>
      <label>
        Speed (baud)
        <input
          required
          type="number"
          min={50}
          max={12000000}
          list="baud-rates"
          value={s.baudRate}
          onChange={(e) => onChange({ baudRate: Number(e.target.value) })}
        />
        <datalist id="baud-rates">
          {BAUD_RATES.map((b) => (
            <option key={b} value={b} />
          ))}
        </datalist>
        <span className="hint">Most console ports use 9600 or 115200, with 8 data bits, no parity and 1 stop bit.</span>
      </label>
      <label>
        Data bits
        <select value={s.dataBits} onChange={(e) => onChange({ dataBits: Number(e.target.value) })}>
          {[8, 7, 6, 5].map((n) => (
            <option key={n}>{n}</option>
          ))}
        </select>
      </label>
      <label>
        Parity
        <select value={s.parity} onChange={(e) => onChange({ parity: e.target.value as SerialSettings["parity"] })}>
          <option value="none">None</option>
          <option value="even">Even</option>
          <option value="odd">Odd</option>
        </select>
      </label>
      <label>
        Stop bits
        <select value={s.stopBits} onChange={(e) => onChange({ stopBits: Number(e.target.value) })}>
          <option>1</option>
          <option>2</option>
        </select>
      </label>
      <label>
        Flow control
        <select
          value={s.flowControl}
          onChange={(e) => onChange({ flowControl: e.target.value as SerialSettings["flowControl"] })}
        >
          <option value="none">None</option>
          <option value="rtscts">RTS/CTS (hardware)</option>
          <option value="xonxoff">XON/XOFF (software)</option>
        </select>
      </label>
    </>
  );
}

/** A window-wide modal overlay; its own component so the focus it returns to is the one from when it opened. */
function ModalOverlay({ labelledBy, children }: { labelledBy: string; children: ReactNode }) {
  const trap = useModalFocus();
  return (
    <div className="overlay overlay-window" role="dialog" aria-modal="true" ref={trap} aria-labelledby={labelledBy}>
      {children}
    </div>
  );
}
