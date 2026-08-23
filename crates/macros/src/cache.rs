//! Cache derive expansions.
//!
//! The two halves stay separate because they land on different types, and are
//! linked by type path rather than by a shared namespace string: see
//! [`crate`] for the grammar.

mod cacheable;
mod invalidation;
mod ttl;

pub use cacheable::expand as expand_cacheable;
pub use invalidation::expand as expand_invalidation;
