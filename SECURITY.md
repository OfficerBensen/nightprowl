# Security policy

## Supported versions

Only the [latest release](https://github.com/OfficerBensen/nightprowl/releases/latest) gets security fixes.

## Reporting a vulnerability

Please do not open a public issue. Report it privately with [Report a vulnerability](https://github.com/OfficerBensen/nightprowl/security/advisories/new) on the repository's Security tab.

Include the version, your operating system, what an attacker could do, and the steps to reproduce it. Leave out real passwords, private keys, host names and session output.

## Scope

Of most interest:

- Passwords, passphrases, smart-card PINs or private keys reaching the database, logs, exports or the frontend
- Getting past SSH host-key checks or RDP/VNC certificate checks
- A malicious server, or an imported connection file, running code or reading local files
- Weaker encryption than the connection's profile allows

Telnet, the Legacy crypto profile and "Allow unencrypted" VNC are insecure by design, and the app warns about them.
