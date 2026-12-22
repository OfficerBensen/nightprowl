use serde::{Serialize, Serializer, ser::SerializeStruct};

/// Error type returned by every Tauri command. Serialized to the frontend as
/// `{ kind, message }` (see src/lib/ipc.ts). Messages must never contain secrets.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("not found: {0}")]
    NotFound(String),
    #[error("invalid input: {0}")]
    InvalidInput(String),
    #[error("database error: {0}")]
    Database(String),
    #[error("secret store error: {0}")]
    SecretStore(String),
    #[error("SFTP error: {0}")]
    Sftp(String),
    #[error("{0}")]
    UpdateCheck(String),
    #[error("internal error: {0}")]
    Internal(String),
}

impl AppError {
    pub fn kind(&self) -> &'static str {
        match self {
            AppError::NotFound(_) => "not_found",
            AppError::InvalidInput(_) => "invalid_input",
            AppError::Database(_) => "database",
            AppError::SecretStore(_) => "secret_store",
            AppError::Sftp(_) => "sftp",
            AppError::UpdateCheck(_) => "update_check",
            AppError::Internal(_) => "internal",
        }
    }
}

impl Serialize for AppError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut s = serializer.serialize_struct("AppError", 2)?;
        s.serialize_field("kind", self.kind())?;
        s.serialize_field("message", &self.to_string())?;
        s.end()
    }
}

impl From<rusqlite::Error> for AppError {
    fn from(e: rusqlite::Error) -> Self {
        // rusqlite messages carry SQL and constraint names, never bound values.
        AppError::Database(e.to_string())
    }
}

pub type AppResult<T> = Result<T, AppError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_as_kind_and_message() {
        let json = serde_json::to_value(AppError::NotFound("connection 42".into())).unwrap();
        assert_eq!(json["kind"], "not_found");
        assert_eq!(json["message"], "not found: connection 42");
    }
}
