//! `OpenFGA` adapter implementing the authz port.
//!
//! Tuple writes are exposed as domain-typed helpers; raw SDK types stay inside
//! this module. Writes are idempotent by design: `OpenFGA` rejects a duplicate
//! write and a missing delete, and both are treated as already-converged so a
//! repair replay is safe.

mod bootstrap;
mod client;

pub use bootstrap::resolve_config;
pub use client::{OpenFgaAuthzClient, OpenFgaConfig};
