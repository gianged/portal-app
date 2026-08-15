//! Redis adapters for the cross-cutting ports: pub/sub fan-out, presence,
//! rate limiting, token revocation, and the durable write-behind spools.
//!
//! One shared `ConnectionManager` per adapter, never a connection per call.
//! Keys are namespaced `portal:<concern>:...` by a dedicated builder, and every
//! value that is not a queue carries an explicit TTL.

mod connect;
mod presence;
mod pubsub;
mod rate_limit;
mod spool;
mod token_revocation;

pub(crate) use connect::connect_manager;

pub use presence::PresenceStore;
pub use pubsub::{RedisEventPublisher, RedisEventSubscriber};
pub use rate_limit::RateLimiter;
pub use spool::RedisSpool;
pub use token_revocation::RedisTokenRevocation;
