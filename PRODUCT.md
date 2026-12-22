# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

(A Tauri 2 desktop app for Windows, Linux and macOS. The interface is React + TypeScript rendered in the OS webview, so its design language is web, not native per-OS.)

## Users

System administrators and SREs who look after many hosts of mixed kinds: Linux and BSD servers over SSH, Windows machines over RDP, desktops over VNC, and older network gear that only speaks legacy SSH, Telnet or a serial console. They need to reach the right host quickly, keep several sessions open side by side, and move files without leaving the window. Smart-card (CAC/PIV) users are a served group, not the only one.

## Product Purpose

Nightprowl is a single-user, local-only remote-connection manager. It saves connections (folders, tags, notes, per-connection crypto profile), opens many sessions at once in tabs and split panes, and covers SSH, SFTP, RDP, VNC, Telnet, serial ports, WSL and local shells in one window. Secrets live only in the OS keyring. Success is an admin who keeps it open all day as the one place they reach every host from, and who never has to weaken their security to do so.

## Positioning

What neighbouring tools (Termius, MobaXterm, Royal TS, Remmina) can't all truthfully claim together:

- **Security-first defaults.** Modern-only SSH crypto by default (ML-KEM hybrid KEX, strict KEX), FIPS and Legacy only as explicit per-connection profiles with a warning; host keys and RDP/VNC certificates pinned and a changed key rejected unless confirmed; trust decided before any credential is sent; no telemetry, no account, no cloud sync.
- **Smart cards built in.** SSH login with the card's PIV key through PKCS#11 (the key never leaves the card) and RDP smart-card redirection, with no extra tools.
- **All protocols, one window, every OS.** SSH, SFTP, RDP, VNC, Telnet, serial ports and local shells side by side in tabs on Windows, Linux and macOS, and WSL on Windows.
- **Free.** No subscription or account.

## Operating Context

- Left open through a whole working day with many tabs, panes and pop-out desktop windows at once.
- Often run on managed or locked-down workstations where installs and updates are restricted; the app ships as self-contained installers (NSIS/MSI, deb/rpm/AppImage, app/dmg) and bundles what it needs (VcXsrv on Windows).
- Keyboard-heavy: Ctrl+K quick connect, split and broadcast shortcuts, snippets, R/Enter after a session ends, Esc to stop a reconnect countdown.
- Works alongside the user's OS keyring, PKCS#11 middleware (OpenSC, ActivClient), ssh-agent and known-hosts habits.

## Capabilities and Constraints

- Features and security rules are recorded in CLAUDE.md and README.md; those are authoritative and this file does not repeat them.
- Hard constraints any UI work must keep: secrets, PINs and clipboard text never reach frontend state or logs; the frontend never opens sockets; legacy or unencrypted choices always show a visible warning or badge ("Not encrypted", "No NLA", "SSH tunnel").
- Terminology in use: connection, session, tab, pane, pop-out, jump host, port forward, crypto profile (Modern / FIPS / Legacy), known hosts, broadcast, snippet, quick connect.
- Appearance already user-adjustable: light/dark following the system, palettes per mode, accent colour, window and terminal text size.
- **Open:** the open-source licence is not chosen yet (the repo has no LICENSE file). "Free" is confirmed; do not claim a specific licence.

## Brand Commitments

- Name: Nightprowl. App icons in `src-tauri/icons/`.
- Voice in existing copy: plain, direct, factual; states what happens and what is kept or not kept, without hype.

## Evidence on Hand

- README.md feature and security lists; CHANGELOG.md; public CI on GitHub.
- No users, testimonials, download counts, benchmarks or security audits exist. Do not invent them.

## Product Principles

1. **Safe by default, unsafe only on purpose.** Weaker options exist for real old gear, but they are opt-in per connection and always visibly marked.
2. **Nothing leaves the machine.** No account, cloud or telemetry; secrets stay in the OS keyring or on the card. The one exception, the update check, asks GitHub for the release list and sends nothing about the user; at startup it is opt-in.
3. **Built for an all-day shift.** Dense, fast and keyboard-first; many sessions must stay legible and calm for hours.
4. **One window for every protocol.** SSH, SFTP, RDP, VNC, Telnet, serial, WSL and local shells behave alike: same tabs, prompts, status and reconnect.
5. **Say what is true.** Prompts and badges state the real security state of a session plainly, never reassure beyond it.
