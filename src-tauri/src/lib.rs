//! Nightprowl backend. The Rust side owns all network I/O; the frontend talks to it
//! only through the Tauri commands registered here.

mod commands;
mod db;
mod error;
mod rdp;
mod secrets;
mod session;
mod sftp;
mod ssh;
mod vnc;

pub use error::AppError;

use tracing_subscriber::EnvFilter;

pub fn run() {
    init_logging();

    let result = tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![commands::app_info])
        .run(tauri::generate_context!());

    if let Err(e) = result {
        tracing::error!(error = %e, "tauri runtime failed");
        std::process::exit(1);
    }
}

/// Logs go to stderr. Default level is `info`; override with `RUST_LOG`.
/// Never log secrets or session output (see CLAUDE.md security rules).
fn init_logging() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .try_init();
}
