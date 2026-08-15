//! Authorization, split by direction.
//!
//! [`Permissions`] answers questions (read side); [`AccessProvisioner`] writes
//! the tuples a state change implies (write side). They share the `ReBAC`
//! vocabulary in [`rebac`] and the same repositories, but a service depends
//! only on the half it uses.

mod guards;
mod rebac;
mod tuples;

pub use guards::Permissions;
pub use rebac::ServiceAccountScope;
pub use tuples::AccessProvisioner;
