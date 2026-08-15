//! Pure domain model: entities, their lifecycles, and the ports every outer
//! layer depends on. The architectural floor - nothing here performs IO, reads
//! a clock, or names a framework.
//!
//! Dependencies are capped at `std`, `serde`, `thiserror`, `time`, `uuid`, and
//! `async-trait`; anything wider belongs in `application` or `infrastructure`.
//!
//! - [`model`] entities plus the `try_*` transition methods that own each state
//!   machine. Timestamps arrive as parameters so the rules stay deterministic.
//! - [`ids`] per-entity UUIDv7 newtypes; raw `Uuid` never crosses a boundary.
//! - [`repository`] data-access ports, one trait per aggregate.
//! - [`ports`] the non-repository ports (authz, storage, queues, health).
//! - [`error`] the per-port error enums those traits return.

#![allow(clippy::missing_errors_doc)]

pub mod error;
pub mod health;
pub mod ids;
pub mod model;
pub mod ports;
pub mod repository;
