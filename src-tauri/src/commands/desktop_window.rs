//! Pop-out desktop windows remember their place per connection: while a window is open its
//! last normal size and position are kept in memory (updated on every move and resize), and
//! saved to SQLite when it closes (db/window_geometry.rs). The next pop-out of the same
//! connection opens there, if that place is still on a screen.

use std::collections::HashMap;
use std::sync::Mutex;

use tauri::{PhysicalPosition, PhysicalSize, Runtime, Window};

use crate::db::Db;
use crate::db::window_geometry::{self, WindowGeometry};

/// Open pop-out windows by label: their connection and last known place.
#[derive(Default)]
pub struct DesktopWindows(Mutex<HashMap<String, Tracked>>);

struct Tracked {
    connection_id: String,
    geometry: Option<WindowGeometry>,
}

impl DesktopWindows {
    /// Starts following a new pop-out window of `connection_id`, placed at `restored` if it
    /// was opened at its saved place.
    pub fn insert(&self, label: &str, connection_id: &str, restored: Option<WindowGeometry>) {
        if let Ok(mut map) = self.0.lock() {
            map.insert(
                label.to_owned(),
                Tracked {
                    connection_id: connection_id.to_owned(),
                    geometry: restored,
                },
            );
        }
    }

    /// The window moved or was resized: remembers its place. A maximized or full-screen
    /// window keeps the normal place it had before; a minimized one is ignored.
    pub fn track<R: Runtime>(&self, window: &Window<R>) {
        if window.is_minimized().unwrap_or(true) {
            return;
        }
        let maximized = window.is_maximized().unwrap_or(false);
        let fullscreen = window.is_fullscreen().unwrap_or(false);
        let place = if maximized || fullscreen {
            None
        } else {
            match (window.outer_position(), window.inner_size()) {
                (Ok(p), Ok(s)) if s.width > 0 && s.height > 0 => Some((p, s)),
                _ => return,
            }
        };
        let Ok(mut map) = self.0.lock() else { return };
        let Some(t) = map.get_mut(window.label()) else {
            return;
        };
        match (place, &mut t.geometry) {
            (Some((p, s)), g) => {
                *g = Some(WindowGeometry {
                    x: p.x,
                    y: p.y,
                    width: s.width,
                    height: s.height,
                    maximized: false,
                });
            }
            // Full screen says nothing about whether it was maximized underneath.
            (None, Some(g)) if !fullscreen => g.maximized = maximized,
            (None, _) => {}
        }
    }

    /// The window is gone: saves its last place for its connection.
    pub fn closed(&self, label: &str, db: &Db) {
        let Some(t) = self.0.lock().ok().and_then(|mut map| map.remove(label)) else {
            return;
        };
        if let Some(g) = t.geometry
            && let Err(e) = window_geometry::save(db, &t.connection_id, &g)
        {
            tracing::warn!(error = %e, "could not save the pop-out window's place");
        }
    }
}

/// A screen's work area (without task bars), in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// How much of the window's top edge must be on a screen for the saved place to be used: enough
/// of the title bar to grab it.
const GRAB_WIDTH: i64 = 120;
const GRAB_HEIGHT: i64 = 24;

/// Where to put a window with saved place `g`, given the screens' work areas: the saved
/// position and size, the size shrunk to fit the screen most of the title bar is on. None if the title
/// bar would be off every screen (a monitor was unplugged or rearranged).
pub fn place(
    g: &WindowGeometry,
    areas: &[Area],
) -> Option<(PhysicalPosition<i32>, PhysicalSize<u32>)> {
    let (x, y, w) = (i64::from(g.x), i64::from(g.y), i64::from(g.width));
    // The screen holding most of the title bar.
    let (area, _) = areas
        .iter()
        .filter_map(|a| {
            let (ax, ay) = (i64::from(a.x), i64::from(a.y));
            let (ar, ab) = (ax + i64::from(a.width), ay + i64::from(a.height));
            let overlap_w = (x + w).min(ar) - x.max(ax);
            let overlap_h = (y + GRAB_HEIGHT).min(ab) - y.max(ay);
            (overlap_w >= GRAB_WIDTH.min(w) && overlap_h >= GRAB_HEIGHT).then_some((a, overlap_w))
        })
        .max_by_key(|&(_, overlap)| overlap)?;
    Some((
        PhysicalPosition::new(g.x, g.y),
        PhysicalSize::new(g.width.min(area.width), g.height.min(area.height)),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEFT: Area = Area {
        x: -1920,
        y: 0,
        width: 1920,
        height: 1040,
    };
    const MAIN: Area = Area {
        x: 0,
        y: 0,
        width: 2560,
        height: 1400,
    };

    fn g(x: i32, y: i32, width: u32, height: u32) -> WindowGeometry {
        WindowGeometry {
            x,
            y,
            width,
            height,
            maximized: false,
        }
    }

    #[test]
    fn keeps_a_place_on_any_screen() {
        let (p, s) = place(&g(-1500, 100, 1024, 768), &[MAIN, LEFT]).unwrap();
        assert_eq!((p.x, p.y, s.width, s.height), (-1500, 100, 1024, 768));
        let (p, _) = place(&g(2000, 1300, 800, 600), &[MAIN]).unwrap();
        assert_eq!((p.x, p.y), (2000, 1300));
    }

    #[test]
    fn drops_a_place_whose_title_bar_is_off_screen() {
        // The left monitor was unplugged.
        assert_eq!(place(&g(-1500, 100, 1024, 768), &[MAIN]), None);
        // Only a sliver of the top edge is showing.
        assert_eq!(place(&g(2500, 100, 1024, 768), &[MAIN]), None);
        assert_eq!(place(&g(100, 1390, 1024, 768), &[MAIN]), None);
        assert_eq!(place(&g(100, -100, 1024, 768), &[MAIN]), None);
        assert_eq!(place(&g(0, 0, 800, 600), &[]), None);
    }

    #[test]
    fn shrinks_to_the_screen() {
        let (_, s) = place(&g(-1900, 0, 3000, 2000), &[MAIN, LEFT]).unwrap();
        assert_eq!((s.width, s.height), (1920, 1040));
    }
}
