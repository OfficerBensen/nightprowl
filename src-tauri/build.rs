/// Every app command. Each needs an `allow-<command>` entry in a capability file
/// (capabilities/default.json for the main window, desktop-window.json for pop-outs).
const COMMANDS: &[&str] = &[
    "app_info",
    "list_connections",
    "create_connection",
    "update_connection",
    "delete_connection",
    "duplicate_connection",
    "move_connection",
    "list_folders",
    "create_folder",
    "update_folder",
    "delete_folder",
    "export_connections",
    "import_connections",
    "open_ssh_session",
    "open_terminal_session",
    "session_break",
    "list_serial_ports",
    "list_wsl_distributions",
    "list_local_shells",
    "open_rdp_session",
    "rdp_input",
    "rdp_resize",
    "open_vnc_session",
    "vnc_input",
    "vnc_resize",
    "desktop_clipboard_sync",
    "attach_desktop",
    "open_desktop_window",
    "return_desktop_to_tab",
    "session_input",
    "session_resize",
    "close_session",
    "answer_host_key",
    "answer_secret",
    "list_known_hosts",
    "remove_known_host",
    "open_external_url",
    "sftp_home",
    "sftp_list",
    "sftp_mkdir",
    "sftp_upload",
    "sftp_download",
    "answer_transfer_conflict",
    "cancel_transfer",
    "smart_card_status",
    "set_pkcs11_module",
    "lock_smart_cards",
    "list_snippets",
    "save_snippet",
    "delete_snippet",
    "check_for_updates",
    "startup_update_check",
    "set_startup_update_check",
    "issue_report",
    "open_project_page",
];

fn main() {
    // Declaring the app's commands makes each one require an explicit
    // `allow-<command>` permission in capabilities/ instead of being allowed by default.
    let manifest = tauri_build::AppManifest::new().commands(COMMANDS);
    if let Err(e) = tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest)) {
        // build scripts report errors by panicking; this is not app code.
        #[allow(clippy::panic)]
        {
            panic!("tauri build failed: {e:#}");
        }
    }
}
