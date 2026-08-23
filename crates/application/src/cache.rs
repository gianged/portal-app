//! What is worth caching, and what makes it stale.
//!
//! The two halves are separate traits because they land on different types:
//! [`Cacheable`] on the projection being stored, [`CacheInvalidation`] on the
//! event that changed the underlying state. Neither knows the other; they meet
//! at [`CacheLayer`], which drives them over the
//! [`CacheStore`](domain::ports::cache::CacheStore) port.
//!
//! Policy lives here rather than in `domain`: a TTL is an operational knob, not
//! a business rule, and tuning one should not reach the architectural floor.

mod cache_invalidation;
mod cacheable;
mod layer;

pub use cache_invalidation::CacheInvalidation;
pub use cacheable::Cacheable;
pub use layer::CacheLayer;
