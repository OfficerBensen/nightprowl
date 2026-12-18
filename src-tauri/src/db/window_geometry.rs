//! Size and position of each connection's pop-out desktop window (see
//! commands/desktop_window.rs), so the next one opens where the last one was.

use rusqlite::{OptionalExtension, params};

use super::{Db, now};
use crate::error::AppResult;

/// A window's last normal (not maximized, not full screen) place, in physical pixels: the
/// outer position and the inner size. `maximized` says whether it was maximized on top of that.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowGeometry {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub maximized: bool,
}

pub fn get(db: &Db, connection_id: &str) -> AppResult<Option<WindowGeometry>> {
    let conn = db.lock()?;
    Ok(conn
        .query_row(
            "SELECT x, y, width, height, maximized FROM window_geometry WHERE connection_id = ?1",
            params![connection_id],
            |r| {
                Ok(WindowGeometry {
                    x: r.get(0)?,
                    y: r.get(1)?,
                    width: r.get(2)?,
                    height: r.get(3)?,
                    maximized: r.get(4)?,
                })
            },
        )
        .optional()?)
}

/// Saves the connection's window place. Does nothing if the connection was deleted while
/// its window was open.
pub fn save(db: &Db, connection_id: &str, g: &WindowGeometry) -> AppResult<()> {
    if g.width == 0 || g.height == 0 {
        return Ok(());
    }
    let conn = db.lock()?;
    conn.execute(
        "INSERT INTO window_geometry (connection_id, x, y, width, height, maximized, updated_at)
         SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7 WHERE EXISTS (SELECT 1 FROM connections WHERE id = ?1)
         ON CONFLICT(connection_id) DO UPDATE SET x = excluded.x, y = excluded.y,
             width = excluded.width, height = excluded.height, maximized = excluded.maximized,
             updated_at = excluded.updated_at",
        params![
            connection_id,
            g.x,
            g.y,
            g.width,
            g.height,
            g.maximized,
            now()
        ],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::models::Protocol;
    use crate::db::models::tests::ssh_input;
    use crate::db::{new_id, repo};

    #[test]
    fn save_replace_and_cascade() {
        let db = Db::open_in_memory().unwrap();
        let mut input = ssh_input();
        input.protocol = Protocol::Rdp;
        input.port = 3389;
        input.auth_method = crate::db::models::AuthMethod::Password;
        let id = {
            let conn = db.lock().unwrap();
            repo::insert_connection(&conn, &new_id(), input.normalize().unwrap(), None)
                .unwrap()
                .id
        };
        assert_eq!(get(&db, &id).unwrap(), None);
        let a = WindowGeometry {
            x: -1200,
            y: 40,
            width: 1280,
            height: 800,
            maximized: false,
        };
        save(&db, &id, &a).unwrap();
        let b = WindowGeometry {
            x: 10,
            y: 20,
            width: 640,
            height: 480,
            maximized: true,
        };
        save(&db, &id, &b).unwrap();
        assert_eq!(get(&db, &id).unwrap(), Some(b));

        repo::delete_connection(&db.lock().unwrap(), &id).unwrap();
        assert_eq!(get(&db, &id).unwrap(), None);
        // A window outliving its connection saves nothing.
        save(&db, &id, &a).unwrap();
        assert_eq!(get(&db, &id).unwrap(), None);
    }
}
