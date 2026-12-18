//! The local (OS) clipboard, shared with RDP and VNC sessions whose connection has
//! "Share clipboard" on. Text only.
//!
//! Clipboard text can hold secrets (passwords are copied all the time): it is never
//! logged, never sent to the frontend, and the copies sessions keep are zeroized.
//!
//! When it is shared: local to remote when the desktop gets keyboard focus (the frontend
//! calls `desktop_clipboard_sync`), so a copy made in another window is offered as soon
//! as the user goes back to the desktop; remote to local whenever the server announces a
//! new clipboard.

use std::sync::{Mutex, OnceLock};

use zeroize::Zeroizing;

/// Longest clipboard text taken from either side, in bytes; larger copies are ignored.
pub const MAX_TEXT_BYTES: usize = 1 << 20;

/// The OS clipboard. One instance lives for the whole app: on Linux (X11), text we set
/// stays available to other programs only while it exists.
fn os_clipboard() -> &'static Mutex<Option<arboard::Clipboard>> {
    static CLIPBOARD: OnceLock<Mutex<Option<arboard::Clipboard>>> = OnceLock::new();
    CLIPBOARD.get_or_init(|| Mutex::new(None))
}

fn with_clipboard<T>(
    f: impl FnOnce(&mut arboard::Clipboard) -> Result<T, arboard::Error>,
) -> Result<T, String> {
    let mut guard = os_clipboard()
        .lock()
        .map_err(|_| "the clipboard lock is poisoned".to_owned())?;
    let clipboard = match guard.as_mut() {
        Some(c) => c,
        None => guard.insert(arboard::Clipboard::new().map_err(|e| e.to_string())?),
    };
    f(clipboard).map_err(|e| e.to_string())
}

/// The local clipboard's text; `None` if it holds no text, too much, or cannot be read.
pub async fn read_text() -> Option<Zeroizing<String>> {
    let read = tauri::async_runtime::spawn_blocking(|| with_clipboard(|c| c.get_text())).await;
    match read {
        Ok(Ok(text)) => {
            let text = Zeroizing::new(text);
            (!text.is_empty() && text.len() <= MAX_TEXT_BYTES).then_some(text)
        }
        // No text on the clipboard (an image, files, or empty): nothing to share.
        Ok(Err(_)) => None,
        Err(e) => {
            tracing::warn!(error = %e, "the clipboard read task failed");
            None
        }
    }
}

/// Puts text from the remote desktop on the local clipboard.
pub async fn write_text(text: Zeroizing<String>) {
    let written =
        tauri::async_runtime::spawn_blocking(move || with_clipboard(|c| c.set_text(text.as_str())))
            .await;
    match written {
        Ok(Ok(())) => {}
        // The error describes the clipboard, not its contents.
        Ok(Err(e)) => tracing::warn!(error = %e, "could not write the local clipboard"),
        Err(e) => tracing::warn!(error = %e, "the clipboard write task failed"),
    }
}

/// Clipboard text last exchanged with one session, either way, so a sync does not send
/// the remote its own text back.
#[derive(Default)]
pub struct LastText(Option<Zeroizing<String>>);

impl LastText {
    /// Records `text` and returns it if it differs from the last exchange.
    pub fn take_if_new(&mut self, text: Zeroizing<String>) -> Option<&str> {
        if self
            .0
            .as_ref()
            .is_some_and(|last| last.as_str() == text.as_str())
        {
            return None;
        }
        Some(self.0.insert(text).as_str())
    }

    pub fn set(&mut self, text: Zeroizing<String>) {
        self.0 = Some(text);
    }
}

/// Line ends as the local system writes them: CRLF on Windows, LF elsewhere. Remote
/// text may use either.
pub fn to_local_newlines(text: &str) -> Zeroizing<String> {
    let lf = Zeroizing::new(text.replace("\r\n", "\n"));
    if cfg!(windows) {
        Zeroizing::new(lf.replace('\n', "\r\n"))
    } else {
        lf
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn last_text_skips_repeats() {
        let mut last = LastText::default();
        assert_eq!(last.take_if_new(Zeroizing::new("a".into())), Some("a"));
        assert_eq!(last.take_if_new(Zeroizing::new("a".into())), None);
        last.set(Zeroizing::new("from remote".into()));
        assert_eq!(last.take_if_new(Zeroizing::new("from remote".into())), None);
        assert_eq!(last.take_if_new(Zeroizing::new("b".into())), Some("b"));
    }

    #[test]
    fn newlines_follow_the_local_system() {
        let text = to_local_newlines("a\nb\r\nc");
        if cfg!(windows) {
            assert_eq!(text.as_str(), "a\r\nb\r\nc");
        } else {
            assert_eq!(text.as_str(), "a\nb\nc");
        }
    }
}
