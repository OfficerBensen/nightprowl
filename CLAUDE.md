\# Nightprowl — project brief



\## What this is

A cross-platform desktop remote-connection manager (Windows, Linux, macOS) built with Tauri 2 and Rust.

It saves connections, opens many sessions at once in tabs, and supports SSH, SFTP file transfer, RDP, VNC, Telnet, serial ports, WSL shells (Windows) and local shells (PowerShell and others).

Single user, local only. No cloud sync, no telemetry.



\## Stack

\- Tauri 2, Rust stable, tokio runtime

\- Frontend: React + TypeScript + Vite

\- Terminal: xterm.js (@xterm/xterm) with the fit and web-links addons

\- SSH: russh with the aws-lc-rs crypto backend and the kex-mlkem feature

\- SFTP: russh-sftp, over the same SSH connection as the terminal

\- Storage: SQLite via rusqlite, schema changes as numbered SQL migrations

\- Secrets: keyring crate (Windows Credential Manager, macOS Keychain, Linux Secret Service)

\- RDP: IronRDP. VNC: our own RFB client in vnc/ (no crate offered VeNCrypt with our certificate policy); flate2 for ZRLE, des for VNC auth

\- Serial: serial2-tokio (no libudev, unlike serialport). WSL and local shells: portable-pty (ConPTY on Windows, a pseudoterminal on Unix; both APIs need unsafe code). Telnet: our own client in telnet/

\- Smart cards: cryptoki (PKCS#11) for SSH keys on CAC/PIV cards; pcsc + ironrdp-rdpdr for RDP smart-card redirection



\## Features

\- Saved connections: name, protocol, host, port, username, auth method, folder, tags, notes, per-connection crypto profile

\- Folder tree + search; duplicate, edit, delete; import/export as JSON without secrets

\- Many concurrent sessions, each in its own tab; tabs can be closed, reordered and reconnected

\- SSH: password, private key (with passphrase), ssh-agent, and smart-card (CAC/PIV) auth; terminal resize; copy/paste

\- SFTP: browse remote dirs, upload and download files and folders, progress, cancel, overwrite prompt

\- Host key verification with a known\_hosts store and a clear first-connect / key-changed prompt

\- Smart cards: SSH login with the card's PIV Authentication key; RDP smart-card redirection so the remote Windows session sees the local reader

\- Telnet (unencrypted, with a warning; optional SSH tunnel), serial ports, WSL shells and local shells in the same terminal tabs

\- SSH X11 forwarding, per connection and off by default (ssh/x11.rs): OpenSSH-style fake cookie, swapped for the real Xauthority cookie on the local side; turned off on import. Windows builds bundle VcXsrv (ssh/xserver.rs, fetched by scripts/fetch-vcxsrv.ps1 into src-tauri/vendor/), started on first use when DISPLAY is unset with a random -auth cookie, never -ac

\- Appearance (src/lib/appearance.ts, localStorage): light/dark mode following the system by default, palettes per mode, accent color, window and terminal text size (Ctrl +/-/0)



\## Security rules (non-negotiable)

\- Never store passwords, passphrases or private keys in SQLite, config files, logs or frontend state. SQLite holds only a keyring reference.

\- Never log secrets or full session output. Logs record connect/disconnect, algorithms negotiated, and errors.

\- Default SSH algorithm set is modern-only (see Crypto). Legacy algorithms only via an explicit per-connection Legacy profile that shows a warning.

\- Reject a changed host key by default; the user must confirm replacing it.

\- Zero secret buffers after use where the crate allows (zeroize).

\- Never store or log a smart-card PIN. Prompt for it, keep it in memory only for that card session, and clear it on card removal or app lock.

\- Private keys on a card never leave the card; all signing happens on the card through PKCS#11.

\- Tauri capabilities: grant only the commands and plugins the app uses. Strict CSP in tauri.conf.json.



\## Crypto (SSH)

Modern profile, in preference order:

\- Key exchange: mlkem768x25519-sha256, curve25519-sha256, ecdh-sha2-nistp384, ecdh-sha2-nistp256; strict KEX (Terrapin mitigation) on

\- Ciphers: chacha20-poly1305@openssh.com, aes256-gcm@openssh.com, aes128-gcm@openssh.com, aes256-ctr

\- MACs (only for CTR): hmac-sha2-512-etm@openssh.com, hmac-sha2-256-etm@openssh.com

\- Host keys / user keys: ssh-ed25519, ecdsa-sha2-nistp256/384/521, rsa-sha2-512, rsa-sha2-256

FIPS profile: NIST curves, AES-GCM, ecdsa/rsa-sha2 only; mlkem1024nistp384-sha384 first if the kex-mlkem-nistp feature is enabled.

Legacy profile: adds CBC ciphers, SHA-1 MACs/KEX and ssh-rsa for old network gear. Off by default.

Show the negotiated algorithms in the session tab's info panel.



\## Architecture rules

\- Rust backend owns all network I/O. The frontend never opens sockets.

\- A SessionManager holds sessions in a map keyed by UUID. Each session runs in its own tokio task.

\- Terminal output goes to the frontend as Tauri events (session:{id}:data); input, resize and close are Tauri commands.
- RDP and VNC frames go to the frontend over a Tauri Channel as raw bytes (see rdp/frames.rs), not as JSON events; status and certificate prompts use the session:{id}:* events.
- Pop-out desktops: open_desktop_window opens a window labelled desktop-{session id} (capabilities/desktop-window.json, a smaller command set than main), which calls attach_desktop to swap the session's frame sink (SharedFrames) to its own Channel without reconnecting; the window being destroyed closes the session (lib.rs). Its last normal place (physical pixels, maximized flag) is tracked on move/resize and saved per connection when it closes (commands/desktop_window.rs, db/window_geometry.rs, not exported); the next pop-out opens there only if its title bar is still on a screen.
- RDP and VNC (VeNCrypt) server certificates (tls.rs, db/tls_certs.rs): OS-trusted ones are accepted, others are pinned on first connect (like host keys); trust is decided before any credential is sent (CredSSP, VNC auth or Plain).
- VNC requires VeNCrypt with an X.509 subtype by default; anonymous TLS is never used. Plain VNC auth or no auth only with the connection's Legacy profile ("Allow unencrypted"), which shows a warning in the editor and a "Not encrypted" badge on the tab.

\- SFTP operations run on a separate SSH channel so transfers never block the terminal.
- SSH jump hosts (ProxyJump): an SSH/SFTP connection's jump_host_id names another saved SSH connection, which may have its own (repo::jump_chain refuses loops and more than 8 hops; deleting a jump host or making it non-SSH lets its users connect directly; import relinks them by export id). Each hop is a full SSH connection inside a direct-tcpip channel of the one before (ssh/client.rs, session/mod.rs), with its own crypto profile, host-key check (the prompt names the jump host) and auth with its own stored secret. A missing or rejected hop secret is asked for mid-connection (session:{id}:secret, answer_secret) and goes straight back to the backend; the frontend keeps none. Hop errors use kind "jump_host" so the tab never asks for the target's password instead. VNC connections use jump_host_id as their SSH tunnel (see below); RDP connects directly.
- SSH port forwards (db port_forwards table, ssh/forward.rs, ssh/socks.rs): saved per SSH/SFTP connection, started once the session is authenticated and stopped with it (dropping `Forwards` aborts the listeners). Local and SOCKS listen here (loopback by default; other addresses warn in the editor) and open direct-tcpip channels; SOCKS is SOCKS5 no-auth CONNECT only. Remote forwards are asked for with tcpip-forward, and ClientHandler accepts forwarded-tcpip channels only for a forward in `RemoteRoutes` (jump hosts' handlers have none). A forward that fails is reported in the Connected status and the terminal; the session goes on. At most 256 connections per forward. Traffic is never logged. Import keeps forwards but turns them off.
- VNC over SSH: a VNC connection's jump_host_id names the SSH connection to tunnel through (its own jump hosts included). session::Tunnel opens the hops (shared with SSH sessions, prompts and all), and net::open_stream opens the VNC connection as a direct-tcpip channel from the last one instead of TCP. The VNC security rules do not change (plain VNC still needs "Allow unencrypted"); VncInfo.tunnel lists the hops, so the tab and pop-out show "SSH tunnel" rather than "Not encrypted". The VNC integration test reaches the VNC container from the SSH container over a shared Docker network.

\- All Tauri commands return Result<T, AppError> with a serializable error type; no unwrap/expect outside tests.

\- Modules: db/, secrets/, ssh/, sftp/, session/, rdp/, vnc/, telnet/, smartcard/, commands/; net.rs, serial.rs, console.rs, wsl.rs, local_shell.rs.
- Smart cards (smartcard/): the PKCS#11 module path is an app setting (db/settings.rs, app_settings table), set only from Settings > Smart cards and never imported, because loading a module runs its code; empty means auto-detect OpenSC/ActivClient. The PIN is used once for C_Login and zeroized; the logged-in PKCS#11 session is the "card session". A watcher thread closes it when the card is removed, and lock_smart_cards (the app lock) logs out of all cards.
- Telnet, serial and WSL (telnet/, serial.rs, wsl.rs; Control::Terminal in session/mod.rs, open_terminal_session): the same events, input and resize commands as SSH, auth method `none`, no stored secret; sign-in happens in the terminal. `host` holds the serial port or the distribution (empty: the default one) and `port` is 0 for those two; db/models.rs checks both strictly (COMn or /dev/...; letters, digits, dot, dash, underscore), because they become a device path and wsl.exe arguments. Never add a saved command to run.
- Telnet (telnet/protocol.rs has no I/O): never starts a negotiation, answers only changes, refuses unknown options. The server not echoing means local echo, and line editing here until it suppresses go-ahead; the line buffer is zeroized. jump_host_id is its SSH tunnel, opened like VNC's (net::open_stream is shared). Always a "Not encrypted" badge unless tunnelled to loopback; `badge-plain` keeps it visible in narrow panes.
- Serial: writes and breaks are queued beside reading, since flow control can hold them back. An unplugged adapter is `connection_lost`; a port that cannot be opened is `port_unavailable`, which reconnecting retries like `network`. A port opens only once, so no split panes.
- WSL: wsl.exe by its full System32 path in a ConPTY (console.rs). ConPTY asks for the cursor position before it shows anything, so `connected` is sent before the first output and xterm.js answers; tests must answer themselves. Exit codes above 255 are wsl.exe's own failure. Offered in the editor only on Windows.
- Local shells (protocol `shell`, local_shell.rs; console.rs runs the program and is shared with WSL): `host` holds only a kind (LocalShell: default, powershell, pwsh, cmd), never a path or command, so an import cannot choose a program; one that does not exist here fails with `unsupported`. PowerShell 7 is looked for in its installers' fixed places, never in PATH. Unix: a login shell (apps started from the desktop lack the user's PATH), and an AppImage's own variables are taken out of its environment. On Unix, dropping portable-pty's writer types a newline and Ctrl+D, which would run a half-typed command, so closing hangs up the shell (SIGHUP) first and lets go of the input only once it has ended.
- Shared clipboard (clipboard.rs, arboard; rdp/clipboard.rs over CLIPRDR; ServerCutText/ClientCutText in vnc/): text only, per connection (shared_clipboard, off by default, turned off on import). The backend reads and writes the OS clipboard itself; clipboard text never reaches the frontend or the logs, and copies it keeps are zeroized. Remote to local whenever the server announces a copy; local to remote only when the desktop gets focus (desktop_clipboard_sync).
- Automatic reconnect (src/lib/reconnect.ts): a connected session whose network goes away fails with error kind `connection_lost` (ssh/client.rs SessionError::after_connect / connection_lost): SSH when the channel vanishes without a close or exit status, or a write fails; RDP/VNC on a network error once active, or VNC when its SSH tunnel died. Only that kind starts the countdown (5, 10, 20, 30, 30 s); a `network` failure while reconnecting retries, anything else stops. Tabs only, not pop-out windows; no secret is kept for it.
- Terminal extras: split panes (src/lib/layout.ts): App keeps sessions in one flat list and tabs as pages holding a layout tree; panes are placed with absolute CSS from that tree so splitting or closing a pane never remounts another's TerminalTab. Splits open another session of the same connection. Broadcast (src/lib/broadcast.ts): an in-memory group of terminal ids; a connected member's typing goes to every member's own send, never logged or saved. Snippets (db/snippets.rs, migration 0012, src/lib/snippets.ts): plain text in SQLite, typed through term.paste so they follow broadcast; not exported, never logged.
- Connection order (migration 0013, connections.position, counted within one folder or Ungrouped): move_connection sets folder and position in one transaction and never touches other fields or secrets; new and imported connections, and those of a deleted folder, go to the end, a duplicate after its original. list_connections orders by position, so lists not grouped by folder (search results, jump host pickers) sort by name. The sidebar drags with pointer events (src/lib/rowDrag.ts), not HTML5 drag and drop, which Tauri's file-drop handling blocks on Windows; src/lib/connectionOrder.ts has the move logic. Folders are alphabetical and cannot be dragged.
- Quick connect (src/components/QuickConnect.tsx, src/lib/connectionSearch.ts, shared with the sidebar search): Ctrl+K from App's window keydown, skipped inside .xterm (Ctrl+K is the shell's; TerminalTab lets Ctrl+Shift+K through) and .desktop-canvas; not over another .overlay-window. Recent connections are ids only, in localStorage; the start page lists them too (one click connects). A typed address that no saved connection has (unsavedHost) gets a last row that opens the editor filled in; nothing is saved or connected until the user does it there.
- Settings (src/components/SettingsDialog.tsx): one dialog with a section list; a new section is an entry in SECTIONS with an icon and a panel component. Known hosts and Smart cards live there; Import/Export are in the sidebar under the search box.
- Update check and issue reports (github.rs, commands/github.rs, AboutDialog, ReportIssueDialog): the only network traffic besides the user's own connections. One anonymous GET for the public release list, over tls::connect_trusted (OS trust store only, no pinning prompt) with a small HTTP/1.1 reader instead of an HTTP crate; no version or identifier is sent, no proxy support. Manual, or at startup only when the startup_update_check app setting is on (off by default). The answer is untrusted: only strict vX.Y.Z tags count, drafts and pre-releases are skipped, notes are shown as plain text. open_project_page takes a page name, never a URL, and builds the address from the fixed repo or website (nightprowl.dev). An issue starts with the app version, OS and CPU type only, shown to the user first; never add connection details, output or logs, and never embed a token. No in-app download or install. GitHub answers 404 while the repo is private.
- Release signing (.github/workflows/release.yml, README "Code signing"): only when the repo has the signing secrets; a platform with some but not all of them fails. Windows: scripts/setup-windows-signing.ps1 writes a Tauri config merged with `tauri build --config` (never in tauri.conf.json, so local builds stay unsigned): either a signCommand running scripts/sign-windows.ps1 (signtool + Microsoft's Artifact Signing dlib from NuGet, pinned by SHA-512) or certificateThumbprint. Tauri signs every unsigned PE it bundles, VcXsrv included (in place in vendor/), and re-signs nightprowl.exe per installer; the workflow checks the files unpacked from the installers. macOS: Tauri's own APPLE_* signing and API-key notarization; src-tauri/Entitlements.plist adds only disable-library-validation, for PKCS#11 modules. Secrets never go in the config file or logs.
- RDP smart-card connections use TLS only (no NLA): the reader is redirected over RDPDR through our PC/SC backend (rdp/scard.rs), and the user enters the PIN on the server's sign-in screen; APDUs are never logged. RDPDR needs the RDPSND channel too (a no-op backend). Linux builds need libpcsclite-dev.



\## Conventions

\- cargo fmt and cargo clippy -- -D warnings must pass; npm run lint must pass

\- Unit tests for db, secrets and crypto-profile logic; integration tests against a local OpenSSH container

\- Explain any new dependency (why it, what it pulls in) before adding it; after any dependency change run `npm run notices` and commit THIRD-PARTY-NOTICES.txt (CI checks it; scripts/generate-notices.mjs). License: MIT OR Apache-2.0

\- Small commits, one feature each; update the Progress section at the end of each phase



\## Progress

\- \[x] Phase 0 — scaffold

\- \[x] Phase 1 — connection store + secrets

\- \[x] Phase 2 — SSH sessions in tabs

\- \[x] Phase 3 — SFTP file transfer

\- \[x] Phase 4 — crypto profiles + host keys hardening

\- \[x] Phase 5 — RDP

\- \[x] Phase 6 — VNC + polish

\- \[x] Phase 7 — smart cards (CAC/PIV)

\- \[x] Phase 8 — standalone app: `npm run tauri build` makes a self-contained release exe (frontend and migrations embedded) and installers (Windows NSIS per-user + MSI with the WebView2 bootstrapper; Linux deb/rpm/AppImage depend on pcsc-lite; macOS app/dmg). Unsigned.


\## Release 0.3.0 — done

All of these shipped in 0.3.0.

\- \[x] Shared clipboard for RDP and VNC, opt-in per connection (clipboard contents can hold secrets; never log them)

\- \[x] Full screen for pop-out desktop windows (F11 and a button)

\- \[x] Desktop scaling choice: fit to window (today's behavior) or 1:1 with scrollbars

\- \[x] Pop-out windows remember their size and position per connection

\- \[x] SSH jump hosts (ProxyJump), with host-key checks on every hop

\- \[x] SSH port forwarding (local, remote, SOCKS), saved per connection

\- \[x] Offer "tunnel over SSH" for unencrypted VNC connections (builds on port forwarding)

\- \[x] Automatic reconnect with a short countdown when a session drops

\- \[x] Code signing for release builds (Windows Authenticode, macOS Developer ID + notarization)

\- \[x] Terminal extras: split panes, type into several SSH tabs at once, saved command snippets

\- \[x] Quick connect: Ctrl+K box that searches saved connections and opens one


\## Release 0.5.0 — done

\- \[x] Telnet, serial port and WSL connections

\## Release 0.6.0 — done

\- \[x] Local shell connections (PowerShell, Command Prompt, the user's own shell)

\- \[x] Settings dialog, recent connections on the start page, Import/Export in the sidebar, adding a host from Quick connect
