//! Serial port sessions (console ports, USB adapters). One tokio task per session, started
//! by `SessionManager::open_terminal`; the port's name was checked when the connection was
//! saved (db/models.rs) and is checked against this system before it is opened.

use std::sync::Arc;
use std::time::Duration;

use serial2_tokio::{CharSize, FlowControl, Parity, SerialPort, Settings, StopBits};
use tokio::sync::mpsc;

use crate::db::models::{SerialFlowControl, SerialParity, SerialSettings};
use crate::session::utf8::Utf8Decoder;
use crate::session::{Emitter, OpenParams, SessionCmd, SessionStatus, closed_early};
use crate::ssh::client::SessionError;

/// How long the line is held for a break; devices look for at least a character's time.
const BREAK_LENGTH: Duration = Duration::from_millis(300);

/// The kind for a port that cannot be opened: missing, in use, or not permitted. While
/// reconnecting after an unplugged adapter, the frontend tries again on it.
const UNAVAILABLE: &str = "port_unavailable";

/// The names of this computer's serial ports, for the editor's suggestions.
pub fn list_ports() -> Vec<String> {
    let mut ports: Vec<String> = SerialPort::available_ports()
        .unwrap_or_else(|e| {
            tracing::warn!(error = %e, "could not list serial ports");
            Vec::new()
        })
        .into_iter()
        .filter_map(|p| p.into_os_string().into_string().ok())
        .collect();
    // COM2 before COM10.
    ports.sort_by_key(|p| (p.len(), p.clone()));
    ports.dedup();
    ports
}

fn apply(line: &SerialSettings, mut s: Settings) -> std::io::Result<Settings> {
    s.set_raw();
    s.set_baud_rate(line.baud_rate)?;
    s.set_char_size(match line.data_bits {
        5 => CharSize::Bits5,
        6 => CharSize::Bits6,
        7 => CharSize::Bits7,
        _ => CharSize::Bits8,
    });
    s.set_parity(match line.parity {
        SerialParity::None => Parity::None,
        SerialParity::Odd => Parity::Odd,
        SerialParity::Even => Parity::Even,
    });
    s.set_stop_bits(if line.stop_bits == 2 {
        StopBits::Two
    } else {
        StopBits::One
    });
    s.set_flow_control(match line.flow_control {
        SerialFlowControl::None => FlowControl::None,
        SerialFlowControl::XonXoff => FlowControl::XonXoff,
        SerialFlowControl::RtsCts => FlowControl::RtsCts,
    });
    Ok(s)
}

fn open_port(name: &str, line: SerialSettings) -> Result<SerialPort, SessionError> {
    // A port saved on another system (exports travel) has a name that means nothing here.
    if name.starts_with("/dev/") == cfg!(windows) {
        return Err(SessionError::new(
            UNAVAILABLE,
            format!("{name} is not a serial port of this system"),
        ));
    }
    let port = SerialPort::open(name, |s: Settings| apply(&line, s))
        .map_err(|e| SessionError::new(UNAVAILABLE, open_error(name, &e)))?;
    // Many devices, USB ones above all, only talk to a computer that says it is there.
    let _ = port.set_dtr(true);
    if line.flow_control != SerialFlowControl::RtsCts {
        let _ = port.set_rts(true);
    }
    Ok(port)
}

fn open_error(name: &str, e: &std::io::Error) -> String {
    use std::io::ErrorKind;
    match e.kind() {
        ErrorKind::NotFound => format!("{name} was not found; is the adapter plugged in?"),
        ErrorKind::PermissionDenied if cfg!(windows) => {
            format!("{name} is in use by another program")
        }
        ErrorKind::PermissionDenied => format!(
            "no permission to use {name}; on Linux, add your user to the group that owns it \
             (usually dialout or uucp) and sign in again"
        ),
        _ => format!("could not open {name}: {e}"),
    }
}

pub(crate) async fn run(
    emit: Arc<Emitter>,
    params: OpenParams,
    mut rx: mpsc::UnboundedReceiver<SessionCmd>,
) {
    let OpenParams { id, connection, .. } = params;
    let line = connection.serial;
    emit.status(&SessionStatus::Connecting);
    tracing::info!(session = %id, connection = %connection.id, port = %connection.host, ?line, "serial opening");

    // Opening can block for seconds (Bluetooth ports).
    let name = connection.host.clone();
    let opening = tokio::task::spawn_blocking(move || open_port(&name, line));
    let opened = tokio::select! {
        r = opening => r.unwrap_or_else(|e| {
            Err(SessionError::new(UNAVAILABLE, format!("could not open the port: {e}")))
        }),
        () = closed_early(&mut rx) => {
            emit.status(&SessionStatus::Closed { exit_status: None });
            return;
        }
    };
    let port = match opened {
        Ok(p) => p,
        Err(e) => {
            emit.fail(e);
            return;
        }
    };
    tracing::info!(session = %id, "serial opened");
    emit.status(&SessionStatus::terminal_connected(Vec::new()));

    let ended = active_session(&emit, &port, &mut rx).await;
    release(&port, line);
    match ended {
        Ok(()) => {
            tracing::info!(session = %id, "serial closed");
            emit.status(&SessionStatus::Closed { exit_status: None });
        }
        Err(e) => emit.fail(SessionError::connection_lost(format!(
            "{} stopped responding: {e}",
            connection.host
        ))),
    }
}

/// Output the device is holding back with flow control would keep the port open after we
/// are done with it: let it go, then drop what is left.
fn release(port: &SerialPort, line: SerialSettings) {
    if line.flow_control != SerialFlowControl::None
        && let Ok(mut s) = port.get_configuration()
    {
        s.set_flow_control(FlowControl::None);
        let _ = port.set_configuration(&s);
    }
    let _ = port.discard_buffers();
}

/// Runs until the user closes the session (Ok) or the port fails, for example because the
/// adapter was unplugged.
async fn active_session(
    emit: &Emitter,
    port: &SerialPort,
    rx: &mut mpsc::UnboundedReceiver<SessionCmd>,
) -> std::io::Result<()> {
    enum Out {
        Bytes(Vec<u8>),
        Break,
    }
    // Writes and breaks run beside reading, in the order they were typed: flow control can
    // hold a write back for as long as the device likes.
    let (out, mut queue) = mpsc::unbounded_channel();
    let writer = async {
        while let Some(next) = queue.recv().await {
            match next {
                Out::Bytes(bytes) => port.write_all(&bytes).await?,
                Out::Break => {
                    port.set_break(true)?;
                    tokio::time::sleep(BREAK_LENGTH).await;
                    port.set_break(false)?;
                }
            }
        }
        Ok::<_, std::io::Error>(())
    };
    tokio::pin!(writer);
    let mut decoder = Utf8Decoder::default();
    let mut buf = [0; 4096];
    loop {
        tokio::select! {
            n = port.read(&mut buf) => match n? {
                0 => return Err(std::io::Error::other("the port was closed")),
                n => emit.data(decoder.decode(buf.get(..n).unwrap_or_default())),
            },
            r = &mut writer => return r,
            cmd = rx.recv() => {
                let next = match cmd {
                    Some(SessionCmd::Input(bytes)) => Out::Bytes(bytes),
                    Some(SessionCmd::Break) => Out::Break,
                    // A serial line has no window size.
                    Some(SessionCmd::Resize { .. }) => continue,
                    Some(SessionCmd::Close) | None => return Ok(()),
                };
                let _ = out.send(next);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_port_says_so() {
        let name = if cfg!(windows) {
            "COM254"
        } else {
            "/dev/ttyNOPE9"
        };
        let e = tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(async { open_port(name, SerialSettings::default()) })
            .err()
            .unwrap();
        assert_eq!(e.kind, UNAVAILABLE);
        assert!(e.message.contains("was not found"), "{}", e.message);
    }

    #[test]
    fn a_port_of_another_system_is_refused() {
        let name = if cfg!(windows) {
            "/dev/ttyUSB0"
        } else {
            "COM3"
        };
        let e = open_port(name, SerialSettings::default()).err().unwrap();
        assert!(e.message.contains("not a serial port of this system"));
    }
}

/// Against a pseudoterminal pair, which stands in for a cable.
#[cfg(unix)]
#[cfg(test)]
mod pair_tests {
    use uuid::Uuid;

    use super::*;
    use crate::session::integration::{Capture, wait_for};

    #[tokio::test]
    async fn reads_writes_and_reports_an_unplugged_port() {
        let (port, device) = SerialPort::pair().unwrap();
        let capture = Arc::new(Capture::default());
        let emit = Arc::new(Emitter::new(capture.clone(), Uuid::new_v4()));
        let (tx, mut rx) = mpsc::unbounded_channel();
        let session = tokio::spawn(async move { active_session(&emit, &port, &mut rx).await });

        device.write_all(b"Switch> ").await.unwrap();
        assert!(wait_for(&capture, |c| c.output() == "Switch> ").await);
        tx.send(SessionCmd::Input(b"enable\r".to_vec())).ok();
        let mut got = Vec::new();
        while got.len() < 7 {
            let mut buf = [0; 16];
            let n = device.read(&mut buf).await.unwrap();
            got.extend_from_slice(&buf[..n]);
        }
        assert_eq!(got, b"enable\r");

        drop(device);
        let ended = tokio::time::timeout(Duration::from_secs(5), session).await;
        assert!(ended.unwrap().unwrap().is_err());
    }
}
