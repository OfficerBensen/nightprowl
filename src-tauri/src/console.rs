//! Programs on this computer in a terminal: a Windows pseudoconsole or a Unix pseudoterminal,
//! so full-screen programs, colours and resizing work. Runs WSL (wsl.rs) and local shells
//! (local_shell.rs), which decide what to start.

use std::io::{Read, Write};
use std::time::Duration;

use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};
use tokio::sync::{mpsc, oneshot};

use crate::session::utf8::Utf8Decoder;
use crate::session::{Emitter, SessionCmd, SessionStatus};

/// How long the program gets to end, and its last output to arrive, when a session closes.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(3);

/// How a session that started came to its end.
pub(crate) enum Ended {
    /// The program ended, with its exit code if that could be read.
    Exited(Option<u32>),
    /// The user closed the session.
    Closed,
}

fn size(cols: u32, rows: u32) -> PtySize {
    let cells = |n: u32| u16::try_from(n).unwrap_or(1000);
    PtySize {
        rows: cells(rows),
        cols: cells(cols),
        pixel_width: 0,
        pixel_height: 0,
    }
}

struct Program {
    console: Box<dyn MasterPty + Send>,
    killer: Box<dyn ChildKiller + Send + Sync>,
    output: mpsc::Receiver<Vec<u8>>,
    input: mpsc::UnboundedSender<Vec<u8>>,
    exit: oneshot::Receiver<Option<u32>>,
}

/// Starts the program and the threads that wait on it: console pipes and processes only
/// have blocking calls here.
fn start(cmd: CommandBuilder, cols: u32, rows: u32) -> Result<Program, String> {
    let pair = native_pty_system()
        .openpty(size(cols, rows))
        .map_err(|e| format!("could not create a console: {e}"))?;
    let mut child = pair
        .slave
        .spawn_command(cmd)
        .map_err(|e| format!("could not start the program: {e}"))?;
    drop(pair.slave);
    let killer = child.clone_killer();
    let mut reader = pair
        .master
        .try_clone_reader()
        .map_err(|e| format!("could not read from the console: {e}"))?;
    let mut writer = pair
        .master
        .take_writer()
        .map_err(|e| format!("could not write to the console: {e}"))?;

    let (out_tx, output) = mpsc::channel::<Vec<u8>>(64);
    let (input, mut in_rx) = mpsc::unbounded_channel::<Vec<u8>>();
    let (exit_tx, exit) = oneshot::channel();
    let spawn = |name: &str, f: Box<dyn FnOnce() + Send>| {
        std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(f)
            .map(|_| ())
            .map_err(|e| format!("could not start a thread: {e}"))
    };
    spawn(
        "console-output",
        Box::new(move || {
            let mut buf = [0; 16 * 1024];
            // Reads to the end even when nobody listens any more: older Windows
            // versions wait for that when the console is closed.
            while let Ok(n @ 1..) = reader.read(&mut buf) {
                let _ = out_tx.blocking_send(buf.get(..n).unwrap_or_default().to_vec());
            }
        }),
    )?;
    spawn(
        "console-input",
        Box::new(move || {
            while let Some(bytes) = in_rx.blocking_recv() {
                if writer.write_all(&bytes).is_err() {
                    break;
                }
            }
        }),
    )?;
    spawn(
        "console-exit",
        Box::new(move || {
            let _ = exit_tx.send(child.wait().ok().map(|s| s.exit_code()));
        }),
    )?;
    Ok(Program {
        console: pair.master,
        killer,
        output,
        input,
        exit,
    })
}

/// Runs a program until it ends or the user closes the session. `Err` if it did not start;
/// otherwise the caller reports the end.
pub(crate) async fn run(
    emit: &Emitter,
    cmd: CommandBuilder,
    (cols, rows): (u32, u32),
    rx: &mut mpsc::UnboundedReceiver<SessionCmd>,
) -> Result<Ended, String> {
    let Program {
        console,
        mut killer,
        mut output,
        input,
        mut exit,
    } = tokio::task::spawn_blocking(move || start(cmd, cols, rows))
        .await
        .unwrap_or_else(|e| Err(format!("could not start the program: {e}")))?;
    // Before the first output: a Windows console waits for the terminal to answer first.
    emit.status(&SessionStatus::terminal_connected(Vec::new()));

    let mut decoder = Utf8Decoder::default();
    let ended = loop {
        tokio::select! {
            Some(bytes) = output.recv() => emit.data(decoder.decode(&bytes)),
            code = &mut exit => break Ended::Exited(code.ok().flatten()),
            cmd = rx.recv() => match cmd {
                Some(SessionCmd::Input(bytes)) => {
                    let _ = input.send(bytes);
                }
                Some(SessionCmd::Resize { cols, rows }) => {
                    if let Err(e) = console.resize(size(cols, rows)) {
                        tracing::warn!(session = %emit.id, error = %e, "console resize failed");
                    }
                }
                Some(SessionCmd::Break) => {}
                Some(SessionCmd::Close) | None => break Ended::Closed,
            },
        }
    };

    // On Unix, letting go of the input types a newline and Ctrl+D, which would run a command
    // the user had typed but not sent. So the shell is hung up on first, and a program that
    // ignores that keeps its console until it ends by itself.
    #[cfg(unix)]
    if matches!(ended, Ended::Closed) {
        let _ = killer.kill();
        let drained = async {
            loop {
                tokio::select! {
                    Some(bytes) = output.recv() => emit.data(decoder.decode(&bytes)),
                    _ = &mut exit => break,
                }
            }
        };
        if tokio::time::timeout(CLOSE_TIMEOUT, drained).await.is_err() {
            tokio::spawn(async move {
                let _ = exit.await;
                drop((input, console));
            });
            return Ok(ended);
        }
    }

    // Closing the console hangs up the program and ends its output, but may wait for that
    // output to be read, so it happens beside reading the rest.
    drop(input);
    let closing = tokio::task::spawn_blocking(move || drop(console));
    let rest = async {
        while let Some(bytes) = output.recv().await {
            emit.data(decoder.decode(&bytes));
        }
        let _ = closing.await;
    };
    let _ = tokio::time::timeout(CLOSE_TIMEOUT, rest).await;
    #[cfg(windows)]
    if matches!(ended, Ended::Closed)
        && tokio::time::timeout(CLOSE_TIMEOUT, &mut exit)
            .await
            .is_err()
    {
        let _ = killer.kill();
    }
    // Drops a receiver the output thread may still be sending to; it goes on reading.
    drop(output);
    Ok(ended)
}
