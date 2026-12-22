//! Library-facing error type.
//!
//! Every `#[tauri::command]` returns `Result<T, AppError>` (AGENTS.md §4).
//! `AppError` uses `thiserror` for `Display`/`std::error::Error` and derives
//! `Serialize` so it crosses the Tauri IPC boundary as a structured value the
//! frontend can pattern-match on: `{ "kind": "<variant>", "message": "<text>" }`.
//!
//! `anyhow` is used only at binary edges (setup/main), never here.

use serde::{Deserialize, Serialize};

/// The single error type surfaced across IPC.
///
/// Serialized as an internally-tagged object, e.g. a `Ssh` variant becomes
/// `{ "kind": "ssh", "message": "connection refused" }`. `Deserialize` is
/// derived too so the CLI client can read an error back off the control socket
/// and map its `kind` to an exit code (spec 03 §20) — the wire vocabulary stays
/// single-sourced here rather than mirrored in a second struct.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "kind", content = "message", rename_all = "camelCase")]
pub enum AppError {
    /// SSH transport / protocol failure (russh).
    #[error("SSH error: {0}")]
    Ssh(String),

    /// Connection lifecycle failure (bind, connect, auth, forward).
    #[error("connection error: {0}")]
    Connection(String),

    /// A local-forward port is already occupied. Parked rather than auto-retried:
    /// another tunnel or app owns the port, so reconnecting cannot fix it.
    #[error("local port in use: {0}")]
    PortInUse(String),

    /// A referenced entity (forward, group) does not exist.
    #[error("not found: {0}")]
    NotFound(String),

    /// User-supplied input failed validation.
    #[error("invalid input: {0}")]
    InvalidInput(String),

    /// Configuration read/parse/merge failure.
    #[error("configuration error: {0}")]
    Config(String),

    /// Persistence (atomic read/write) failure.
    #[error("storage error: {0}")]
    Storage(String),

    /// Backup export/import failure (incl. version rejection).
    #[error("backup error: {0}")]
    Backup(String),

    /// Keychain / credential store failure.
    #[error("credential error: {0}")]
    Credential(String),

    /// Self-updater failure (check/download/verify/install).
    #[error("updater error: {0}")]
    Updater(String),

    /// (De)serialization failure.
    #[error("serialization error: {0}")]
    Serialization(String),

    /// Underlying I/O failure.
    #[error("I/O error: {0}")]
    Io(String),

    /// The SSH server presented a host key that does not match the pinned one
    /// (or `known_hosts`) — possible interception (spec 03 §23). Never retried
    /// automatically; the user must verify and trust the new key.
    #[error("host key mismatch: {0}")]
    HostKeyMismatch(String),

    /// Not signed in to the web UI, or the session ended (spec 02 §10).
    #[error("unauthorized: {0}")]
    Unauthorized(String),

    /// Catch-all for unexpected internal failures.
    #[error("internal error: {0}")]
    Internal(String),
}

/// Convenience alias for library code: `Result<T> = std::result::Result<T, AppError>`.
pub type Result<T> = std::result::Result<T, AppError>;

impl From<std::io::Error> for AppError {
    fn from(e: std::io::Error) -> Self {
        AppError::Io(e.to_string())
    }
}

impl From<serde_json::Error> for AppError {
    fn from(e: serde_json::Error) -> Self {
        AppError::Serialization(e.to_string())
    }
}
