//! Types stored in SQLite and sent to the frontend. None of them carry a secret.

use serde::{Deserialize, Serialize};

use crate::error::{AppError, AppResult};

pub const MAX_NAME_LEN: usize = 200;
pub const MAX_HOST_LEN: usize = 255;
pub const MAX_USERNAME_LEN: usize = 255;
pub const MAX_PATH_LEN: usize = 4096;
pub const MAX_NOTES_LEN: usize = 10_000;
pub const MAX_TAG_LEN: usize = 64;
pub const MAX_TAGS: usize = 32;
/// Most jump hosts in front of one connection.
pub const MAX_JUMP_HOSTS: usize = 8;
/// Most port forwards saved on one connection.
pub const MAX_PORT_FORWARDS: usize = 32;

macro_rules! string_enum {
    ($(#[$meta:meta])* $name:ident { $($variant:ident => $text:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
        pub enum $name {
            $(#[serde(rename = $text)] $variant),+
        }

        impl $name {
            pub fn as_str(self) -> &'static str {
                match self { $($name::$variant => $text),+ }
            }

            pub fn parse(s: &str) -> AppResult<Self> {
                match s {
                    $($text => Ok($name::$variant),)+
                    other => Err(AppError::Database(format!(
                        "unknown {} value in database: {other}",
                        stringify!($name)
                    ))),
                }
            }
        }
    };
}

string_enum!(
    /// What a saved connection opens. `Serial`, `Wsl` and `Shell` are on this computer:
    /// their `host` is a serial port's name, a WSL distribution or a `LocalShell`, and they
    /// have no port number.
    Protocol {
        Ssh => "ssh",
        Sftp => "sftp",
        Rdp => "rdp",
        Vnc => "vnc",
        Telnet => "telnet",
        Serial => "serial",
        Wsl => "wsl",
        Shell => "shell",
    }
);

string_enum!(
    /// The shell a `Protocol::Shell` connection opens, saved in its `host`. Only the kind is
    /// saved, never a path or command, so an imported connection cannot choose a program.
    LocalShell {
        // The user's own shell; on Windows, Windows PowerShell.
        Default => "default",
        // Windows PowerShell 5.1, part of Windows.
        PowerShell => "powershell",
        // PowerShell 7 and later.
        Pwsh => "pwsh",
        Cmd => "cmd",
    }
);

impl LocalShell {
    pub const ALL: [LocalShell; 4] = [
        LocalShell::Default,
        LocalShell::PowerShell,
        LocalShell::Pwsh,
        LocalShell::Cmd,
    ];
}

string_enum!(
    SerialParity { None => "none", Odd => "odd", Even => "even" }
);

string_enum!(
    SerialFlowControl { None => "none", XonXoff => "xonxoff", RtsCts => "rtscts" }
);

/// Fastest serial speed accepted; well above what USB adapters reach.
pub const MAX_BAUD_RATE: u32 = 12_000_000;

/// Line settings of a serial connection. The default, 9600 8N1 without flow control, is
/// what most network gear's console ports use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SerialSettings {
    pub baud_rate: u32,
    pub data_bits: u8,
    pub parity: SerialParity,
    pub stop_bits: u8,
    pub flow_control: SerialFlowControl,
}

impl Default for SerialSettings {
    fn default() -> Self {
        SerialSettings {
            baud_rate: 9600,
            data_bits: 8,
            parity: SerialParity::None,
            stop_bits: 1,
            flow_control: SerialFlowControl::None,
        }
    }
}

impl SerialSettings {
    fn check(&self) -> AppResult<()> {
        if self.baud_rate == 0 || self.baud_rate > MAX_BAUD_RATE {
            return Err(invalid(format!(
                "baud rate must be between 1 and {MAX_BAUD_RATE}"
            )));
        }
        if !(5..=8).contains(&self.data_bits) {
            return Err(invalid("data bits must be between 5 and 8"));
        }
        if !(1..=2).contains(&self.stop_bits) {
            return Err(invalid("stop bits must be 1 or 2"));
        }
        Ok(())
    }
}

/// Checks a serial port's name: a Windows COM port (or a com0com pair, CNCA0), or a device
/// under /dev. Anything else is refused, so a saved or imported connection cannot make the
/// app open some other file, device or network path.
fn normalize_serial_port(name: &str) -> AppResult<String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(invalid("serial port is required"));
    }
    let upper = name.to_ascii_uppercase();
    let windows = ["COM", "CNCA", "CNCB"].iter().any(|prefix| {
        upper
            .strip_prefix(prefix)
            .is_some_and(|n| (1..=3).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit()))
    });
    if windows {
        return Ok(upper);
    }
    let device = name.strip_prefix("/dev/").is_some_and(|rest| {
        name.len() <= MAX_HOST_LEN
            && !has_control_chars(rest)
            && rest
                .split('/')
                .all(|part| !part.is_empty() && part != "." && part != "..")
    });
    if device {
        return Ok(name.to_owned());
    }
    Err(invalid(
        "serial port must be a COM port (COM3) or a device under /dev (/dev/ttyUSB0)",
    ))
}

/// Checks a WSL distribution's name (empty: the default one). It becomes an argument of
/// wsl.exe, so only the characters WSL itself allows are accepted, and no leading dash.
fn normalize_distribution(name: &str) -> AppResult<String> {
    let name = name.trim();
    if name.len() > MAX_HOST_LEN || !is_wsl_word(name) {
        return Err(invalid(
            "WSL distribution may only contain letters, digits, dots, dashes and underscores",
        ));
    }
    Ok(name.to_owned())
}

fn is_wsl_word(s: &str) -> bool {
    !s.starts_with('-')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

string_enum!(
    /// How the user authenticates. Only `Password` and `Key` (passphrase) have a stored secret.
    AuthMethod {
        None => "none",
        Password => "password",
        Key => "key",
        Agent => "agent",
        SmartCard => "smartcard",
    }
);

string_enum!(
    /// SSH algorithm profile (see CLAUDE.md, Crypto). Ignored for RDP and VNC.
    CryptoProfile { Modern => "modern", Fips => "fips", Legacy => "legacy" }
);

string_enum!(
    /// How a remote desktop (RDP, VNC) is shown when it opens: scaled to fit the window, with
    /// the server asked to match its size, or 1:1 with scrollbars. Ignored for SSH and SFTP.
    DesktopScaling { Fit => "fit", Actual => "actual" }
);

string_enum!(
    /// Which way an SSH port forward goes: `Local` listens here and connects out through
    /// the server, `Remote` has the server listen and connects back out from here,
    /// `Dynamic` is a SOCKS5 proxy here whose connections go out through the server.
    ForwardKind { Local => "local", Remote => "remote", Dynamic => "dynamic" }
);

/// One saved SSH port forward. For `Remote`, `bind_port` 0 lets the server choose.
/// `Dynamic` has no target (each SOCKS client names its own).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PortForward {
    pub kind: ForwardKind,
    /// Empty means loopback: 127.0.0.1 here, or "localhost" on the server.
    #[serde(default)]
    pub bind_address: String,
    pub bind_port: u16,
    #[serde(default)]
    pub target_host: String,
    #[serde(default)]
    pub target_port: u16,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
}

fn default_enabled() -> bool {
    true
}

/// Whether a bind address only accepts connections from the same machine.
pub fn is_loopback(address: &str) -> bool {
    let a = address.trim().trim_start_matches('[').trim_end_matches(']');
    a.eq_ignore_ascii_case("localhost")
        || a.parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// Checks a host name or address typed for a forward.
fn check_forward_host(host: &str, what: &str) -> AppResult<()> {
    if host.len() > MAX_HOST_LEN || host.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(invalid(format!("{what} is invalid")));
    }
    Ok(())
}

impl PortForward {
    /// Fills in the default bind address, drops what the kind does not use and rejects
    /// invalid values.
    pub fn normalize(mut self) -> AppResult<Self> {
        self.bind_address = self.bind_address.trim().to_owned();
        if self.bind_address.is_empty() {
            self.bind_address = match self.kind {
                ForwardKind::Remote => "localhost".to_owned(),
                ForwardKind::Local | ForwardKind::Dynamic => "127.0.0.1".to_owned(),
            };
        }
        check_forward_host(&self.bind_address, "forward listen address")?;
        if self.bind_port == 0 && self.kind != ForwardKind::Remote {
            return Err(invalid("forward listen port must be between 1 and 65535"));
        }
        self.target_host = self.target_host.trim().to_owned();
        if self.kind == ForwardKind::Dynamic {
            self.target_host.clear();
            self.target_port = 0;
        } else {
            if self.target_host.is_empty() {
                return Err(invalid("forward destination host is required"));
            }
            check_forward_host(&self.target_host, "forward destination host")?;
            if self.target_port == 0 {
                return Err(invalid(
                    "forward destination port must be between 1 and 65535",
                ));
            }
        }
        Ok(self)
    }

    /// Where it listens, for messages: "127.0.0.1:8080".
    pub fn listen_label(&self) -> String {
        host_port(&self.bind_address, self.bind_port)
    }

    /// Where it connects, for messages ("SOCKS" for a dynamic forward).
    pub fn target_label(&self) -> String {
        match self.kind {
            ForwardKind::Dynamic => "SOCKS".to_owned(),
            _ => host_port(&self.target_host, self.target_port),
        }
    }
}

/// "host:port", with IPv6 addresses in brackets.
pub fn host_port(host: &str, port: u16) -> String {
    if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

/// Normalizes a connection's forwards and refuses two that listen on the same place.
fn normalize_forwards(forwards: Vec<PortForward>) -> AppResult<Vec<PortForward>> {
    if forwards.len() > MAX_PORT_FORWARDS {
        return Err(invalid(format!(
            "at most {MAX_PORT_FORWARDS} port forwards are allowed"
        )));
    }
    let mut out: Vec<PortForward> = Vec::with_capacity(forwards.len());
    for f in forwards {
        let f = f.normalize()?;
        let remote = f.kind == ForwardKind::Remote;
        let clash = out.iter().any(|o| {
            (o.kind == ForwardKind::Remote) == remote
                && o.bind_port == f.bind_port
                && f.bind_port != 0
                && o.bind_address.eq_ignore_ascii_case(&f.bind_address)
        });
        if clash {
            return Err(invalid(format!(
                "two port forwards listen on {}",
                f.listen_label()
            )));
        }
        out.push(f);
    }
    Ok(out)
}

impl AuthMethod {
    /// Whether this method may have a secret (password or key passphrase) in the keyring.
    /// Smart-card PINs are never stored.
    pub fn stores_secret(self) -> bool {
        matches!(self, AuthMethod::Password | AuthMethod::Key)
    }

    /// Auth methods the protocol supports.
    pub fn allowed_for(self, protocol: Protocol) -> bool {
        use AuthMethod as A;
        match protocol {
            Protocol::Ssh | Protocol::Sftp => {
                matches!(self, A::Password | A::Key | A::Agent | A::SmartCard)
            }
            Protocol::Rdp => matches!(self, A::None | A::Password | A::SmartCard),
            Protocol::Vnc => matches!(self, A::None | A::Password),
            // The device or shell asks for a login itself, in the terminal.
            Protocol::Telnet | Protocol::Serial | Protocol::Wsl | Protocol::Shell => {
                matches!(self, A::None)
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Folder {
    pub id: String,
    pub parent_id: Option<String>,
    pub name: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FolderInput {
    pub name: String,
    #[serde(default)]
    pub parent_id: Option<String>,
}

/// A saved connection as the frontend sees it. `has_secret` says whether a password or
/// passphrase is in the keyring; the secret itself never leaves the backend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Connection {
    pub id: String,
    pub name: String,
    pub protocol: Protocol,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub auth_method: AuthMethod,
    pub key_path: Option<String>,
    pub folder_id: Option<String>,
    pub tags: Vec<String>,
    pub notes: String,
    pub crypto_profile: CryptoProfile,
    /// SSH only: forward X11 to the local X server (see ssh/x11.rs).
    pub x11_forwarding: bool,
    /// RDP and VNC only: share the clipboard (text) with the remote desktop.
    pub shared_clipboard: bool,
    /// RDP and VNC only: fit to the window or show 1:1 when the desktop opens.
    pub desktop_scaling: DesktopScaling,
    /// SSH and SFTP: the saved SSH connection to go through (ProxyJump). VNC: the SSH
    /// connection to tunnel the VNC stream through. Telnet: likewise.
    pub jump_host_id: Option<String>,
    /// SSH and SFTP only: port forwards opened with the session.
    pub port_forwards: Vec<PortForward>,
    /// Serial only: the line settings.
    pub serial: SerialSettings,
    pub has_secret: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

/// Editable fields of a connection, as sent by the frontend and stored in exports.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConnectionInput {
    pub name: String,
    pub protocol: Protocol,
    pub host: String,
    pub port: u16,
    #[serde(default)]
    pub username: String,
    pub auth_method: AuthMethod,
    #[serde(default)]
    pub key_path: Option<String>,
    #[serde(default)]
    pub folder_id: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub notes: String,
    #[serde(default = "default_profile")]
    pub crypto_profile: CryptoProfile,
    #[serde(default)]
    pub x11_forwarding: bool,
    #[serde(default)]
    pub shared_clipboard: bool,
    #[serde(default = "default_scaling")]
    pub desktop_scaling: DesktopScaling,
    #[serde(default)]
    pub jump_host_id: Option<String>,
    #[serde(default)]
    pub port_forwards: Vec<PortForward>,
    #[serde(default)]
    pub serial: SerialSettings,
    /// Only in export files: the connection's id there, which other connections'
    /// `jump_host_id` refers to. Ignored when saving.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

fn default_profile() -> CryptoProfile {
    CryptoProfile::Modern
}

fn default_scaling() -> DesktopScaling {
    DesktopScaling::Fit
}

impl From<&Connection> for ConnectionInput {
    fn from(c: &Connection) -> Self {
        ConnectionInput {
            name: c.name.clone(),
            protocol: c.protocol,
            host: c.host.clone(),
            port: c.port,
            username: c.username.clone(),
            auth_method: c.auth_method,
            key_path: c.key_path.clone(),
            folder_id: c.folder_id.clone(),
            tags: c.tags.clone(),
            notes: c.notes.clone(),
            crypto_profile: c.crypto_profile,
            x11_forwarding: c.x11_forwarding,
            shared_clipboard: c.shared_clipboard,
            desktop_scaling: c.desktop_scaling,
            jump_host_id: c.jump_host_id.clone(),
            port_forwards: c.port_forwards.clone(),
            serial: c.serial,
            id: None,
        }
    }
}

fn invalid(msg: impl Into<String>) -> AppError {
    AppError::InvalidInput(msg.into())
}

fn has_control_chars(s: &str) -> bool {
    s.chars().any(char::is_control)
}

/// Trims and checks a username, saved or typed at a sign-in prompt.
pub fn normalize_username(username: &str) -> AppResult<String> {
    let username = username.trim();
    if username.len() > MAX_USERNAME_LEN {
        return Err(invalid(format!(
            "username is longer than {MAX_USERNAME_LEN} characters"
        )));
    }
    if has_control_chars(username) {
        return Err(invalid("username contains control characters"));
    }
    Ok(username.to_owned())
}

/// Trims and checks a display name (folder or connection).
pub fn normalize_name(name: &str, what: &str) -> AppResult<String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(invalid(format!("{what} name is required")));
    }
    if name.chars().count() > MAX_NAME_LEN {
        return Err(invalid(format!(
            "{what} name is longer than {MAX_NAME_LEN} characters"
        )));
    }
    if has_control_chars(name) {
        return Err(invalid(format!("{what} name contains control characters")));
    }
    Ok(name.to_owned())
}

/// Trims and checks a host name or address.
fn normalize_host(host: &str) -> AppResult<String> {
    let host = host.trim();
    if host.is_empty() {
        return Err(invalid("host is required"));
    }
    if host.len() > MAX_HOST_LEN {
        return Err(invalid(format!(
            "host is longer than {MAX_HOST_LEN} characters"
        )));
    }
    if host.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(invalid(
            "host must not contain spaces or control characters",
        ));
    }
    Ok(host.to_owned())
}

impl ConnectionInput {
    /// Trims fields, drops fields that do not apply, and rejects invalid input.
    pub fn normalize(mut self) -> AppResult<Self> {
        self.name = normalize_name(&self.name, "connection")?;

        self.host = match self.protocol {
            Protocol::Serial => normalize_serial_port(&self.host)?,
            Protocol::Wsl => normalize_distribution(&self.host)?,
            Protocol::Shell => LocalShell::parse(self.host.trim())
                .map_err(|_| invalid("choose which shell to open"))?
                .as_str()
                .to_owned(),
            _ => normalize_host(&self.host)?,
        };
        if matches!(
            self.protocol,
            Protocol::Serial | Protocol::Wsl | Protocol::Shell
        ) {
            self.port = 0;
        } else if self.port == 0 {
            return Err(invalid("port must be between 1 and 65535"));
        }

        self.username = match self.protocol {
            // Typed at the device's own login prompt; a local shell runs as this user.
            Protocol::Telnet | Protocol::Serial | Protocol::Shell => String::new(),
            _ => normalize_username(&self.username)?,
        };
        // Also an argument of wsl.exe.
        if self.protocol == Protocol::Wsl && !is_wsl_word(&self.username) {
            return Err(invalid(
                "WSL username may only contain letters, digits, dots, dashes and underscores",
            ));
        }
        if self.protocol == Protocol::Serial {
            self.serial.check()?;
        } else {
            self.serial = SerialSettings::default();
        }

        if !self.auth_method.allowed_for(self.protocol) {
            return Err(invalid(format!(
                "auth method '{}' is not available for {}",
                self.auth_method.as_str(),
                self.protocol.as_str()
            )));
        }

        self.key_path = match self.auth_method {
            AuthMethod::Key => {
                let path = self.key_path.as_deref().map(str::trim).unwrap_or_default();
                if path.is_empty() {
                    return Err(invalid("private key path is required for key auth"));
                }
                if path.len() > MAX_PATH_LEN || has_control_chars(path) {
                    return Err(invalid("private key path is invalid"));
                }
                Some(path.to_owned())
            }
            _ => None,
        };

        self.folder_id = self
            .folder_id
            .map(|f| f.trim().to_owned())
            .filter(|f| !f.is_empty());

        let mut tags: Vec<String> = Vec::new();
        for tag in &self.tags {
            let tag = tag.trim();
            if tag.is_empty() || tags.iter().any(|t| t.eq_ignore_ascii_case(tag)) {
                continue;
            }
            if tag.chars().count() > MAX_TAG_LEN || has_control_chars(tag) {
                return Err(invalid(format!("tag '{tag}' is invalid")));
            }
            tags.push(tag.to_owned());
        }
        if tags.len() > MAX_TAGS {
            return Err(invalid(format!("at most {MAX_TAGS} tags are allowed")));
        }
        tags.sort_by_key(|t| t.to_lowercase());
        self.tags = tags;

        if self.notes.chars().count() > MAX_NOTES_LEN {
            return Err(invalid(format!(
                "notes are longer than {MAX_NOTES_LEN} characters"
            )));
        }

        // SSH/SFTP use all three profiles. VNC uses the field for one choice: Legacy
        // means "Allow unencrypted", so it is kept (FIPS has no meaning there). RDP has
        // no profile.
        self.crypto_profile = match (self.protocol, self.crypto_profile) {
            (Protocol::Ssh | Protocol::Sftp, p) => p,
            (Protocol::Vnc, CryptoProfile::Legacy) => CryptoProfile::Legacy,
            _ => CryptoProfile::Modern,
        };
        // X11 forwarding needs an SSH terminal.
        self.x11_forwarding &= self.protocol == Protocol::Ssh;
        // The clipboard is shared with remote desktops only.
        self.shared_clipboard &= matches!(self.protocol, Protocol::Rdp | Protocol::Vnc);
        if !matches!(self.protocol, Protocol::Rdp | Protocol::Vnc) {
            self.desktop_scaling = DesktopScaling::Fit;
        }
        // Jump hosts carry SSH, and tunnel VNC and Telnet; RDP connects directly. Whether the jump
        // host exists and makes no cycle is checked against the store (repo.rs).
        self.jump_host_id = self.jump_host_id.map(|j| j.trim().to_owned()).filter(|j| {
            !j.is_empty()
                && matches!(
                    self.protocol,
                    Protocol::Ssh | Protocol::Sftp | Protocol::Vnc | Protocol::Telnet
                )
        });
        // Port forwards ride on the SSH connection.
        self.port_forwards = if matches!(self.protocol, Protocol::Ssh | Protocol::Sftp) {
            normalize_forwards(std::mem::take(&mut self.port_forwards))?
        } else {
            Vec::new()
        };
        self.id = None;

        Ok(self)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn ssh_input() -> ConnectionInput {
        ConnectionInput {
            name: " web-1 ".into(),
            protocol: Protocol::Ssh,
            host: " web1.example.com ".into(),
            port: 22,
            username: "deploy".into(),
            auth_method: AuthMethod::Password,
            key_path: Some("ignored".into()),
            folder_id: Some("  ".into()),
            tags: vec!["Prod".into(), " prod".into(), "".into(), "eu".into()],
            notes: String::new(),
            crypto_profile: CryptoProfile::Modern,
            x11_forwarding: false,
            shared_clipboard: false,
            desktop_scaling: DesktopScaling::Fit,
            jump_host_id: None,
            port_forwards: Vec::new(),
            serial: SerialSettings::default(),
            id: None,
        }
    }

    /// A connection of a protocol without its own sign-in (Telnet, serial, WSL,
    /// local shell).
    pub(crate) fn terminal_input(protocol: Protocol, host: &str, port: u16) -> ConnectionInput {
        ConnectionInput {
            protocol,
            host: host.into(),
            port,
            username: String::new(),
            auth_method: AuthMethod::None,
            ..ssh_input()
        }
    }

    #[test]
    fn serial_ports_are_checked() {
        for (name, want) in [
            (" com3 ", "COM3"),
            ("COM12", "COM12"),
            ("CNCA0", "CNCA0"),
            ("/dev/ttyUSB0", "/dev/ttyUSB0"),
            (
                "/dev/serial/by-id/usb-FTDI_1",
                "/dev/serial/by-id/usb-FTDI_1",
            ),
            ("/dev/cu.usbserial-10", "/dev/cu.usbserial-10"),
        ] {
            let n = terminal_input(Protocol::Serial, name, 22)
                .normalize()
                .unwrap();
            assert_eq!((n.host.as_str(), n.port), (want, 0));
        }
        for name in [
            "",
            "COM",
            "COMX",
            "COM1234",
            "PhysicalDrive0",
            r"\\server\share",
            r"C:\secret.txt",
            "/etc/passwd",
            "/dev/../etc/passwd",
            "/dev/",
            "/dev/tt\ny",
        ] {
            assert!(
                terminal_input(Protocol::Serial, name, 0)
                    .normalize()
                    .is_err(),
                "{name:?}"
            );
        }
    }

    #[test]
    fn serial_settings_are_checked_and_only_kept_for_serial() {
        let fast = SerialSettings {
            baud_rate: 115_200,
            data_bits: 7,
            parity: SerialParity::Even,
            stop_bits: 2,
            flow_control: SerialFlowControl::RtsCts,
        };
        let mut input = terminal_input(Protocol::Serial, "COM3", 0);
        input.serial = fast;
        assert_eq!(input.clone().normalize().unwrap().serial, fast);
        for bad in [
            SerialSettings {
                baud_rate: 0,
                ..fast
            },
            SerialSettings {
                baud_rate: MAX_BAUD_RATE + 1,
                ..fast
            },
            SerialSettings {
                data_bits: 9,
                ..fast
            },
            SerialSettings {
                stop_bits: 0,
                ..fast
            },
        ] {
            let mut i = input.clone();
            i.serial = bad;
            assert!(i.normalize().is_err(), "{bad:?}");
        }
        let mut telnet = terminal_input(Protocol::Telnet, "h", 23);
        telnet.serial = fast;
        assert_eq!(
            telnet.normalize().unwrap().serial,
            SerialSettings::default()
        );
    }

    #[test]
    fn wsl_names_cannot_become_options() {
        let n = terminal_input(Protocol::Wsl, "", 22).normalize().unwrap();
        assert_eq!((n.host.as_str(), n.port), ("", 0));
        let mut input = terminal_input(Protocol::Wsl, " Ubuntu-24.04 ", 0);
        input.username = "deploy".into();
        let n = input.normalize().unwrap();
        assert_eq!(
            (n.host.as_str(), n.username.as_str()),
            ("Ubuntu-24.04", "deploy")
        );

        for bad in ["--shutdown", "a b", "a\"b", "a;b"] {
            assert!(terminal_input(Protocol::Wsl, bad, 0).normalize().is_err());
            let mut i = terminal_input(Protocol::Wsl, "Ubuntu", 0);
            i.username = bad.into();
            assert!(i.normalize().is_err(), "{bad}");
        }
    }

    #[test]
    fn local_shells_are_a_fixed_choice() {
        for kind in LocalShell::ALL {
            let mut input = terminal_input(Protocol::Shell, kind.as_str(), 22);
            input.username = "root".into();
            input.jump_host_id = Some("hop".into());
            let n = input.normalize().unwrap();
            assert_eq!((n.host.as_str(), n.port), (kind.as_str(), 0));
            assert_eq!((n.username.as_str(), n.jump_host_id), ("", None));
        }
        for bad in ["", "bash", r"C:\evil.exe", "/bin/sh", "cmd /c calc", "CMD"] {
            assert!(
                terminal_input(Protocol::Shell, bad, 0).normalize().is_err(),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn telnet_keeps_only_its_tunnel() {
        let mut input = terminal_input(Protocol::Telnet, "switch", 23);
        input.username = "admin".into();
        input.jump_host_id = Some("hop".into());
        let n = input.clone().normalize().unwrap();
        assert_eq!(n.username, "");
        assert_eq!(n.jump_host_id.as_deref(), Some("hop"));
        input.auth_method = AuthMethod::Password;
        assert!(input.normalize().is_err());
        let mut serial = terminal_input(Protocol::Serial, "COM1", 0);
        serial.jump_host_id = Some("hop".into());
        assert_eq!(serial.normalize().unwrap().jump_host_id, None);
    }

    pub(crate) fn forward(kind: ForwardKind, bind: &str, port: u16, target: &str) -> PortForward {
        let (host, tport) = target.rsplit_once(':').unwrap_or((target, "0"));
        PortForward {
            kind,
            bind_address: bind.into(),
            bind_port: port,
            target_host: host.into(),
            target_port: tport.parse().unwrap(),
            enabled: true,
        }
    }

    #[test]
    fn port_forwards_are_checked() {
        use ForwardKind::*;
        let mut input = ssh_input();
        input.port_forwards = vec![
            forward(Local, " ", 8080, " db.internal :5432"),
            forward(Remote, "", 0, "localhost:3000"),
            forward(Dynamic, "0.0.0.0", 1080, "ignored:9"),
        ];
        let f = input.clone().normalize().unwrap().port_forwards;
        assert_eq!(f[0].bind_address, "127.0.0.1");
        assert_eq!(f[0].target_host, "db.internal");
        assert_eq!(f[1].bind_address, "localhost");
        assert_eq!((f[2].target_host.as_str(), f[2].target_port), ("", 0));
        assert_eq!(f[0].listen_label(), "127.0.0.1:8080");
        assert_eq!(host_port("::1", 22), "[::1]:22");

        let bad = [
            forward(Local, "", 0, "h:1"),
            forward(Local, "", 80, ":1"),
            forward(Remote, "", 80, "h:0"),
            forward(Local, "a b", 80, "h:1"),
        ];
        for f in bad {
            let mut i = ssh_input();
            i.port_forwards = vec![f.clone()];
            assert!(i.normalize().is_err(), "{f:?}");
        }
        // Two listeners on one place clash; the same port on the server side does not.
        let mut i = ssh_input();
        i.port_forwards = vec![
            forward(Local, "", 8080, "a:1"),
            forward(Dynamic, "127.0.0.1", 8080, ""),
        ];
        assert!(i.normalize().is_err());
        let mut i = ssh_input();
        i.port_forwards = vec![
            forward(Local, "", 8080, "a:1"),
            forward(Remote, "", 8080, "b:2"),
            forward(Remote, "", 0, "c:3"),
            forward(Remote, "", 0, "d:4"),
        ];
        assert_eq!(i.normalize().unwrap().port_forwards.len(), 4);

        // Only SSH and SFTP keep them.
        let mut i = input;
        i.protocol = Protocol::Rdp;
        i.port = 3389;
        assert!(i.normalize().unwrap().port_forwards.is_empty());
    }

    #[test]
    fn loopback_addresses() {
        for a in ["127.0.0.1", "localhost", "::1", "[::1]", "127.1.2.3"] {
            assert!(is_loopback(a), "{a}");
        }
        for a in ["0.0.0.0", "*", "", "192.168.1.5", "::"] {
            assert!(!is_loopback(a), "{a}");
        }
    }

    #[test]
    fn normalize_trims_and_drops_irrelevant_fields() {
        let n = ssh_input().normalize().unwrap();
        assert_eq!(n.name, "web-1");
        assert_eq!(n.host, "web1.example.com");
        assert_eq!(n.key_path, None);
        assert_eq!(n.folder_id, None);
        assert_eq!(n.tags, vec!["eu".to_string(), "Prod".to_string()]);
    }

    #[test]
    fn normalize_rejects_bad_input() {
        let cases: Vec<fn(&mut ConnectionInput)> = vec![
            |i| i.name = "   ".into(),
            |i| i.host = "".into(),
            |i| i.host = "two words".into(),
            |i| i.port = 0,
            |i| i.username = "a\nb".into(),
            |i| i.auth_method = AuthMethod::None,
            |i| {
                i.auth_method = AuthMethod::Key;
                i.key_path = None;
            },
            |i| i.tags = vec!["x".repeat(MAX_TAG_LEN + 1)],
        ];
        for mutate in cases {
            let mut input = ssh_input();
            mutate(&mut input);
            assert!(matches!(input.normalize(), Err(AppError::InvalidInput(_))));
        }
    }

    #[test]
    fn auth_methods_per_protocol() {
        assert!(AuthMethod::SmartCard.allowed_for(Protocol::Rdp));
        assert!(!AuthMethod::Agent.allowed_for(Protocol::Rdp));
        assert!(!AuthMethod::Key.allowed_for(Protocol::Vnc));
        assert!(!AuthMethod::None.allowed_for(Protocol::Ssh));
        assert!(!AuthMethod::SmartCard.stores_secret());
    }

    #[test]
    fn x11_forwarding_only_for_ssh() {
        let mut input = ssh_input();
        input.x11_forwarding = true;
        assert!(input.clone().normalize().unwrap().x11_forwarding);
        for p in [Protocol::Sftp, Protocol::Rdp, Protocol::Vnc] {
            let mut i = input.clone();
            i.protocol = p;
            i.auth_method = AuthMethod::Password;
            assert!(!i.normalize().unwrap().x11_forwarding, "{p:?}");
        }
    }

    #[test]
    fn shared_clipboard_only_for_desktops() {
        let mut input = ssh_input();
        input.shared_clipboard = true;
        for (p, kept) in [
            (Protocol::Ssh, false),
            (Protocol::Sftp, false),
            (Protocol::Rdp, true),
            (Protocol::Vnc, true),
        ] {
            let mut i = input.clone();
            i.protocol = p;
            assert_eq!(i.normalize().unwrap().shared_clipboard, kept, "{p:?}");
        }
    }

    #[test]
    fn desktop_scaling_only_for_desktops() {
        let mut input = ssh_input();
        input.desktop_scaling = DesktopScaling::Actual;
        for (p, want) in [
            (Protocol::Ssh, DesktopScaling::Fit),
            (Protocol::Sftp, DesktopScaling::Fit),
            (Protocol::Rdp, DesktopScaling::Actual),
            (Protocol::Vnc, DesktopScaling::Actual),
        ] {
            let mut i = input.clone();
            i.protocol = p;
            assert_eq!(i.normalize().unwrap().desktop_scaling, want, "{p:?}");
        }
    }

    #[test]
    fn crypto_profile_reset_for_non_ssh() {
        let mut input = ssh_input();
        input.protocol = Protocol::Rdp;
        input.crypto_profile = CryptoProfile::Legacy;
        assert_eq!(
            input.normalize().unwrap().crypto_profile,
            CryptoProfile::Modern
        );
    }

    #[test]
    fn vnc_keeps_allow_unencrypted() {
        let mut input = ssh_input();
        input.protocol = Protocol::Vnc;
        input.port = 5900;
        input.crypto_profile = CryptoProfile::Legacy;
        assert_eq!(
            input.clone().normalize().unwrap().crypto_profile,
            CryptoProfile::Legacy
        );
        input.crypto_profile = CryptoProfile::Fips;
        assert_eq!(
            input.normalize().unwrap().crypto_profile,
            CryptoProfile::Modern
        );
    }

    #[test]
    fn enums_round_trip() {
        for p in [
            Protocol::Ssh,
            Protocol::Sftp,
            Protocol::Rdp,
            Protocol::Vnc,
            Protocol::Telnet,
            Protocol::Serial,
            Protocol::Wsl,
            Protocol::Shell,
        ] {
            assert_eq!(Protocol::parse(p.as_str()).unwrap(), p);
            assert_eq!(serde_json::to_value(p).unwrap(), p.as_str());
        }
        assert!(AuthMethod::parse("kerberos").is_err());
    }
}
