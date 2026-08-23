use std::{future::Future, sync::Arc};

use domain::{error::CacheError, ports::cache::CacheStore};
use tracing::warn;

use crate::cache::{CacheInvalidation, Cacheable};

/// Read-through cache over a [`CacheStore`].
///
/// Reads degrade to the loader on any store or codec failure: a cache outage
/// costs latency, never correctness. Invalidation surfaces its error instead,
/// so a caller can hand the failure to [`RepairService`](crate::RepairService)
/// rather than leave a stale entry behind.
pub struct CacheLayer {
    store: Arc<dyn CacheStore>,
}

impl CacheLayer {
    #[must_use]
    pub fn new(store: Arc<dyn CacheStore>) -> Self {
        Self { store }
    }

    /// Cached value, or `None` on miss, store failure, or an entry written by an
    /// older shape of `T`.
    async fn read<T: Cacheable>(&self, key: &str) -> Option<T> {
        let bytes = match self.store.get(key).await {
            Ok(Some(bytes)) => bytes,
            Ok(None) => return None,
            Err(e) => {
                warn!(key, error = %e, "cache read failed, falling through to loader");
                return None;
            }
        };
        match serde_json::from_slice(&bytes) {
            Ok(value) => Some(value),
            Err(e) => {
                warn!(key, error = %e, "cache decode failed, falling through to loader");
                None
            }
        }
    }

    /// Best-effort store. A failure only costs the next read a miss.
    async fn write<T: Cacheable>(&self, key: &str, value: &T) {
        let bytes = match serde_json::to_vec(value) {
            Ok(bytes) => bytes,
            Err(e) => {
                warn!(key, error = %e, "cache encode failed, entry skipped");
                return;
            }
        };
        if let Err(e) = self.store.set(key, &bytes, T::TTL).await {
            warn!(key, error = %e, "cache write failed, entry skipped");
        }
    }

    /// Cached projection for `id`, else `load()` stored under `T`'s namespace.
    /// The loader's error passes through untouched.
    pub async fn get_or_load<T, F, Fut, E>(&self, id: &T::Key, load: F) -> Result<T, E>
    where
        T: Cacheable,
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<T, E>>,
    {
        let key = T::key_of(id);
        if let Some(cached) = self.read::<T>(&key).await {
            return Ok(cached);
        }
        let loaded = load().await?;
        self.write(&key, &loaded).await;
        Ok(loaded)
    }

    /// Drops every key `change` makes stale.
    pub async fn invalidate<C: CacheInvalidation + ?Sized>(
        &self,
        change: &C,
    ) -> Result<(), CacheError> {
        let keys = change.invalidation_keys();
        if keys.is_empty() {
            return Ok(());
        }
        self.store.invalidate(&keys).await
    }
}
