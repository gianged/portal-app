//! One error enum per port. `TransitionError` and `RepositoryError` are the
//! cross-cutting pair; the rest belong to the port named in their doc. Backend
//! detail is flattened into a `Backend(String)` message at the adapter boundary
//! so no backend type escapes `infrastructure`.

use thiserror::Error;

/// A lifecycle method refused: the transition is illegal from the current
/// state, or a time window (reopen, edit grace) has lapsed.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum TransitionError {
    #[error("cannot transition from {current} to {target}")]
    Invalid {
        current: &'static str,
        target: &'static str,
    },
    #[error("{entity} is past its edit grace period")]
    EditGraceExpired { entity: &'static str },
    #[error("ticket closed past its reopen window")]
    ReopenWindowExpired,
}

impl TransitionError {
    #[must_use]
    pub const fn invalid(current: &'static str, target: &'static str) -> Self {
        Self::Invalid { current, target }
    }
}

/// Any data-access port. `Conflict` is a constraint the database rejected;
/// `Stale` is the optimistic-lock miss that tells the caller to reload and retry.
#[derive(Debug, Error)]
pub enum RepositoryError {
    #[error("entity not found")]
    NotFound,
    #[error("conflicting state: {0}")]
    Conflict(String),
    #[error("entity was modified concurrently")]
    Stale,
    #[error("backend error: {0}")]
    Backend(String),
}

/// [`AuthzClient`](crate::ports::authz_client::AuthzClient). `Denied` on a
/// rejected tuple write, distinct from a check that simply returned false.
#[derive(Debug, Error)]
pub enum AuthzError {
    #[error("access denied")]
    Denied,
    #[error("backend error: {0}")]
    Backend(String),
}

/// [`FileStorage`](crate::ports::file_storage::FileStorage).
#[derive(Debug, Error)]
pub enum StorageError {
    #[error("object not found")]
    NotFound,
    #[error("invalid storage key: {0}")]
    InvalidKey(String),
    #[error("backend error: {0}")]
    Backend(String),
}

/// [`EventPublisher`](crate::ports::event_publisher::EventPublisher).
#[derive(Debug, Error)]
pub enum EventError {
    #[error("backend error: {0}")]
    Backend(String),
}

/// [`JobQueue`](crate::ports::job_queue::JobQueue).
#[derive(Debug, Error)]
pub enum JobError {
    #[error("backend error: {0}")]
    Backend(String),
}

/// [`Mailer`](crate::ports::mailer::Mailer).
#[derive(Debug, Error)]
pub enum MailError {
    #[error("invalid message: {0}")]
    Invalid(String),
    #[error("backend error: {0}")]
    Backend(String),
}

/// [`ReportRenderer`](crate::ports::report_renderer::ReportRenderer).
#[derive(Debug, Error)]
pub enum RenderError {
    #[error("layout error: {0}")]
    Layout(String),
    #[error("backend error: {0}")]
    Backend(String),
}

/// [`HealthCheck`](crate::ports::health::HealthCheck).
#[derive(Debug, Error)]
pub enum HealthError {
    #[error("backend timed out")]
    Timeout,
    #[error("backend error: {0}")]
    Backend(String),
}

/// [`Spool`](crate::ports::spool::Spool).
#[derive(Debug, Error)]
pub enum SpoolError {
    #[error("backend error: {0}")]
    Backend(String),
}

/// [`Presence`](crate::ports::presence::Presence).
#[derive(Debug, Error)]
pub enum PresenceError {
    #[error("backend error: {0}")]
    Backend(String),
}

/// [`RateLimit`](crate::ports::rate_limit::RateLimit).
#[derive(Debug, Error)]
pub enum RateLimitError {
    #[error("backend error: {0}")]
    Backend(String),
}

/// [`TokenRevocation`](crate::ports::token_revocation::TokenRevocation).
#[derive(Debug, Error)]
pub enum TokenRevocationError {
    #[error("backend error: {0}")]
    Backend(String),
}

/// [`CacheStore`](crate::ports::cache::CacheStore).
#[derive(Debug, Error)]
pub enum CacheError {
    #[error("backend error: {0}")]
    Backend(String),
}
