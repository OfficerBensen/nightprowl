import { isLoopback, type ForwardKind, type PortForward } from "../lib/ipc";
import { CloseIcon } from "./icons";

/** Same limit as `MAX_PORT_FORWARDS` in src-tauri/src/db/models.rs. */
const MAX_FORWARDS = 32;

const KIND_LABELS: Record<ForwardKind, string> = {
  local: "Local",
  remote: "Remote",
  dynamic: "SOCKS",
};

const KIND_HINTS: Record<ForwardKind, string> = {
  local: "Listens on this computer; connections go to the destination from the server.",
  remote: "The server listens; connections come back here and go to the destination from this computer.",
  dynamic: "A SOCKS5 proxy on this computer; each connection goes out from the server to wherever the program asks.",
};

interface Props {
  forwards: PortForward[];
  onChange: (forwards: PortForward[]) => void;
}

const newForward = (): PortForward => ({
  kind: "local",
  bindAddress: "",
  bindPort: 0,
  targetHost: "localhost",
  targetPort: 0,
  enabled: true,
});

/** A port field: empty shows as "", anything else is clamped to a port number. */
function parsePort(text: string): number {
  const n = Number.parseInt(text, 10);
  return Number.isFinite(n) ? Math.min(Math.max(n, 0), 65535) : 0;
}

/** Why a forward that listens beyond loopback is risky, or null. */
function exposure(f: PortForward): string | null {
  if (isLoopback(f.bindAddress)) return null;
  switch (f.kind) {
    case "local":
      return `Other computers that can reach ${f.bindAddress} can use this forward to reach ${f.targetHost || "the destination"} through the server.`;
    case "dynamic":
      return `Anyone who can reach ${f.bindAddress} can use the server as a proxy, with no password.`;
    case "remote":
      return `Anyone who can reach the server can connect to ${f.targetHost || "the destination"} from this computer (the server also needs GatewayPorts).`;
  }
}

/** The port forwards of an SSH connection, edited as rows. */
export function PortForwardsEditor({ forwards, onChange }: Props) {
  const update = (i: number, patch: Partial<PortForward>) =>
    onChange(forwards.map((f, j) => (j === i ? { ...f, ...patch } : f)));
  const remove = (i: number) => onChange(forwards.filter((_, j) => j !== i));

  return (
    <fieldset className="forwards span-2">
      <legend>Port forwarding</legend>
      {forwards.length === 0 ? (
        <p className="hint">
          None. Local forwards reach services behind the server, remote forwards let the server reach this computer,
          and SOCKS works as a proxy for browsers and other programs.
        </p>
      ) : (
        <div className="forward-rows">
          <div className="forward-row forward-head" aria-hidden="true">
            <span>Type</span>
            <span>Listen on</span>
            <span>Port</span>
            <span>Destination</span>
            <span>Port</span>
            <span>On</span>
            <span />
          </div>
          {forwards.map((f, i) => {
            const n = i + 1;
            const warn = f.enabled ? exposure(f) : null;
            return (
              <div key={i} className="forward-item">
                <div className={`forward-row${f.enabled ? "" : " off"}`}>
                  <select
                    aria-label={`Forward ${n} type`}
                    title={KIND_HINTS[f.kind]}
                    value={f.kind}
                    onChange={(e) => update(i, { kind: e.target.value as ForwardKind })}
                  >
                    {(Object.keys(KIND_LABELS) as ForwardKind[]).map((k) => (
                      <option key={k} value={k}>
                        {KIND_LABELS[k]}
                      </option>
                    ))}
                  </select>
                  <input
                    aria-label={`Forward ${n} listen address`}
                    placeholder={f.kind === "remote" ? "localhost (server)" : "127.0.0.1"}
                    value={f.bindAddress}
                    onChange={(e) => update(i, { bindAddress: e.target.value })}
                  />
                  <input
                    aria-label={`Forward ${n} listen port`}
                    inputMode="numeric"
                    placeholder={f.kind === "remote" ? "auto" : "port"}
                    value={f.bindPort || ""}
                    onChange={(e) => update(i, { bindPort: parsePort(e.target.value) })}
                  />
                  {f.kind === "dynamic" ? (
                    <span className="forward-socks">SOCKS5, destination chosen by each program</span>
                  ) : (
                    <>
                      <input
                        aria-label={`Forward ${n} destination host`}
                        placeholder="host"
                        value={f.targetHost}
                        onChange={(e) => update(i, { targetHost: e.target.value })}
                      />
                      <input
                        aria-label={`Forward ${n} destination port`}
                        inputMode="numeric"
                        placeholder="port"
                        value={f.targetPort || ""}
                        onChange={(e) => update(i, { targetPort: parsePort(e.target.value) })}
                      />
                    </>
                  )}
                  <input
                    type="checkbox"
                    aria-label={`Forward ${n} on`}
                    checked={f.enabled}
                    onChange={(e) => update(i, { enabled: e.target.checked })}
                  />
                  <button type="button" className="forward-remove" aria-label={`Remove forward ${n}`} onClick={() => remove(i)}>
                    <CloseIcon />
                  </button>
                </div>
                {warn && (
                  <p className="warning" role="alert">
                    {warn}
                  </p>
                )}
              </div>
            );
          })}
        </div>
      )}
      <div className="forward-foot">
        <button type="button" disabled={forwards.length >= MAX_FORWARDS} onClick={() => onChange([...forwards, newForward()])}>
          Add forward
        </button>
        <span className="hint">
          Forwards start with the session and stop when it closes. The remote listen port can be left empty for the
          server to choose; the session&apos;s Info panel shows which one it chose.
        </span>
      </div>
    </fieldset>
  );
}
