use serde::{Deserialize, Serialize};
use thiserror::Error;

/// The only error type crossing the wire contract. Carries a human-readable
/// message; machine dispatch goes through [`crate::dto::common::ErrorCode`].
#[derive(Debug, Clone, Error, Serialize, Deserialize)]
pub enum SharedError {
    #[error("validation: {0}")]
    Validation(String),
}
