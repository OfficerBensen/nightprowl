# Changelog

All notable changes to Nightprowl are recorded here.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.6.2] - 2026-12-30

### Added

- The installers and the portable zip include the README and this changelog.

## [0.6.1] - 2026-12-25

### Added

- The About box links to the Nightprowl website, [nightprowl.dev](https://nightprowl.dev), and the installers name it as the app's home page.

## [0.6.0] - 2026-12-22

**Before you upgrade:** the first start upgrades the saved-connections database, and this cannot be undone. Version 0.5.0 and older cannot open an upgraded database. If you may want to go back, close Nightprowl and back up its data folder first (on Windows, `%APPDATA%\dev.nightprowl.app`).

### Added

- Local shell connections: a terminal on this computer, in the same tabs as everything else. On Windows, choose Windows PowerShell, PowerShell 7 (if installed) or Command Prompt; on macOS and Linux, your default shell or PowerShell 7 (if installed). It starts in your home folder with the same rights as Nightprowl. Only the kind of shell is saved, never a path or a command. Split panes, Broadcast, snippets, folders, search, import and export work as usual.
- The start page has a **Quick connect** button and lists your recent connections; click one to open it.
- Quick connect can add a host: type a host name or IP address that is not saved, also as `user@host:port`, and choose **Add … as a new connection**. The editor opens with the address filled in.
- **Settings** (the gear in the app bar), with **Known hosts** and **Smart cards**.

### Changed

- **Import** and **Export** moved from the app bar to the connection list, right below the search box. **Known hosts** and **Smart cards** moved from the app bar into Settings.
- The **New folder** button beside the search box is larger and has a border, so it is easier to find.

## [0.5.0] - 2026-12-21

**Before you upgrade:** the first start upgrades the saved-connections database, and this cannot be undone. Version 0.4.0 and older cannot open an upgraded database. If you may want to go back, close Nightprowl and back up its data folder first (on Windows, `%APPDATA%\dev.nightprowl.app`).

### Added

- Telnet connections, for devices that offer nothing better. Telnet is not encrypted, so the editor warns about it, the connection list shows **PLAIN** and the tab **Not encrypted**. A Telnet connection can go through a saved SSH connection (**SSH tunnel** in the editor), like VNC. You sign in at the device's own prompt; nothing is saved. **Break** in the terminal's bar sends a Telnet break.
- Serial port connections (console cables, USB adapters): pick a port found on this computer or type its name, and set speed, data bits, parity, stop bits and flow control (9600 8N1 by default). **Break** sends a break signal, which many routers and switches need to enter their boot loader. When the adapter is unplugged, the tab reconnects on its own once it is back.
- WSL connections (Windows only): a shell of an installed Linux distribution, or of the default one, optionally as a chosen Linux user. It starts in that user's home folder.
- All three work with split panes (except serial ports, which can be open only once), Broadcast, snippets, folders, search, import and export.

### Fixed

- The **Not encrypted** badge of a plain VNC session stays visible in a narrow tab or window. It was hidden below 760 pixels, which the default window size can reach.

## [0.4.0] - 2026-12-21

### Added

- Reorder saved connections by dragging them in the list: to another place, into a folder (drop on its heading, even a closed one) or out to Ungrouped. A line or a frame shows where the connection will land; Esc cancels. **Ctrl+Shift+PageUp/PageDown** moves the focused connection from the keyboard, on into the next folder at either end. The order is saved, and exports keep it. Search results are alphabetical and cannot be dragged.
- Update check: **Check for updates** in the About dialog asks GitHub for the latest release and, when it is newer, shows its version, its notes and a button that opens its download page. Nothing is downloaded or installed. **Check for updates when Nightprowl starts** is there too, off by default; when it finds a newer version, the app bar shows it. The request carries nothing about you, your connections or your version.
- **Report issue** in the app bar and the About dialog: opens a new GitHub issue in your browser, started with the app version, operating system and CPU type, after showing you that text. You submit it with your own GitHub account.

### Changed

- The connection list is in your own order instead of always alphabetical. It starts out alphabetical; new and imported connections go to the end of their folder, and a duplicate goes right after its original. Folders stay alphabetical.
- The RDP sign-in prompt asks for a username as well as a password. It starts from the connection's saved username; what you type is used for that session only and is not saved. The tab shows who signed in.

### Fixed

- The rpm installs on SUSE (SLES 15 SP7): it asked for the PC/SC library by its Fedora package name, which SUSE does not have. It now asks for the library itself.

## [0.3.0] - 2026-12-19

### Added

- Pop out: an RDP or VNC tab can move to its own window without reconnecting. Resizing that window resizes the remote desktop when the server allows it; otherwise the picture is scaled to fit. Closing the window ends the session; **Back to tab** moves it back into a tab of the main window.
- Shared clipboard for RDP and VNC, per connection and off by default (**Share clipboard** in the editor). Text copied on the remote desktop goes to the local clipboard; local text is offered to the remote desktop when you connect and whenever you click into it. Text only; VNC carries Latin-1 only. The tab shows a **Clipboard shared** badge. Clipboard text is handled in the backend only and never logged. Imported connections have it turned off.
- Desktop scaling for RDP and VNC, per connection (**Desktop scaling** in the editor): **Fit to window** (as before: scaled to the window, and the server asked to resize the desktop to match) or **Actual size (1:1)**, which keeps the desktop's own size with scrollbars. RDP tabs and windows now have the same Zoom out / Fit / Zoom in buttons as VNC to switch while connected; Shift+wheel scrolls a zoomed view.
- Pop-out desktop windows remember their size, position and maximized state per connection, and the next pop-out of that connection opens there. If that place is no longer on a screen (a monitor was unplugged), the window opens at the desktop's size as before.
- SSH jump hosts (like ProxyJump): an SSH or SFTP connection can go through another saved SSH connection (**Jump host** in the editor), which can itself have one. Each jump host signs in with its own settings and has its host key checked and pinned like any other server; the prompt says which jump host it is. A jump host without a saved password, passphrase or PIN asks for it while connecting, and it is not kept. The tab shows **via …**, and the Info panel lists each hop's algorithms. Loops are refused; exports and imports keep the links.
- SSH port forwarding, saved per SSH or SFTP connection (**Port forwarding** in the editor): **Local** (listen here, connect out from the server), **Remote** (the server listens, connections come back here; leave the port empty for the server to choose) and **SOCKS** (a SOCKS5 proxy here whose connections go out from the server). Forwards listen on loopback unless you type another address, which shows a warning. They start with the session and stop when it closes; one that cannot start (port in use, refused by the server) is reported and the others still run. The tab shows how many are on, and the Info panel and the terminal list each one, with the port a server chose. Only connections for a remote forward the session asked for are accepted. Imported connections keep their forwards, turned off.
- SSH tunnel for VNC: a VNC connection can go through a saved SSH connection (**SSH tunnel** in the editor), and through that connection's own jump hosts. The SSH server's host key is checked as for SSH sessions, and a missing password, passphrase or PIN is asked for while connecting. The VNC host and port are reached from the SSH server, so use localhost when VNC runs there. With **Allow unencrypted**, the editor suggests the tunnel; a tunnelled plain-VNC tab shows **SSH tunnel** instead of **Not encrypted**, and the editor warns when the VNC server is not on the SSH server itself (that last stretch is still plain VNC). The Info panel lists the tunnel's hops.
- Automatic reconnect: when a connected SSH, SFTP, RDP or VNC tab loses its connection, a bar counts down and reconnects on its own, trying up to 5 times (after 5, 10, 20, 30 and 30 seconds) while the server is unreachable. **Reconnect now** (or R) skips the wait; **Cancel** (or Esc) stops it. A normal end (exit, logout, Disconnect, the server closing the session) does not reconnect, and neither does a failure to sign in; a password that is not saved is asked for again. Pop-out windows do not reconnect.
- Split panes: a terminal tab can hold several panes, each its own session of the same connection. **Split right** (Alt+Shift+Plus) and **Split down** (Alt+Shift+Minus) are in each terminal's bar; drag a divider to resize, double-click it to share evenly, and close a pane with its ×. Splitting never reconnects the panes already open. Up to 8 panes per tab.
- Broadcast typing: **Broadcast** (Ctrl+Shift+B) in a terminal's bar puts it in a group, and what you type into any terminal of the group goes to every connected one, across tabs and panes. A banner, a violet frame and an icon on the tab show it; **Stop all** turns it off everywhere. Only a connected terminal broadcasts, so R and Enter on an ended one stay local. Not saved; typed text is never logged.
- Command snippets: **Snippets** in the app bar saves commands by name. In a terminal, **Snippets** (Ctrl+Shift+S) finds one as you type; Enter types it and Ctrl+Enter runs it. Several lines go in as one paste. A broadcasting terminal sends the snippet to its whole group. Snippets are plain text in the database, so the editor says not to put passwords in them; they are not exported and never logged.
- Quick connect: **Ctrl+K** (or **Ctrl+Shift+K** in a terminal, where Ctrl+K stays the shell's) opens a box that searches saved connections by name, host, user, tag and notes. Name matches come first; with nothing typed, the ten most recently opened connections lead the list. **Enter** connects in a new tab, **Shift+Enter** opens the connection in the editor, **Esc** closes. Keys typed into a remote desktop still go to the server. Only the ids of recently opened connections are remembered, in the webview's local storage.
- **Quick connect** and **Home** in the app bar. Home (or clicking the logo) goes back to the start page; open sessions stay in their tabs.
- The connection list can be resized: drag its right edge (or focus it and use the arrow keys), double-click it to reset. The width is remembered.
- Code signing for release builds. The Release workflow signs Windows builds with Authenticode (through Azure Artifact Signing or a .pfx certificate, timestamped) and macOS builds with a Developer ID, hardened runtime and notarization, then checks every signature, including every program and DLL inside the Windows installers. The bundled VcXsrv files are signed too, except those already signed by Microsoft. It signs only when the repository has the signing secrets; with none it builds unsigned as before, and with only some it fails. `scripts/setup-windows-signing.ps1` sets up signing for a local Windows build too, including with a certificate on a USB token. See "Code signing" in the README.

## [0.2.0] - 2026-12-16

### Added

- App bar across the top of the window: the logo, then Import, Export, Known hosts and Smart cards, with Appearance and About as icons on the right. The sidebar keeps only search and the connection tree.
- Appearance settings: light/dark mode that follows the system by default, Midnight, Graphite and Black dark palettes and Paper and Mist light ones, a custom accent color kept readable against the background, window text size (10–22 px) and terminal text size (8–36 px) with Ctrl +/-/0, and terminal cursor style and blink.
- SSH X11 forwarding, per connection and off by default. The server gets a fake cookie, swapped for the real Xauthority cookie on the local side; X11 channels the session didn't request are refused. Imported connections have it turned off.
- Windows builds bundle VcXsrv 21.1.16.1 for X11 forwarding. It starts on first use when `DISPLAY` isn't set, on a free display with a random cookie, and stops when the app exits. `scripts/fetch-vcxsrv.ps1` fetches the pinned, hash-checked release for the build.
- Restyled UI: eyes branding, sidebar grouped by folder with counts and protocol and profile badges, a welcome screen, a transfers bar for every session's SFTP transfers, and an About dialog.
- Import warns how many connections use the Legacy profile.
- GitHub Actions CI: lint, fmt, clippy and unit tests on Linux, Windows and macOS, plus integration tests against local containers on Linux.

### Fixed

- VNC "Allow unencrypted" was never saved: the setting was reset to Modern on save.
- Connecting to an UltraVNC server that offers only its own security types (such as its SecureVNC plugin) showed raw type numbers; the error now says the server is UltraVNC, which has no VeNCrypt, and what to do instead.

## [0.1.0] - 2026-12-15

First complete build of the app, developed in phases.

### Added

- **Scaffold**: Tauri 2 app with a React + TypeScript + Vite frontend.
- **Connection store and secrets**: saved connections in SQLite with numbered migrations, folders, tags and notes; passwords and passphrases in the OS keyring only; JSON import and export without secrets.
- **SSH sessions in tabs** (russh): password, private key, ssh-agent auth; xterm.js terminal with resize, copy/paste and links.
- **SFTP file transfer** (russh-sftp) over the terminal's SSH connection on its own channel: browse, upload and download files and folders, progress, cancel and an overwrite prompt.
- **Crypto profiles and host keys**: Modern, FIPS and Legacy SSH profiles; known-hosts store with first-connect and key-changed prompts (a changed key needs an explicit "verified" check); known-hosts manager; negotiated algorithms, host key fingerprint and weak-algorithm warnings in the session tab; RSA host keys under 2048 bits rejected.
- **RDP** (IronRDP): NLA or TLS, OS-trusted or pinned server certificates checked before credentials are sent, frames sent as raw bytes over a Tauri Channel, desktop that follows the tab size, Ctrl+Alt+Del button.
- **VNC**: our own RFB client with VeNCrypt X.509 by default, VNC and Plain auth, Raw, CopyRect, RRE, Hextile and ZRLE encodings, server cursors and resizing; unencrypted VNC only with "Allow unencrypted" and a "Not encrypted" badge.
- **Smart cards (CAC/PIV)**: SSH login with the card's PIV Authentication key through PKCS#11, signing on the card; PIN used once and zeroized; card session ends on removal or "Lock smart cards"; RDP smart-card redirection over RDPDR.
- **Standalone packaging**: self-contained release executable and installers for Windows (NSIS and MSI), Linux (deb, rpm, AppImage) and macOS (app, dmg). Unsigned.
- Press R to reconnect or Enter to close a tab after its session ends.
- Offer to save unsaved edits when Connect is pressed.
- Ask for the password again after the server rejects it.

### Fixed

- Startup crash caused by xterm.js writing to the frozen `Object.prototype`.

[Unreleased]: https://github.com/OfficerBensen/nightprowl/compare/v0.2.0...HEAD
[0.2.0]: https://github.com/OfficerBensen/nightprowl/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/OfficerBensen/nightprowl/releases/tag/v0.1.0
