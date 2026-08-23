use std::time::Duration;

use async_trait::async_trait;

use crate::error::CacheError;

/// Keyed blob cache with a per-entry TTL. Values arrive serialised: like
/// [`EventPublisher`](crate::ports::event_publisher::EventPublisher), the domain
/// does not pick the wire format.
///
/// Entries are advisory. A caller that misses re-reads the source of truth, so
/// an adapter may drop anything at any time.
#[async_trait]
pub trait CacheStore: Send + Sync {
    /// Bytes stored under `key`, or `None` on miss or expiry.
    async fn get(&self, key: &str) -> Result<Option<Vec<u8>>, CacheError>;

    /// Stores `value` under `key` for `ttl`, replacing any current entry.
    async fn set(&self, key: &str, value: &[u8], ttl: Duration) -> Result<(), CacheError>;

    /// Drops `keys`. Keys that are absent are not an error.
    async fn invalidate(&self, keys: &[String]) -> Result<(), CacheError>;
}
