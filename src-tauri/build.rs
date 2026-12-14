/// Every app command. Each needs an `allow-<command>` entry in capabilities/default.json.
const COMMANDS: &[&str] = &[
    "app_info",
    "list_connections",
    "create_connection",
    "update_connection",
    "delete_connection",
    "duplicate_connection",
    "list_folders",
    "create_folder",
    "update_folder",
    "delete_folder",
    "export_connections",
    "import_connections",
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
