//! The wire contract between `server`/`workers` and `frontend`, and the only
//! crate all three compile against. Builds for native and for
//! `wasm32-unknown-unknown`, so nothing here may touch `tokio`, `sqlx`, or the
//! filesystem, and it must not depend on `domain`.
//!
//! - [`dto`] request/response shapes plus the wire enums and ID newtypes.
//! - [`validation`] the client-side pre-checks that mirror the server's rules.
//!   Passing them is necessary, never sufficient: the server re-validates.
//! - [`errors`] the single [`errors::SharedError`] both sides speak.

pub mod dto;
pub mod errors;
pub mod validation;
