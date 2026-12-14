fn main() {
    // Declaring the app's commands makes each one require an explicit
    // `allow-<command>` permission in capabilities/ instead of being allowed by default.
    let manifest = tauri_build::AppManifest::new().commands(&["app_info"]);
    if let Err(e) = tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest)) {
        // build scripts report errors by panicking; this is not app code.
        #[allow(clippy::panic)]
        {
            panic!("tauri build failed: {e:#}");
        }
    }
}
