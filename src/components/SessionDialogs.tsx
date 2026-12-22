import { useState, type FormEvent } from "react";
import { useModalFocus } from "../lib/modalFocus";
import type { HostKeyRequest, SecretRequest } from "../lib/ipc";

export type SecretKind = "password" | "passphrase" | "pin";

const SECRET_LABELS: Record<SecretKind, string> = {
  password: "Password",
  passphrase: "Key passphrase",
  pin: "Smart-card PIN",
};

/** Trust prompt for an SSH host key or (with `noun="certificate"`) an RDP server certificate. */
export function HostKeyDialog({
  request,
  onAnswer,
  noun = "host key",
}: {
  request: HostKeyRequest;
  onAnswer: (accept: boolean) => void;
  noun?: "host key" | "certificate";
}) {
  const changed = request.status === "changed";
  /** Jump hosts are named, so it is clear which hop of the way is asking. */
  const server = request.jumpHost
    ? `jump host "${request.jumpHost}" (${request.host}:${request.port})`
    : `${request.host}:${request.port}`;
  // A changed key needs an explicit acknowledgement before it can replace the trusted one.
  const trap = useModalFocus();
  const [verified, setVerified] = useState(false);
  return (
    <div className="overlay" role="dialog" aria-modal="true" ref={trap} aria-labelledby="hostkey-title">
      <div className={`dialog ${changed ? "dialog-danger" : ""}`}>
        <h3 id="hostkey-title">
          {changed
            ? `${noun === "certificate" ? "Certificate" : "Host key"} has changed`
            : request.jumpHost
              ? "Unknown jump host"
              : "Unknown host"}
        </h3>
        {changed ? (
          <p className="error">
            The {noun} presented by {server} does not match the trusted {noun}. This can mean someone
            is intercepting the connection, or the server was reinstalled. Only continue if you have confirmed the new
            fingerprint with the server's administrator.
          </p>
        ) : (
          <p>
            This is the first connection to {server}. Check that the fingerprint matches the
            server's before trusting it.
          </p>
        )}
        <dl className="fingerprints">
          {changed && (
            <>
              <dt>Trusted</dt>
              {request.knownFingerprints.map((fp) => (
                <dd key={fp}>
                  <code>{fp}</code>
                </dd>
              ))}
            </>
          )}
          <dt>{changed ? "Presented" : "Fingerprint"}</dt>
          <dd>
            <code>
              {request.algorithm} {request.fingerprint}
            </code>
          </dd>
        </dl>
        {changed && (
          <label className="check">
            <input type="checkbox" checked={verified} onChange={(e) => setVerified(e.target.checked)} />I have
            verified the new fingerprint with the server's administrator
          </label>
        )}
        <div className="editor-foot">
          {changed ? (
            <>
              <button type="button" className="primary" autoFocus onClick={() => onAnswer(false)}>
                Cancel
              </button>
              <button type="button" className="danger" disabled={!verified} onClick={() => onAnswer(true)}>
                Replace {noun === "certificate" ? "certificate" : "key"} and connect
              </button>
            </>
          ) : (
            <>
              <button type="button" onClick={() => onAnswer(false)}>
                Cancel
              </button>
              <button type="button" className="primary" onClick={() => onAnswer(true)}>
                Trust and connect
              </button>
            </>
          )}
        </div>
      </div>
    </div>
  );
}

export function SecretDialog(props: {
  kind: SecretKind;
  message: string | null;
  /** Names who is asking when it is not the connection itself (a jump host). */
  title?: string;
  /** Also asks for the username, starting from this one (RDP). */
  username?: string;
  onSubmit: (secret: string, username: string | null) => void;
  onCancel: () => void;
}) {
  const trap = useModalFocus();
  // Lives only while the dialog is open; cleared before it is sent.
  const [value, setValue] = useState("");
  const [username, setUsername] = useState(props.username ?? "");
  const askUsername = props.username !== undefined;
  const label = SECRET_LABELS[props.kind];

  function submit(e: FormEvent) {
    e.preventDefault();
    const secret = value;
    setValue("");
    props.onSubmit(secret, askUsername ? username.trim() : null);
  }

  return (
    <div className="overlay" role="dialog" aria-modal="true" ref={trap} aria-labelledby="secret-title">
      <form className="dialog secret-form" onSubmit={submit} autoComplete="off">
        <h3 id="secret-title">{props.title ?? (askUsername ? "Sign in" : label)}</h3>
        {props.message && <p className="muted">{props.message}</p>}
        {askUsername && (
          <label>
            Username
            <input
              maxLength={255}
              spellCheck={false}
              autoCapitalize="off"
              value={username}
              onChange={(e) => setUsername(e.target.value)}
              autoFocus={!props.username}
              required
            />
          </label>
        )}
        <label>
          {/* Alone, the field is named by the dialog's title. */}
          {askUsername && label}
          <input
            type="password"
            aria-label={label}
            value={value}
            onChange={(e) => setValue(e.target.value)}
            autoFocus={!askUsername || !!props.username}
          />
        </label>
        <p className="hint">
          {props.kind === "pin"
            ? "Unlocks the card until it is removed or you lock smart cards; the PIN itself is not kept or saved."
            : askUsername
              ? "Used for this session only; neither is saved. For a domain account, enter DOMAIN\\user or user@domain."
              : "Used for this connection only; it is not saved."}
        </p>
        <div className="editor-foot">
          <button type="button" onClick={props.onCancel}>
            Cancel
          </button>
          <button type="submit" className="primary">
            Connect
          </button>
        </div>
      </form>
    </div>
  );
}

/** A jump host (or a VNC connection's SSH tunnel) needs a secret it has not saved, or the
 * saved one was rejected. The answer goes straight back to the backend. */
export function JumpSecretDialog({
  request,
  onAnswer,
}: {
  request: SecretRequest;
  onAnswer: (secret: string | null) => void;
}) {
  const what = request.kind === "pin" ? "PIN" : request.kind;
  return (
    <SecretDialog
      key={`${request.connectionName}:${request.kind}:${request.message ?? ""}`}
      kind={request.kind}
      title={`${SECRET_LABELS[request.kind]} for jump host "${request.connectionName}"`}
      message={request.message ?? `${request.connectionName} (${request.host}) has no saved ${what}.`}
      onSubmit={(secret) => onAnswer(secret)}
      onCancel={() => onAnswer(null)}
    />
  );
}
