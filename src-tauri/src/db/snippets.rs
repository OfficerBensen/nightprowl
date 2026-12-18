//! Saved command snippets: a name and a command (one or more lines) that a terminal can
//! type for you. Plain text in SQLite, so the editor warns not to save passwords in them;
//! their text is never logged.

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

use super::{Db, new_id, now};
use crate::error::{AppError, AppResult};

pub const MAX_NAME_CHARS: usize = 100;
pub const MAX_COMMAND_CHARS: usize = 8192;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snippet {
    pub id: String,
    pub name: String,
    pub command: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SnippetInput {
    pub name: String,
    pub command: String,
}

impl SnippetInput {
    /// Trims the name and the command's trailing line breaks (a run is chosen when it is
    /// sent, not saved in it), and checks both.
    pub fn normalize(self) -> AppResult<SnippetInput> {
        let name = self.name.trim().to_string();
        let command = self
            .command
            .replace("\r\n", "\n")
            .trim_end_matches(['\n', '\r'])
            .to_string();
        if name.is_empty() {
            return Err(AppError::InvalidInput("a snippet needs a name".into()));
        }
        if name.chars().count() > MAX_NAME_CHARS || name.chars().any(char::is_control) {
            return Err(AppError::InvalidInput(format!(
                "a snippet name is one line of at most {MAX_NAME_CHARS} characters"
            )));
        }
        if command.trim().is_empty() {
            return Err(AppError::InvalidInput("a snippet needs a command".into()));
        }
        if command.chars().count() > MAX_COMMAND_CHARS || command.contains('\0') {
            return Err(AppError::InvalidInput(format!(
                "a snippet's command is at most {MAX_COMMAND_CHARS} characters"
            )));
        }
        Ok(SnippetInput { name, command })
    }
}

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Snippet> {
    Ok(Snippet {
        id: r.get(0)?,
        name: r.get(1)?,
        command: r.get(2)?,
        created_at: r.get(3)?,
        updated_at: r.get(4)?,
    })
}

const COLUMNS: &str = "id, name, command, created_at, updated_at";

/// All snippets, by name (case-insensitive).
pub fn list(db: &Db) -> AppResult<Vec<Snippet>> {
    let conn = db.lock()?;
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM snippets ORDER BY name COLLATE NOCASE, created_at"
    ))?;
    let rows = stmt.query_map([], row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn create(db: &Db, input: SnippetInput) -> AppResult<Snippet> {
    let input = input.normalize()?;
    let id = new_id();
    let t = now();
    let conn = db.lock()?;
    conn.execute(
        "INSERT INTO snippets (id, name, command, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?4)",
        params![id, input.name, input.command, t],
    )?;
    Ok(Snippet {
        id,
        name: input.name,
        command: input.command,
        created_at: t,
        updated_at: t,
    })
}

pub fn update(db: &Db, id: &str, input: SnippetInput) -> AppResult<Snippet> {
    let input = input.normalize()?;
    let conn = db.lock()?;
    conn.execute(
        "UPDATE snippets SET name = ?2, command = ?3, updated_at = ?4 WHERE id = ?1",
        params![id, input.name, input.command, now()],
    )?;
    conn.query_row(
        &format!("SELECT {COLUMNS} FROM snippets WHERE id = ?1"),
        params![id],
        row,
    )
    .optional()?
    .ok_or_else(|| AppError::NotFound("snippet not found".into()))
}

pub fn delete(db: &Db, id: &str) -> AppResult<()> {
    let conn = db.lock()?;
    if conn.execute("DELETE FROM snippets WHERE id = ?1", params![id])? == 0 {
        return Err(AppError::NotFound("snippet not found".into()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(name: &str, command: &str) -> SnippetInput {
        SnippetInput {
            name: name.into(),
            command: command.into(),
        }
    }

    #[test]
    fn create_list_update_delete() {
        let db = Db::open_in_memory().unwrap();
        let b = create(&db, input("  disk usage ", "df -h\r\n")).unwrap();
        assert_eq!(b.name, "disk usage");
        assert_eq!(b.command, "df -h");
        let a = create(
            &db,
            input("Apt update", "sudo apt update\nsudo apt upgrade\n\n"),
        )
        .unwrap();
        assert_eq!(a.command, "sudo apt update\nsudo apt upgrade");

        let names: Vec<_> = list(&db).unwrap().into_iter().map(|s| s.name).collect();
        assert_eq!(names, ["Apt update", "disk usage"]);

        let a2 = update(&db, &a.id, input("Upgrade", "  ls -la  ")).unwrap();
        assert_eq!(
            (a2.name.as_str(), a2.command.as_str()),
            ("Upgrade", "  ls -la  ")
        );
        assert_eq!(a2.created_at, a.created_at);

        delete(&db, &b.id).unwrap();
        assert_eq!(list(&db).unwrap(), vec![a2]);
        assert!(matches!(delete(&db, &b.id), Err(AppError::NotFound(_))));
        assert!(matches!(
            update(&db, &b.id, input("x", "y")),
            Err(AppError::NotFound(_))
        ));
    }

    #[test]
    fn rejects_bad_input() {
        for (name, command) in [
            ("", "ls"),
            ("   ", "ls"),
            ("two\nlines", "ls"),
            ("name", ""),
            ("name", " \n \n"),
            ("name", "a\0b"),
        ] {
            assert!(
                matches!(
                    input(name, command).normalize(),
                    Err(AppError::InvalidInput(_))
                ),
                "{name:?} / {command:?}"
            );
        }
        let long_name = "n".repeat(MAX_NAME_CHARS + 1);
        assert!(input(&long_name, "ls").normalize().is_err());
        let long_command = "c".repeat(MAX_COMMAND_CHARS + 1);
        assert!(input("n", &long_command).normalize().is_err());
        assert!(
            input(&"n".repeat(MAX_NAME_CHARS), &"c".repeat(MAX_COMMAND_CHARS))
                .normalize()
                .is_ok()
        );
    }
}
