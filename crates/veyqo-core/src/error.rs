//! Error type shared by all VEYQO crates.

use thiserror::Error;

/// Errors returned by VEYQO components.
#[derive(Debug, Error)]
pub enum HarnessError {
    /// An identifier text cannot be parsed.
    #[error("invalid {kind}: {value:?}")]
    InvalidId {
        /// Identifier type name.
        kind: &'static str,
        /// Rejected text.
        value: String,
    },

    /// A state change is not allowed by the state machine.
    #[error("cannot change state from {from} to {to}")]
    InvalidTransition {
        /// Current state.
        from: &'static str,
        /// Requested next state.
        to: &'static str,
    },

    /// A record with the given ID does not exist.
    #[error("{entity} not found: {id}")]
    NotFound {
        /// Record type name.
        entity: &'static str,
        /// Record identifier.
        id: String,
    },

    /// An input value is empty, too large, or not valid.
    #[error("invalid input: {message}")]
    InvalidInput {
        /// Human-readable reason.
        message: String,
    },

    /// Configuration is missing or wrong.
    #[error("configuration error: {0}")]
    Config(String),

    /// Database or file storage failed.
    #[error("storage error: {0}")]
    Storage(String),

    /// An adapter failed to start or control an agent.
    #[error("adapter error: {0}")]
    Adapter(String),

    /// The operating system call failed.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}
