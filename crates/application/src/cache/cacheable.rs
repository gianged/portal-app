use std::{fmt::Display, time::Duration};

use serde::{Serialize, de::DeserializeOwned};

/// A projection worth caching: its own namespace, a TTL, and the id it is keyed
/// by. Derive it with `#[derive(Cacheable)]`.
///
/// Cache the projection, never the entity: `User` carries `password_hash`, and
/// a projection makes the exposed fields an explicit choice.
///
/// [`key_of`](Cacheable::key_of) is an associated function rather than a method
/// because invalidation runs from an event that carries the id only - the value
/// being dropped is exactly what the caller does not have.
pub trait Cacheable: Serialize + DeserializeOwned + Send + Sync + 'static {
    /// Id newtype this projection is keyed by. Mismatching it against an event
    /// field is a type error, so ids cannot be crossed.
    type Key: Display;

    /// Key prefix. Distinct per type, so two projections never collide.
    const NAMESPACE: &'static str;

    /// How long an entry stays servable.
    const TTL: Duration;

    /// Full key for `id`.
    fn key_of(id: &Self::Key) -> String {
        format!("{}:{id}", Self::NAMESPACE)
    }
}
