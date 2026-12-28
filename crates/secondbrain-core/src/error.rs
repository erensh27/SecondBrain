//! Shared error types for `secondbrain-core`.

/// Convenience result alias using [`SecondBrainError`].
pub type Result<T> = std::result::Result<T, SecondBrainError>;

/// Errors returned by `secondbrain-core`.
#[derive(Debug, thiserror::Error)]
pub enum SecondBrainError {
    /// Wrapper around standard filesystem and I/O errors.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// A caller-provided path was invalid for the requested operation.
    #[error("Invalid path: {0}")]
    InvalidPath(String),

    /// No suitable application data directory could be resolved from the environment.
    #[error("Unable to determine application data directory")]
    DataDirUnavailable,

    /// Wrapper around SQLite errors returned by `rusqlite`.
    #[error("Database error: {0}")]
    Database(#[from] rusqlite::Error),

    /// Requested record was not found in the local store.
    #[error("Not found: {0}")]
    NotFound(String),

    /// A schema migration failed to apply.
    #[error("Migration {version} failed: {message}")]
    Migration { version: i64, message: String },

    /// Invalid or malformed configuration file.
    #[error("Configuration error: {0}")]
    Config(String),

    /// Error communicating with or interpreting output from a local model.
    #[error("Model error: {0}")]
    Model(String),
}

#[cfg(test)]
mod tests {
    use super::SecondBrainError;

    #[test]
    fn error_display_formatting() {
        let io_err = SecondBrainError::Io(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "access denied",
        ));
        let io_msg = io_err.to_string();
        assert!(!io_msg.is_empty());
        assert!(io_msg.contains("I/O error"));
        assert!(io_msg.contains("access denied"));

        let path_err = SecondBrainError::InvalidPath("empty data directory".to_string());
        let path_msg = path_err.to_string();
        assert!(!path_msg.is_empty());
        assert!(path_msg.contains("Invalid path"));
        assert!(path_msg.contains("empty data directory"));

        let dir_err = SecondBrainError::DataDirUnavailable;
        let dir_msg = dir_err.to_string();
        assert!(!dir_msg.is_empty());
        assert!(dir_msg.contains("application data directory"));
    }
}
