//! Nightprowl backend. The Rust side owns all network I/O; the frontend talks to it
//! only through the Tauri commands registered here.

mod clipboard;
mod commands;
mod console;
mod db;
mod error;
mod github;
mod local_shell;
mod net;
mod rdp;
mod secrets;
mod serial;
mod session;
mod sftp;
mod smartcard;
mod ssh;
mod telnet;
mod tls;
mod vnc;
mod wsl;

pub use error::AppError;

use std::sync::Arc;

use tauri::Manager;
use tracing_subscriber::EnvFilter;

use commands::{
    AppState, connections as conn_cmd, known_hosts as hosts_cmd, sessions as session_cmd,
    sftp as sftp_cmd, smartcard as card_cmd, transfer as transfer_cmd,
};

pub fn run() {
    init_logging();

    let result = tauri::Builder::default()
        // Used from Rust only (import/export); the frontend has no dialog permission.
        .plugin(tauri_plugin_dialog::init())
        // Used from Rust only (terminal links); the frontend has no opener permission.
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&dir)?;
            let db = db::Db::open(&dir.join("nightprowl.db"))?;
            tracing::info!("connection store opened");
            // VcXsrv from the Windows installer's resources, started on first use.
            let xserver = ssh::xserver::BundledXServer::new(
                app.path().resource_dir().ok().as_deref(),
                app.path().app_local_data_dir().ok(),
            );
            let sessions = Arc::new(session::SessionManager::new(xserver));
            sessions.cards().start_watcher();
            app.manage(session_cmd::ReleasedWindows::default());
            app.manage(commands::desktop_window::DesktopWindows::default());
            app.manage(AppState {
                db: Arc::new(db),
                secrets: Arc::new(secrets::KeyringStore),
                sessions,
                transfers: Arc::new(sftp::transfer::TransferManager::default()),
            });
            Ok(())
        })
        // Pop-out desktop windows: their place is remembered per connection, and closing
        // one ends its session, unless the session went back to a tab.
        .on_window_event(|window, event| {
            let Some(id) = window
                .label()
                .strip_prefix(session_cmd::DESKTOP_WINDOW_PREFIX)
            else {
                return;
            };
            let windows = window.try_state::<commands::desktop_window::DesktopWindows>();
            match event {
                tauri::WindowEvent::Moved(_) | tauri::WindowEvent::Resized(_) => {
                    if let Some(w) = windows {
                        w.track(window);
                    }
                }
                tauri::WindowEvent::Destroyed => {
                    let state = window.try_state::<AppState>();
                    if let (Some(w), Some(state)) = (&windows, &state) {
                        w.closed(window.label(), &state.db);
                    }
                    if let Ok(id) = uuid::Uuid::parse_str(id)
                        && !window
                            .try_state::<session_cmd::ReleasedWindows>()
                            .is_some_and(|r| r.take(window.label()))
                        && let Some(state) = state
                    {
                        let _ = state.sessions.close(id);
                    }
                }
                _ => {}
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::app_info,
            conn_cmd::list_connections,
            conn_cmd::create_connection,
            conn_cmd::update_connection,
            conn_cmd::delete_connection,
            conn_cmd::duplicate_connection,
            conn_cmd::move_connection,
            conn_cmd::list_folders,
            conn_cmd::create_folder,
            conn_cmd::update_folder,
            conn_cmd::delete_folder,
            transfer_cmd::export_connections,
            transfer_cmd::import_connections,
            session_cmd::open_ssh_session,
            session_cmd::open_terminal_session,
            session_cmd::session_break,
            session_cmd::list_serial_ports,
            session_cmd::list_wsl_distributions,
            session_cmd::list_local_shells,
            session_cmd::open_rdp_session,
            session_cmd::rdp_input,
            session_cmd::rdp_resize,
            session_cmd::open_vnc_session,
            session_cmd::vnc_input,
            session_cmd::vnc_resize,
            session_cmd::desktop_clipboard_sync,
            session_cmd::attach_desktop,
            session_cmd::open_desktop_window,
            session_cmd::return_desktop_to_tab,
            session_cmd::session_input,
            session_cmd::session_resize,
            session_cmd::close_session,
            session_cmd::answer_host_key,
            session_cmd::answer_secret,
            hosts_cmd::list_known_hosts,
            hosts_cmd::remove_known_host,
            session_cmd::open_external_url,
            sftp_cmd::sftp_home,
            sftp_cmd::sftp_list,
            sftp_cmd::sftp_mkdir,
            sftp_cmd::sftp_upload,
            sftp_cmd::sftp_download,
            sftp_cmd::answer_transfer_conflict,
            sftp_cmd::cancel_transfer,
            card_cmd::smart_card_status,
            card_cmd::set_pkcs11_module,
            card_cmd::lock_smart_cards,
            commands::snippets::list_snippets,
            commands::snippets::save_snippet,
            commands::snippets::delete_snippet,
            commands::github::check_for_updates,
            commands::github::startup_update_check,
            commands::github::set_startup_update_check,
            commands::github::issue_report,
            commands::github::open_project_page,
        ])
        .build(tauri::generate_context!())
        .map(|app| {
            app.run(|app, event| {
                if let tauri::RunEvent::Exit = event
                    && let Some(state) = app.try_state::<AppState>()
                {
                    state.sessions.xserver().stop();
                }
            })
        });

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
