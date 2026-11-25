use thiserror::Error;

#[derive(Debug, Error)]
pub enum DomainError {
    #[error("invalid name: {0}")]
    InvalidName(String),

    #[error("path not found: {0}")]
    NotFound(String),

    #[error("target already exists: {0}")]
    AlreadyExists(String),

    #[error("permission denied: {0}")]
    PermissionDenied(String),

    #[error("filesystem error: {0}")]
    Io(String),

    #[error("configuration error: {0}")]
    Config(String),
}
