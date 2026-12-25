# Nightprowl

A free, open-source remote connection manager for Windows, Linux and macOS. Save your connections, open many sessions at once in tabs, and work over SSH, SFTP, RDP, VNC, Telnet, serial ports, WSL and local shells such as PowerShell from one window.

Nightprowl is single-user and local only: no account, no cloud sync, no telemetry. Apart from the servers you connect to, it contacts only GitHub, and only to check for updates: when you ask, or at startup if you turn that on. Passwords and passphrases live in your operating system's keyring, never in the app's database.

**[Website](https://nightprowl.dev)** · **[Download](https://nightprowl.dev/download)**

Built with [Tauri 2](https://tauri.app) and Rust, with a React + TypeScript frontend.

[![CI](https://github.com/OfficerBensen/nightprowl/actions/workflows/ci.yml/badge.svg)](https://github.com/OfficerBensen/nightprowl/actions/workflows/ci.yml)

## Features

**Connections**
- Saved connections with name, protocol, host, port, username, auth method, folder, tags, notes and a per-connection crypto profile
- Folder tree with search; duplicate, edit and delete
- Drag a connection to reorder it, put it in a folder or take it out to Ungrouped (Esc cancels), or press **Ctrl+Shift+PageUp/PageDown** on the focused one; the order is saved. Dragging is off while searching
- Quick connect: **Ctrl+K** (**Ctrl+Shift+K** in a terminal) or **Quick connect** in the app bar or on the start page finds a saved connection as you type and opens it; recently opened ones come first. Type a host name or IP address that is not saved (also `user@host:port`) to add it as a new connection
- **Home** (or the logo) goes back to the start page; open sessions stay in their tabs. It lists your recent connections; click one to open it
- Drag the connection list's right edge to resize it (double-click it to reset); the width is remembered
- **Import** and **Export**, under the search box, read and write JSON (secrets are never exported)

**Sessions**
- Many concurrent sessions, each in its own tab; close, reorder (drag, or **Ctrl+Shift+PageUp/PageDown** on a focused tab) and reconnect tabs; in the tab bar, the arrow keys, **Home** and **End** move between tabs and **Delete** closes the focused one
- After a session ends, press **R** to reconnect or **Enter** to close the tab
- A tab that loses its connection reconnects on its own after a short countdown (**Esc** stops it)

**SSH**
- Password, private key (with passphrase), ssh-agent and smart-card (CAC/PIV) auth
- xterm.js terminal with resize, copy/paste and clickable links
- Host key verification with a known-hosts store and clear first-connect and key-changed prompts
- Negotiated algorithms shown in the session tab's info panel
- Optional X11 forwarding per connection (off by default)
- Split a terminal tab into panes, each its own session of the same connection: **Split right** (**Alt+Shift+Plus**) or **Split down** (**Alt+Shift+Minus**); drag a divider (or focus it and use the arrow keys) to resize it, double-click it (or press **Home**) to share evenly
- **Broadcast** (**Ctrl+Shift+B**) types into every terminal that has it on, in any tab or pane; a banner and a colored frame show which ones
- Saved command snippets (**Snippets** in the app bar): **Ctrl+Shift+S** in a terminal types one, **Ctrl+Enter** runs it

**SFTP**
- Runs over the same SSH connection as the terminal, on its own channel, so transfers never block typing
- Browse remote folders, upload and download files and folders, with progress, cancel and an overwrite prompt
- Transfers bar listing every session's transfers

**RDP** (IronRDP)
- The sign-in prompt takes a username and password, for that session only
- NLA or TLS, chosen by the server; a "No NLA" badge when the session is TLS-only
- The remote desktop follows the tab size; Ctrl+Alt+Del button
- Smart-card redirection: the remote Windows session sees your local reader

**VNC** (built-in RFB client)
- VeNCrypt with X.509 by default; Raw, CopyRect, RRE, Hextile and ZRLE encodings; server-side resizing
- Unencrypted VNC only when you turn on "Allow unencrypted" for that connection, with a "Not encrypted" badge on the tab

**Telnet, serial ports, WSL and local shells**
- Telnet with window size, terminal type and local line editing for servers that do not echo. It is not encrypted: the editor warns, the tab shows a "Not encrypted" badge, and an SSH tunnel through a saved SSH connection is one choice away
- Serial ports (console cables, USB adapters): speed, data bits, parity, stop bits and flow control per connection
- **Break** in the terminal's bar sends a break on Telnet and serial sessions
- WSL (Windows only): a shell of any installed distribution, optionally as a chosen Linux user
- Local shells: Windows PowerShell, PowerShell 7 or Command Prompt on Windows; your default shell or PowerShell 7 on macOS and Linux. They run with the same rights as Nightprowl
- Same terminal as SSH: tabs, split panes (not for a serial port, which can be open only once), Broadcast, snippets and automatic reconnect

**Settings** (the gear in the app bar)
- Known hosts: the host keys and certificates you have trusted; remove one to be asked again
- Smart cards: the PKCS#11 module, inserted cards, and locking them

**Appearance**
- Light and dark mode (follows the system by default), several palettes per mode, accent color
- Window and terminal text size: **Ctrl +**, **Ctrl -**, **Ctrl 0**

**Updates and feedback**
- **Check for updates** in the About dialog compares your version with the latest GitHub release and shows its notes and a link to download it; nothing is downloaded or installed for you. Checking at startup is off until you turn it on there
- **Report issue** in the app bar opens a new GitHub issue in your browser, started with the app version, operating system and CPU type. The app shows that text first, and you submit the issue with your own GitHub account

## Security

- **Secrets stay in the OS keyring** (Windows Credential Manager, macOS Keychain, Linux Secret Service). SQLite holds only a reference. Secrets are zeroized after use and never logged.
- **Logs** record connects, disconnects, negotiated algorithms and errors, never session contents.
- **Changed host keys and certificates are rejected** unless you confirm the change. RDP and VNC server certificates trusted by the OS are accepted; others are pinned on first connect. Trust is decided before any credential is sent.
- **Smart cards**: the private key never leaves the card; all signing happens on the card through PKCS#11. The PIN is used once to log in and then cleared; the card session ends when the card is removed or you choose "Lock smart cards".
- **Strict Tauri capabilities and CSP**: the frontend gets only the commands it uses and never opens network sockets.
- **Update checks** are one anonymous HTTPS request from the backend for the public list of releases. It carries no identifier, version or connection data; GitHub sees your IP address, as with any web request. The answer is treated as untrusted: the notes are shown as plain text, and links are built from the project's own address.

### SSH crypto profiles

Each SSH connection picks a profile:

| Profile | Use for | Algorithms |
| --- | --- | --- |
| **Modern** (default) | Current servers | Kex: mlkem768x25519-sha256, curve25519-sha256, ecdh-sha2-nistp384/256, strict KEX on. Ciphers: chacha20-poly1305, aes256/128-gcm, aes256-ctr (+ ETM SHA-2 MACs). Keys: ed25519, ecdsa, rsa-sha2-512/256 |
| **FIPS** | Environments that require FIPS algorithms | NIST curves, AES-GCM, ecdsa and rsa-sha2 only; mlkem1024nistp384-sha384 first |
| **Legacy** | Old network gear | Adds CBC ciphers, SHA-1 MACs and kex, and ssh-rsa. Shows a warning; off by default |

## Install

The current version is **0.6.1** ([release notes](https://github.com/OfficerBensen/nightprowl/releases/tag/v0.6.1)). Download an installer:

| Platform | File |
| --- | --- |
| Windows (x64) | [`Nightprowl_0.6.1_x64-setup.exe`](https://github.com/OfficerBensen/nightprowl/releases/download/v0.6.1/Nightprowl_0.6.1_x64-setup.exe) (per-user, recommended) or [`Nightprowl_0.6.1_x64_en-US.msi`](https://github.com/OfficerBensen/nightprowl/releases/download/v0.6.1/Nightprowl_0.6.1_x64_en-US.msi), or the portable [`Nightprowl_0.6.1_x64-portable.zip`](https://github.com/OfficerBensen/nightprowl/releases/download/v0.6.1/Nightprowl_0.6.1_x64-portable.zip) (no install) |
| Linux (x64) | [`.deb`](https://github.com/OfficerBensen/nightprowl/releases/download/v0.6.1/Nightprowl_0.6.1_amd64.deb) (Debian, Ubuntu), [`.rpm`](https://github.com/OfficerBensen/nightprowl/releases/download/v0.6.1/Nightprowl-0.6.1-1.x86_64.rpm) (Fedora, openSUSE, RHEL 10 with EPEL) or [`.AppImage`](https://github.com/OfficerBensen/nightprowl/releases/download/v0.6.1/Nightprowl_0.6.1_amd64.AppImage) (other distros with glibc 2.35 or newer) |
| macOS (Apple silicon and Intel) | [`Nightprowl_0.6.1_universal.dmg`](https://github.com/OfficerBensen/nightprowl/releases/download/v0.6.1/Nightprowl_0.6.1_universal.dmg) |

The Windows installers include VcXsrv for SSH X11 forwarding, so no separate X server is needed. The portable zip needs no install: unzip it anywhere and run `nightprowl.exe`, keeping the `vcxsrv` folder next to it. It needs the WebView2 runtime (part of Windows 11 and current Windows 10), and saved connections and passwords stay in the Windows profile of the PC it runs on, not in the folder. Each release also has `SHA256SUMS` files for checking the downloads. Older versions are on the [releases page](https://github.com/OfficerBensen/nightprowl/releases).

The 0.6.1 installers are **unsigned** (later releases are signed once the signing secrets are set up; see [Code signing](#code-signing)):
- **Windows**: SmartScreen warns the first time; choose "More info" → "Run anyway".
- **macOS**: Gatekeeper blocks the app the first time; right-click it in Finder and choose Open.
- **Linux**: serial ports need your user in the group that owns them (`dialout` on Debian, Ubuntu and Fedora, `uucp` on Arch), for example `sudo usermod -aG dialout $USER`, then sign in again.
- **Linux**: smart cards need the `pcscd` service. The deb and rpm install the PC/SC library; with the AppImage, install pcsc-lite yourself.
- **RHEL 9** (and Rocky, Alma and CentOS Stream 9): neither the rpm nor the AppImage runs there directly. RHEL 9 has no WebKitGTK 4.1 package, and its glibc (2.34) is too old for the AppImage. Run the rpm in a Fedora [toolbox](https://containertoolbx.org) instead. Run these as your normal user, from the desktop:

  ```sh
  sudo dnf install toolbox
  toolbox create --distro fedora --release 44 nightprowl
  toolbox run --container nightprowl sudo dnf install ~/Downloads/Nightprowl-0.6.1-1.x86_64.rpm
  toolbox run --container nightprowl nightprowl
  ```
- **SUSE** (SLES 15 SP7): `sudo zypper install ./Nightprowl-0.6.1-1.x86_64.rpm`, from the folder you downloaded it to.

Or build from source (below).

## Building from source

### Prerequisites

- [Rust](https://rustup.rs) stable (the toolchain is pinned in `rust-toolchain.toml`)
- [Node.js](https://nodejs.org) LTS
- The [Tauri 2 system prerequisites](https://tauri.app/start/prerequisites/) for your platform
- **Linux only**, in addition: the PC/SC library, for example on Debian/Ubuntu:

  ```sh
  sudo apt-get install libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev \
    libxdo-dev libssl-dev libdbus-1-dev libpcsclite-dev
  ```

### Run in development

```sh
git clone https://github.com/OfficerBensen/nightprowl.git
cd nightprowl
npm install
npm run tauri dev
```

### Build a release

```sh
npm run tauri build
```

This makes a self-contained executable (frontend and database migrations embedded) and installers in `src-tauri/target/release/bundle/`:

- **Windows**: per-user NSIS installer and MSI (with the WebView2 bootstrapper)
- **Linux**: deb, rpm and AppImage (depend on pcsc-lite)
- **macOS**: .app and .dmg

Publishing a GitHub release runs the [Release workflow](.github/workflows/release.yml), which builds the Windows, Linux and macOS installers from the release's tag and attaches them, together with a Windows portable zip made from the NSIS installer's files.

### Code signing

The Release workflow signs the Windows and macOS builds when the repository has signing secrets (Settings → Secrets and variables → Actions). A platform with none of its secrets builds unsigned; one with only some of them fails, so a missing secret never ships an unsigned release by accident. After a signed build, the workflow checks each signature (and the macOS notarization) and fails if one is not valid. Linux packages are not signed; check them against the `SHA256SUMS` file.

**Windows (Authenticode)** signs the app, the NSIS installer, its uninstaller and plugins, and the MSI, with an RFC 3161 timestamp so signatures stay valid after the certificate expires. Tauri also signs every bundled VcXsrv program and DLL that has no signature of its own (Windows Smart App Control blocks unsigned ones); files already signed, such as Microsoft's runtime DLLs, keep their signature. It signs them in place in `src-tauri/vendor/vcxsrv`. Use one of:

- **Azure Artifact Signing** (formerly Trusted Signing): `ARTIFACT_SIGNING_ENDPOINT` (for example `https://eus.codesigning.azure.net`), `ARTIFACT_SIGNING_ACCOUNT`, `ARTIFACT_SIGNING_PROFILE`, and an app registration with the *Artifact Signing Certificate Profile Signer* role on that profile: `AZURE_TENANT_ID`, `AZURE_CLIENT_ID`, `AZURE_CLIENT_SECRET`. signtool uses Microsoft's signing client from NuGet, pinned and hash-checked by [`scripts/setup-windows-signing.ps1`](scripts/setup-windows-signing.ps1).
- **A code-signing certificate** as a .pfx: `WINDOWS_CERTIFICATE` (the file, base64) and `WINDOWS_CERTIFICATE_PASSWORD`; optionally `WINDOWS_TIMESTAMP_URL` (DigiCert's server by default). Most certificates issued today live on a hardware token or cloud HSM and cannot be exported as a .pfx; for those, sign locally (below) or use Artifact Signing.

To sign a local build, set the same variables (or `WINDOWS_CERTIFICATE_THUMBPRINT` for a certificate already in your personal certificate store, such as one on a USB token), then:

```powershell
$config = .\scripts\setup-windows-signing.ps1
npm run tauri build -- --config $config
```

**macOS (Developer ID and notarization)**: Tauri signs the app with the hardened runtime and [`src-tauri/Entitlements.plist`](src-tauri/Entitlements.plist), which only allows loading other vendors' libraries (smart-card PKCS#11 modules are signed by their vendors), then notarizes it with Apple and staples the ticket. Secrets:

- `APPLE_CERTIFICATE`: the *Developer ID Application* certificate and its key, exported from Keychain Access as a .p12, base64 (`base64 -i cert.p12`)
- `APPLE_CERTIFICATE_PASSWORD`: that .p12's password
- `APPLE_SIGNING_IDENTITY`: the certificate's name, such as `Developer ID Application: Your Name (TEAMID)`
- `APPLE_API_ISSUER`, `APPLE_API_KEY` and `APPLE_API_KEY_P8`: an App Store Connect API key for notarization (Users and Access → Integrations): the issuer ID, the key ID, and the downloaded .p8 file's contents

### Smart cards

SSH smart-card login needs a PKCS#11 module for your card. Nightprowl auto-detects OpenSC and ActivClient; you can set another module path under **Settings**, **Smart cards**. On Linux, the `pcscd` service must be running.

### X11 forwarding

Needs a local X server. The **Windows** build bundles [VcXsrv](https://github.com/marchaesen/vcxsrv): when `DISPLAY` isn't set, the first X11 session starts it on a free display (`:10` and up) with a random MIT-MAGIC-COOKIE-1, so only Nightprowl's forwarded clients can connect, and it stops when Nightprowl exits. Windows Firewall may ask about it once. To use your own X server instead (VcXsrv, X410), set `DISPLAY`, for example `localhost:0`. On macOS use XQuartz; on Linux, your desktop's X server.

Before building on Windows, fetch VcXsrv into `src-tauri/vendor/vcxsrv` (needs [7-Zip](https://www.7-zip.org)):

```powershell
powershell -ExecutionPolicy Bypass -File scripts/fetch-vcxsrv.ps1
```

The script downloads a pinned release, checks its SHA-256 and unpacks the installer without running it. VcXsrv is GPL-3.0 and ships unmodified as a separate program, with its license and a link to its source.

## Development

Checks that CI runs on Linux, Windows and macOS:

```sh
npm run lint
npm run notices -- --check
cd src-tauri
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

After adding, removing or updating a dependency (Cargo or npm), run `npm run notices` and commit the regenerated `THIRD-PARTY-NOTICES.txt`; CI fails while it is out of date.

### Integration tests

Integration tests run against local containers (OpenSSH, TigerVNC, xrdp) and are marked `#[ignore]`. Start the servers, then run the ignored tests:

```sh
docker build -t nightprowl-sshd src-tauri/tests/sshd
docker build -t nightprowl-vnc  src-tauri/tests/vnc
docker build -t nightprowl-xrdp src-tauri/tests/xrdp
docker run --rm -d -p 127.0.0.1:2222:22 --name nightprowl-sshd nightprowl-sshd
docker run --rm -d -p 127.0.0.1:2223:22 --name nightprowl-sshd-legacy nightprowl-sshd \
  /usr/sbin/sshd -D -e -o KexAlgorithms=diffie-hellman-group14-sha1 -o Ciphers=aes128-cbc \
  -o MACs=hmac-sha1 -o HostKeyAlgorithms=ssh-rsa -o PubkeyAcceptedAlgorithms=+ssh-rsa
docker run --rm -d -p 127.0.0.1:5901-5903:5901-5903 --name nightprowl-vnc nightprowl-vnc
docker run --rm -d -p 127.0.0.1:3390:3389 --name nightprowl-xrdp nightprowl-xrdp

cd src-tauri
cargo test -- --ignored integration
```

The PKCS#11 token and OS keyring tests stay ignored in CI because they need real hardware and a real keyring.

### Project layout

```
src/                 React frontend (tabs, terminal, file browser, dialogs)
src-tauri/src/
  commands/          Tauri commands (all return Result<T, AppError>)
  db/                SQLite store: connections, known hosts, certificates, settings
  secrets/           OS keyring access
  session/           SessionManager: one tokio task per session
  ssh/  sftp/        SSH (russh), X11 forwarding, SFTP (russh-sftp)
  rdp/  vnc/         IronRDP sessions, our own RFB client
  smartcard/         PKCS#11 (cryptoki) and PC/SC
  github.rs          Update check and issue reports
src-tauri/migrations Numbered SQL migrations
src-tauri/tests/     Container definitions for integration tests
```

### Where data lives

Saved connections, snippets, known hosts, pinned certificates and app settings are in `nightprowl.db` in the app data folder (on Windows `%APPDATA%\dev.nightprowl.app`, on macOS `~/Library/Application Support/dev.nightprowl.app`, on Linux `~/.local/share/dev.nightprowl.app`). Secrets are in the OS keyring. Appearance settings, the connection list's width and the ids of recently opened connections (for Quick connect and the start page) are in the webview's local storage.

## Changelog

See [CHANGELOG.md](CHANGELOG.md).

## License

Nightprowl is licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or <https://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or <https://opensource.org/licenses/MIT>)

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in Nightprowl by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.

Nightprowl includes third-party crates and npm packages under their own licenses (mostly MIT, Apache-2.0 and BSD); their notices are in [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt), which every installer ships next to the program along with both license files. Windows builds also bundle [VcXsrv](https://sourceforge.net/projects/vcxsrv/), which runs as a separate program and keeps its own license (GPL-3.0); it is not covered by the licenses above.
