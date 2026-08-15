//! Adapters: the only crate in the workspace that performs IO.
//!
//! Each module implements one or more ports from `domain::repository` or
//! `domain::ports` against a concrete backend, and wraps that backend's errors
//! at the function boundary - a `sqlx`, `scylla`, or `redis` error type never
//! appears in a public signature. Nothing here reads config or env vars; the
//! composition roots (`server`, `workers`) construct every adapter and inject
//! it as `Arc<dyn Port>`.

#![allow(clippy::missing_errors_doc)]

pub mod grpc_jobs;
pub mod health;
pub mod jobs;
pub mod local_storage;
pub mod mailer;
pub mod openfga;
pub mod postgres;
pub mod redis;
pub mod report;
pub mod scylla;
pub mod signed_url;
pub mod telemetry;
