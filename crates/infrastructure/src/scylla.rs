//! ScyllaDB adapter for chat history: the message log, its per-channel
//! index, and the announcement rail.
//!
//! Every statement is prepared once at startup and held on the repo. Partition
//! choice is load-bearing and documented at each prepared statement.

pub(crate) mod mappers;
mod repository;
mod session;

pub use repository::ScyllaChatRepo;
pub use session::{SessionError, build_session};
