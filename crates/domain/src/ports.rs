//! Non-repository infrastructure ports: authorization, blob storage, job
//! queues, pub/sub, presence, rate limiting, caching, mail, rendering,
//! spooling, and health. One module per port, each with its own error type in
//! [`crate::error`], all implemented in `infrastructure`.

pub mod authz_client;
pub mod cache;
pub mod event_publisher;
pub mod event_subscriber;
pub mod file_storage;
pub mod health;
pub mod job_queue;
pub mod mailer;
pub mod presence;
pub mod rate_limit;
pub mod report_renderer;
pub mod signed_url;
pub mod spool;
pub mod token_revocation;
