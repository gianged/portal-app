/// Cache keys a state change makes stale. Derive it on the event type with
/// `#[derive(CacheInvalidation)]`, marking each variant with the projections it
/// affects.
///
/// The derive names projections by type path, not by namespace string, so a
/// typo is a missing type and an id of the wrong kind is a type error. What it
/// cannot see is the other direction: nothing proves every [`Cacheable`] has an
/// event that drops it.
///
/// [`Cacheable`]: super::Cacheable
pub trait CacheInvalidation {
    /// Keys to drop once the change is committed. Empty when nothing cached
    /// depends on it.
    fn invalidation_keys(&self) -> Vec<String>;
}
