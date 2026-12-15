//! Where the PKCS#11 module comes from. The path is an app setting set only from the
//! smart-card dialog (never from an imported file), because loading a module runs its
//! code. Without a setting, well-known OpenSC and ActivClient locations are tried.

use std::path::{Path, PathBuf};

/// Common install locations, most likely first.
#[cfg(windows)]
const CANDIDATES: &[&str] = &[
    r"C:\Program Files\OpenSC Project\OpenSC\pkcs11\opensc-pkcs11.dll",
    r"C:\Windows\System32\opensc-pkcs11.dll",
    r"C:\Program Files\HID Global\ActivClient\acpkcs211.dll",
    r"C:\Windows\System32\acpkcs211.dll",
];
#[cfg(target_os = "macos")]
const CANDIDATES: &[&str] = &[
    "/Library/OpenSC/lib/opensc-pkcs11.so",
    "/opt/homebrew/lib/opensc-pkcs11.so",
    "/usr/local/lib/opensc-pkcs11.so",
];
#[cfg(all(unix, not(target_os = "macos")))]
const CANDIDATES: &[&str] = &[
    "/usr/lib/x86_64-linux-gnu/opensc-pkcs11.so",
    "/usr/lib/aarch64-linux-gnu/opensc-pkcs11.so",
    "/usr/lib64/opensc-pkcs11.so",
    "/usr/lib/opensc-pkcs11.so",
    "/usr/lib/x86_64-linux-gnu/pkcs11/opensc-pkcs11.so",
    "/usr/lib64/pkcs11/opensc-pkcs11.so",
];

#[cfg(windows)]
const EXTENSIONS: &[&str] = &["dll"];
#[cfg(target_os = "macos")]
const EXTENSIONS: &[&str] = &["so", "dylib"];
#[cfg(all(unix, not(target_os = "macos")))]
const EXTENSIONS: &[&str] = &["so"];

/// The first well-known module that exists.
pub fn detect() -> Option<PathBuf> {
    CANDIDATES.iter().map(PathBuf::from).find(|p| p.is_file())
}

/// Checks a user-chosen module path: absolute, a shared library by its extension, and
/// an existing file. Returns the trimmed path.
pub fn validate(path: &str) -> Result<PathBuf, String> {
    let path = path.trim();
    if path.is_empty() || path.len() > 4096 || path.chars().any(char::is_control) {
        return Err("the module path is invalid".into());
    }
    let p = Path::new(path);
    if !p.is_absolute() {
        return Err("the module path must be absolute".into());
    }
    let ext_ok = p
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXTENSIONS.iter().any(|x| e.eq_ignore_ascii_case(x)));
    if !ext_ok {
        return Err(format!(
            "the module must be a shared library (.{})",
            EXTENSIONS.join(", .")
        ));
    }
    if !p.is_file() {
        return Err("no file exists at the module path".into());
    }
    Ok(p.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_relative_and_non_library_paths() {
        assert!(validate("").is_err());
        assert!(validate("opensc-pkcs11.so").is_err());
        assert!(validate("relative/opensc-pkcs11.dll").is_err());
        let exe = std::env::current_exe().unwrap();
        // An existing file without a library extension.
        assert!(
            validate(exe.to_str().unwrap())
                .unwrap_err()
                .contains("shared library")
        );
    }

    #[test]
    fn rejects_missing_files() {
        let dir = std::env::temp_dir();
        let missing = dir.join(format!("nightprowl-missing.{}", EXTENSIONS[0]));
        assert!(
            validate(missing.to_str().unwrap())
                .unwrap_err()
                .contains("no file")
        );
    }

    #[test]
    fn accepts_an_existing_library_path() {
        let dir = std::env::temp_dir();
        let lib = dir.join(format!(
            "nightprowl-test-module-{}.{}",
            std::process::id(),
            EXTENSIONS[0]
        ));
        std::fs::write(&lib, b"").unwrap();
        let ok = validate(&format!("  {}  ", lib.display()));
        std::fs::remove_file(&lib).unwrap();
        assert_eq!(ok.unwrap(), lib);
    }
}
